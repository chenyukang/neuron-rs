use crate::{IndexerAddressSource, IndexerError};
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::constants::SIGHASH_TYPE_HASH;
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellCollector, CellDepResolver, DefaultCellCollector, DefaultCellDepResolver,
    DefaultHeaderDepResolver, DefaultTransactionDependencyProvider, HeaderDepResolver,
    TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::{CapacityBalancer, TxBuilder, transfer::CapacityTransferBuilder};
use ckb_sdk::types::{Address, NetworkType, ScriptId};
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, Capacity, DepType, ScriptHashType, TransactionView};
use ckb_types::packed::{CellDep, CellOutput, OutPoint, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::collections::HashMap;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct TransferRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub receiver: &'a str,
    pub amount_shannons: u64,
    /// Shannons per 1,000 transaction bytes.
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
}

pub struct PreparedTransfer {
    pub fee_shannons: u64,
    pub indexer_tip_before_build: u64,
    pub(crate) unsigned: TransactionView,
}

impl PreparedTransfer {
    pub fn transaction(&self) -> JsonTransactionView {
        JsonTransactionView::from(self.unsigned.clone())
    }
}

#[derive(Debug, Error)]
pub enum TransferError {
    #[error("Sender or receiver address is invalid or belongs to a different network")]
    InvalidAddress,
    #[error("Plain CKB transfers currently require standard secp256k1 sender and receiver locks")]
    UnsupportedLock,
    #[error(
        "Post-quantum transfers require the official deployed sender lock and a standard secp256k1 receiver lock"
    )]
    UnsupportedPostQuantumLock,
    #[error("Transfer amount and fee settings must be greater than zero")]
    InvalidAmountOrFee,
    #[error(
        "Transfer amount is below the receiver cell's occupied capacity: {required} shannons required"
    )]
    BelowOccupiedCapacity { required: u64 },
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("Could not configure the CKB cell collector")]
    CollectorConfiguration,
    #[error("Prepared fee {actual} shannons exceeds the configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
    #[error("Could not resolve CKB cell dependencies: {0}")]
    CellDeps(String),
    #[error("Could not build a balanced unsigned transaction: {0}")]
    Build(#[from] ckb_sdk::tx_builder::TxBuilderError),
    #[error("Could not inspect a transaction input: {0}")]
    InputLookup(String),
    #[error("The transaction builder selected a nonplain or unexpected input")]
    UnsafeInput,
    #[error("The transaction builder produced an unexpected output")]
    UnexpectedOutput,
    #[error("Transaction capacity arithmetic overflowed or outputs exceed inputs")]
    CapacityOverflow,
    #[error("Invalid receiver cell capacity")]
    Capacity,
    #[error(
        "The official post-quantum script deployment is missing or differs from the pinned code hash"
    )]
    PostQuantumDeployment,
    #[error("The post-quantum witness placeholder is missing or malformed")]
    InvalidPostQuantumPlaceholder,
}

const MAINNET_PQ_DEP_TX: &str = "4598d00df2f3dc8bc40eee38689a539c94f6cc3720b7a2a6746736daa60f500a";
const TESTNET_PQ_DEP_TX: &str = "631d9a6049fb1fc3790e89d9daf35abe535b5e754cd8c3404319319710f0b106";

/// Build a testnet-capable unsigned spend from the official post-quantum lock.
/// The returned plan has an empty lock witness; the fee has already been sized
/// using the full SLH-DSA signature placeholder.
pub fn prepare_post_quantum_transfer(
    request: &TransferRequest<'_>,
) -> Result<PreparedTransfer, TransferError> {
    let sender = parse_address(request.sender, request.network)?;
    let receiver = parse_address(request.receiver, request.network)?;
    if request.amount_shannons == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(TransferError::InvalidAmountOrFee);
    }
    let sender_lock = Script::from(&sender);
    let receiver_lock = Script::from(&receiver);
    let (code_hash, dep_tx) = match request.network {
        NetworkType::Mainnet => (crate::descriptor::MAINNET_PQ_CODE_HASH, MAINNET_PQ_DEP_TX),
        NetworkType::Testnet => (crate::descriptor::TESTNET_PQ_CODE_HASH, TESTNET_PQ_DEP_TX),
        _ => return Err(TransferError::UnsupportedPostQuantumLock),
    };
    let expected_hash = ckb_types::packed::Byte32::from_slice(
        &hex::decode(code_hash).map_err(|_| TransferError::PostQuantumDeployment)?,
    )
    .map_err(|_| TransferError::PostQuantumDeployment)?;
    let expected_hash_type = if request.network == NetworkType::Mainnet {
        ScriptHashType::Type
    } else {
        ScriptHashType::Data1
    };
    if sender_lock.code_hash() != expected_hash
        || sender_lock.hash_type() != expected_hash_type.into()
        || sender_lock.args().raw_data().len() != 32
        || !is_standard_sighash_lock(&receiver_lock)
    {
        return Err(TransferError::UnsupportedPostQuantumLock);
    }
    let output = CellOutput::new_builder()
        .capacity(request.amount_shannons)
        .lock(receiver_lock)
        .build();
    let required = output
        .occupied_capacity(Capacity::zero())
        .map_err(|_| TransferError::Capacity)?
        .as_u64();
    if request.amount_shannons < required {
        return Err(TransferError::BelowOccupiedCapacity { required });
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|_| TransferError::ClientConfiguration)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(TransferError::MissingGenesis)?;
    let mut cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| TransferError::CellDeps(error.to_string()))?;
    let dep_outpoint = OutPoint::new_builder()
        .tx_hash(
            ckb_types::packed::Byte32::from_slice(
                &hex::decode(dep_tx).map_err(|_| TransferError::PostQuantumDeployment)?,
            )
            .map_err(|_| TransferError::PostQuantumDeployment)?,
        )
        .index(0u32)
        .build();
    let deployment = node.get_live_cell(dep_outpoint.clone().into(), true)?;
    let cell = deployment
        .cell
        .ok_or(TransferError::PostQuantumDeployment)?;
    if deployment.status != "live" {
        return Err(TransferError::PostQuantumDeployment);
    }
    let actual_hash = if request.network == NetworkType::Mainnet {
        CellOutput::from(cell.output)
            .type_()
            .to_opt()
            .ok_or(TransferError::PostQuantumDeployment)?
            .calc_script_hash()
    } else {
        cell.data
            .ok_or(TransferError::PostQuantumDeployment)?
            .hash
            .pack()
    };
    if actual_hash != expected_hash {
        return Err(TransferError::PostQuantumDeployment);
    }
    let dep = CellDep::new_builder()
        .out_point(dep_outpoint)
        .dep_type(DepType::Code)
        .build();
    cell_deps.insert(ScriptId::from(&sender_lock), dep, "SLH-DSA lock".into());
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|_| TransferError::CollectorConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let tx = build_balanced_transfer_with_placeholder(
        sender_lock.clone(),
        output.clone(),
        PlaceholderFee {
            rate: request.fee_rate,
            lock_bytes: 5 + crate::PQ_PUBLIC_KEY_BYTES + crate::PQ_SIGNATURE_BYTES,
        },
        &mut collector,
        &cell_deps,
        &header_deps,
        &tx_deps,
    )?;
    let fee_shannons = validate_plain_transfer(&tx, &sender_lock, &output, &tx_deps)?;
    if fee_shannons > request.max_fee_shannons {
        return Err(TransferError::FeeTooHigh {
            actual: fee_shannons,
            limit: request.max_fee_shannons,
        });
    }
    let witness = tx
        .witnesses()
        .get(0)
        .ok_or(TransferError::InvalidPostQuantumPlaceholder)?
        .raw_data();
    let witness = WitnessArgs::from_slice(&witness)
        .map_err(|_| TransferError::InvalidPostQuantumPlaceholder)?;
    if witness.lock().to_opt().is_none_or(|lock| {
        let bytes = lock.raw_data();
        bytes.len() != 5 + crate::PQ_PUBLIC_KEY_BYTES + crate::PQ_SIGNATURE_BYTES
            || bytes.iter().any(|byte| *byte != 0)
    }) {
        return Err(TransferError::InvalidPostQuantumPlaceholder);
    }
    let mut witnesses: Vec<_> = tx.witnesses().into_iter().collect();
    witnesses[0] = witness
        .as_builder()
        .lock(Option::<Bytes>::None.pack())
        .build()
        .as_bytes()
        .pack();
    let unsigned = tx.as_advanced_builder().set_witnesses(witnesses).build();
    Ok(PreparedTransfer {
        fee_shannons,
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned,
    })
}

/// Build an unsigned, single-address plain CKB transfer from a synced full node.
///
/// The SDK collector excludes typed and data-bearing cells. This function
/// neither signs nor broadcasts. It must not be treated as a spend approval.
pub fn prepare_transfer(request: &TransferRequest<'_>) -> Result<PreparedTransfer, TransferError> {
    let sender = parse_address(request.sender, request.network)?;
    let receiver = parse_address(request.receiver, request.network)?;
    if request.amount_shannons == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(TransferError::InvalidAmountOrFee);
    }
    let sender_lock = Script::from(&sender);
    let receiver_lock = Script::from(&receiver);
    if !is_standard_sighash_lock(&sender_lock) || !is_standard_sighash_lock(&receiver_lock) {
        return Err(TransferError::UnsupportedLock);
    }
    let output = CellOutput::new_builder()
        .capacity(request.amount_shannons)
        .lock(receiver_lock)
        .build();
    let required = output
        .occupied_capacity(Capacity::zero())
        .map_err(|_| TransferError::Capacity)?
        .as_u64();
    if request.amount_shannons < required {
        return Err(TransferError::BelowOccupiedCapacity { required });
    }

    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|_| TransferError::ClientConfiguration)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(TransferError::MissingGenesis)?;
    let cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| TransferError::CellDeps(error.to_string()))?;
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|_| TransferError::CollectorConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let tx = build_balanced_transfer(
        sender_lock.clone(),
        output.clone(),
        request.fee_rate,
        &mut collector,
        &cell_deps,
        &header_deps,
        &tx_deps,
    )?;
    let fee_shannons = validate_plain_transfer(&tx, &sender_lock, &output, &tx_deps)?;
    if fee_shannons > request.max_fee_shannons {
        return Err(TransferError::FeeTooHigh {
            actual: fee_shannons,
            limit: request.max_fee_shannons,
        });
    }
    Ok(PreparedTransfer {
        fee_shannons,
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned: tx,
    })
}

fn is_standard_sighash_lock(script: &Script) -> bool {
    script.code_hash() == SIGHASH_TYPE_HASH.pack()
        && script.hash_type() == ScriptHashType::Type.into()
        && script.args().raw_data().len() == 20
}

fn validate_plain_transfer(
    tx: &TransactionView,
    sender_lock: &Script,
    requested_output: &CellOutput,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<u64, TransferError> {
    if tx.inputs().is_empty() || !(1..=2).contains(&tx.outputs().len()) {
        return Err(TransferError::UnexpectedOutput);
    }
    if tx.output(0) != Some(requested_output.clone()) {
        return Err(TransferError::UnexpectedOutput);
    }
    for (index, output) in tx.outputs().into_iter().enumerate() {
        if index == 1 && (output.lock() != *sender_lock || output.type_().to_opt().is_some()) {
            return Err(TransferError::UnexpectedOutput);
        }
        if tx
            .outputs_data()
            .get(index)
            .is_none_or(|data| !data.raw_data().is_empty())
        {
            return Err(TransferError::UnexpectedOutput);
        }
    }
    let mut input_total = 0u64;
    for input in tx.inputs() {
        let since: u64 = input.since().unpack();
        if since != 0 {
            return Err(TransferError::UnsafeInput);
        }
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|error| TransferError::InputLookup(error.to_string()))?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|error| TransferError::InputLookup(error.to_string()))?;
        if cell.lock() != *sender_lock || cell.type_().to_opt().is_some() || !data.is_empty() {
            return Err(TransferError::UnsafeInput);
        }
        input_total = input_total
            .checked_add(cell.capacity().unpack())
            .ok_or(TransferError::CapacityOverflow)?;
    }
    let output_total = tx
        .outputs()
        .into_iter()
        .try_fold(0u64, |sum, output| {
            sum.checked_add(output.capacity().unpack())
        })
        .ok_or(TransferError::CapacityOverflow)?;
    input_total
        .checked_sub(output_total)
        .ok_or(TransferError::CapacityOverflow)
}

pub(crate) fn build_balanced_transfer(
    sender_lock: Script,
    output: CellOutput,
    fee_rate: u64,
    collector: &mut dyn CellCollector,
    cell_deps: &dyn CellDepResolver,
    header_deps: &dyn HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<TransactionView, ckb_sdk::tx_builder::TxBuilderError> {
    build_balanced_transfer_with_placeholder(
        sender_lock,
        output,
        PlaceholderFee {
            rate: fee_rate,
            lock_bytes: 65,
        },
        collector,
        cell_deps,
        header_deps,
        tx_deps,
    )
}

struct PlaceholderFee {
    rate: u64,
    lock_bytes: usize,
}

fn build_balanced_transfer_with_placeholder(
    sender_lock: Script,
    output: CellOutput,
    fee: PlaceholderFee,
    collector: &mut dyn CellCollector,
    cell_deps: &dyn CellDepResolver,
    header_deps: &dyn HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<TransactionView, ckb_sdk::tx_builder::TxBuilderError> {
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; fee.lock_bytes])).pack())
        .build();
    let balancer = CapacityBalancer::new_simple(sender_lock, placeholder, fee.rate);
    let builder = CapacityTransferBuilder::new(vec![(output, Bytes::default())]);
    builder.build_balanced(
        collector,
        cell_deps,
        header_deps,
        tx_deps,
        &balancer,
        &HashMap::new(),
    )
}

fn parse_address(value: &str, network: NetworkType) -> Result<Address, TransferError> {
    let address = Address::from_str(value).map_err(|_| TransferError::InvalidAddress)?;
    if address.network() != network {
        return Err(TransferError::InvalidAddress);
    }
    Ok(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ckb_sdk::constants::SIGHASH_TYPE_HASH;
    use ckb_sdk::test_util::{Context, random_out_point};
    use ckb_sdk::types::ScriptId;
    use ckb_types::core::DepType;
    use ckb_types::packed::{CellDep, CellInput};

    const SENDER: &str = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
    const RECEIVER: &str = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqdc6cuqhv36wqkdhcxma8he7uxjdgrevjqk6nqxy";

    fn request() -> TransferRequest<'static> {
        TransferRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Mainnet,
            sender: SENDER,
            receiver: RECEIVER,
            amount_shannons: 100 * 100_000_000,
            fee_rate: 1_000,
            max_fee_shannons: 100_000_000,
        }
    }

    #[test]
    fn reject_cross_network_addresses_before_network_access() {
        let mut request = request();
        request.network = NetworkType::Testnet;
        assert!(matches!(
            prepare_transfer(&request),
            Err(TransferError::InvalidAddress)
        ));
    }

    #[test]
    fn reject_post_quantum_receiver_until_unlocking_is_supported() {
        let descriptor = crate::AccountDescriptor::sphincs_plus_single(
            crate::DescriptorNetwork::Mainnet,
            49,
            &[0u8; 32],
        )
        .unwrap();
        let mut request = request();
        let address = descriptor.post_quantum_address().unwrap();
        request.receiver = &address;
        assert!(matches!(
            prepare_transfer(&request),
            Err(TransferError::UnsupportedLock)
        ));
    }

    #[test]
    fn post_quantum_fee_reserves_the_full_witness_size() {
        let key = crate::PostQuantumKey::generate().unwrap();
        let descriptor = key.descriptor(crate::DescriptorNetwork::Testnet).unwrap();
        let sender =
            Script::from(&Address::from_str(&descriptor.post_quantum_address().unwrap()).unwrap());
        let receiver = Script::from(&Address::from_str(request().receiver).unwrap());
        let mut context = Context::default();
        context.add_simple_live_cell(random_out_point(), sender.clone(), Some(200 * 100_000_000));
        let dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
        context.add_cell_dep_map(ScriptId::from(&sender), dep);
        let output = CellOutput::new_builder()
            .capacity(100 * 100_000_000u64)
            .lock(receiver)
            .build();
        let tx = build_balanced_transfer_with_placeholder(
            sender,
            output,
            PlaceholderFee {
                rate: 1_000,
                lock_bytes: 5 + crate::PQ_PUBLIC_KEY_BYTES + crate::PQ_SIGNATURE_BYTES,
            },
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        let witness = WitnessArgs::from_slice(&tx.witnesses().get(0).unwrap().raw_data()).unwrap();
        assert_eq!(
            witness.lock().to_opt().unwrap().raw_data().len(),
            5 + crate::PQ_PUBLIC_KEY_BYTES + crate::PQ_SIGNATURE_BYTES
        );
        context.verify_tx_fee(&tx, 1_000).unwrap();
        let mut witnesses: Vec<_> = tx.witnesses().into_iter().collect();
        witnesses[0] = witness
            .as_builder()
            .lock(Option::<Bytes>::None.pack())
            .build()
            .as_bytes()
            .pack();
        let unsigned = tx.as_advanced_builder().set_witnesses(witnesses).build();
        let prepared = PreparedTransfer {
            fee_shannons: 1_000_000,
            indexer_tip_before_build: 0,
            unsigned: unsigned.clone(),
        };
        let signed = crate::post_quantum_tx::sign_prepared_with_provider(
            prepared,
            &key,
            &Script::from(&Address::from_str(&descriptor.post_quantum_address().unwrap()).unwrap()),
            &context,
        )
        .unwrap();
        assert_eq!(
            signed.transaction.hash,
            JsonTransactionView::from(unsigned).hash
        );
        let signed_packed: ckb_types::packed::Transaction = signed.transaction.inner.into();
        let signed_view = signed_packed.into_view();
        context.verify_tx_fee(&signed_view, 1_000).unwrap();
    }

    #[test]
    fn post_quantum_transfer_requires_a_deployed_sender_lock() {
        assert!(matches!(
            prepare_post_quantum_transfer(&request()),
            Err(TransferError::UnsupportedPostQuantumLock)
        ));
    }

    #[test]
    fn enforce_occupied_capacity_before_network_access() {
        let mut request = request();
        request.amount_shannons = 60 * 100_000_000;
        assert!(matches!(
            prepare_transfer(&request),
            Err(TransferError::BelowOccupiedCapacity { .. })
        ));
    }

    #[test]
    fn reject_zero_fee_rate_before_network_access() {
        let mut request = request();
        request.fee_rate = 0;
        assert!(matches!(
            prepare_transfer(&request),
            Err(TransferError::InvalidAmountOrFee)
        ));
    }

    #[test]
    fn balanced_transaction_uses_plain_sender_cells_and_real_fee() {
        let sender_lock = Script::from(&parse_address(SENDER, NetworkType::Mainnet).unwrap());
        let receiver_lock = Script::from(&parse_address(RECEIVER, NetworkType::Mainnet).unwrap());
        let output = CellOutput::new_builder()
            .capacity(100 * 100_000_000u64)
            .lock(receiver_lock.clone())
            .build();
        let mut context = Context::default();
        context.add_simple_live_cell(
            random_out_point(),
            sender_lock.clone(),
            Some(200 * 100_000_000),
        );
        let dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
        context.add_cell_dep_map(ScriptId::new_type(SIGHASH_TYPE_HASH), dep);
        let tx = build_balanced_transfer(
            sender_lock.clone(),
            output,
            1_000,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        assert_eq!(tx.inputs().len(), 1);
        assert_eq!(tx.outputs().len(), 2);
        assert_eq!(tx.output(0).unwrap().lock(), receiver_lock);
        assert_eq!(tx.output(1).unwrap().lock(), sender_lock);
        let requested_output = tx.output(0).unwrap();
        let fee = validate_plain_transfer(&tx, &sender_lock, &requested_output, &context).unwrap();
        assert!(fee > 0 && fee < 1_000_000);
        context.verify_tx_fee(&tx, 1_000).unwrap();
        let unexpected = tx
            .as_advanced_builder()
            .set_outputs(vec![
                CellOutput::new_builder()
                    .capacity(100 * 100_000_000u64)
                    .lock(sender_lock.clone())
                    .build(),
            ])
            .set_outputs_data(vec![Bytes::default().pack()])
            .build();
        assert!(matches!(
            validate_plain_transfer(&unexpected, &sender_lock, &requested_output, &context),
            Err(TransferError::UnexpectedOutput)
        ));
    }

    #[test]
    fn typed_and_data_cells_cannot_fund_plain_transfer() {
        let sender_lock = Script::from(&parse_address(SENDER, NetworkType::Mainnet).unwrap());
        let receiver_lock = Script::from(&parse_address(RECEIVER, NetworkType::Mainnet).unwrap());
        let output = CellOutput::new_builder()
            .capacity(100 * 100_000_000u64)
            .lock(receiver_lock.clone())
            .build();
        let mut context = Context::default();
        let typed = CellOutput::new_builder()
            .capacity(300 * 100_000_000u64)
            .lock(sender_lock.clone())
            .type_(Some(receiver_lock).pack())
            .build();
        context.add_live_cell(
            CellInput::new(random_out_point(), 0),
            typed,
            Bytes::default(),
            None,
        );
        let data = CellOutput::new_builder()
            .capacity(300 * 100_000_000u64)
            .lock(sender_lock.clone())
            .build();
        context.add_live_cell(
            CellInput::new(random_out_point(), 0),
            data,
            Bytes::from(vec![1]),
            None,
        );
        let dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
        context.add_cell_dep_map(ScriptId::new_type(SIGHASH_TYPE_HASH), dep);
        assert!(
            build_balanced_transfer(
                sender_lock,
                output,
                1_000,
                &mut context.to_live_cells_context(),
                &context,
                &context,
                &context,
            )
            .is_err()
        );
    }
}
