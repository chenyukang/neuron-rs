//! Plain CKB deposits and owner withdrawal for Anyone-Can-Pay cells.

use crate::signing::{
    sign_acp_owner_view, sign_acp_owner_view_from_master, sign_acp_view, sign_acp_view_from_master,
};
use crate::transfer::{build_send_all_transaction, is_standard_sighash_lock};
use crate::{
    Branch, CellKind, IndexerAddressSource, PreparedTransfer, SendAllRequest, SignError,
    TransferError, TransferRequest,
};
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::constants::{ACP_TYPE_HASH_AGGRON, ACP_TYPE_HASH_LINA, SIGHASH_TYPE_HASH};
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellCollector, CellDepResolver, DefaultCellCollector, DefaultCellDepResolver,
    DefaultHeaderDepResolver, DefaultTransactionDependencyProvider, SecpCkbRawKeySigner,
    TransactionDependencyProvider, ValueRangeOption,
};
use ckb_sdk::tx_builder::acp::{AcpTransferBuilder, AcpTransferReceiver};
use ckb_sdk::tx_builder::{CapacityBalancer, TxBuilder};
use ckb_sdk::types::{Address, NetworkType, ScriptId};
use ckb_sdk::unlock::{AcpUnlocker, ScriptUnlocker, SecpSighashUnlocker};
use ckb_types::H256;
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, DepType, ScriptHashType, TransactionView};
use ckb_types::packed::{CellDep, OutPoint, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;

const MAINNET_ACP_DEP_TX: &str = "4153a2014952d7cac45f285ce9a7c5c0c0e1b21f2d378b82ac1433cb11c25c4d";
const TESTNET_ACP_DEP_TX: &str = "ec26b0f85ed839ece5f11c4c4e837ec359f5adc4420410f6453b1f6b60fb96a6";

pub(crate) fn acp_dep(network: NetworkType) -> Result<CellDep, TransferError> {
    let hash = match network {
        NetworkType::Mainnet => MAINNET_ACP_DEP_TX,
        NetworkType::Testnet => TESTNET_ACP_DEP_TX,
        _ => return Err(TransferError::UnsupportedLock),
    };
    let tx_hash = H256::from_str(hash).expect("fixed ACP dependency hash");
    Ok(CellDep::new_builder()
        .out_point(OutPoint::new(tx_hash.pack(), 0))
        .dep_type(DepType::DepGroup)
        .build())
}

fn is_official_acp_lock(script: &Script, network: NetworkType) -> bool {
    let code_hash = match network {
        NetworkType::Mainnet => ACP_TYPE_HASH_LINA,
        NetworkType::Testnet => ACP_TYPE_HASH_AGGRON,
        _ => return false,
    };
    script.code_hash() == code_hash.pack()
        && script.hash_type() == ScriptHashType::Type.into()
        && script.args().raw_data().len() == 20
}

/// Add plain CKB to one existing ACP cell without possessing its owner's key.
/// The ACP cell is consumed and recreated with its lock, type, and data kept.
pub fn prepare_acp_deposit(
    request: &TransferRequest<'_>,
    excluded: &[OutPoint],
) -> Result<PreparedTransfer, TransferError> {
    if request.amount_shannons == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(TransferError::InvalidAmountOrFee);
    }
    let sender = Address::from_str(request.sender).map_err(|_| TransferError::InvalidAddress)?;
    let receiver =
        Address::from_str(request.receiver).map_err(|_| TransferError::InvalidAddress)?;
    if sender.network() != request.network || receiver.network() != request.network {
        return Err(TransferError::InvalidAddress);
    }
    let sender_lock = Script::from(&sender);
    let acp_lock = Script::from(&receiver);
    if !is_standard_sighash_lock(&sender_lock) || !is_official_acp_lock(&acp_lock, request.network)
    {
        return Err(TransferError::UnsupportedLock);
    }

    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let inventory = source.address_inventory(request.receiver, 10_000)?;
    let plain: Vec<_> = inventory
        .cells
        .iter()
        .filter(|cell| cell.category == CellKind::Plain)
        .collect();
    if plain.len() != 1 {
        return Err(TransferError::AcpPlainCellCount);
    }
    let acp_input = OutPoint::from(plain[0].out_point.clone());
    if excluded.contains(&acp_input) {
        return Err(TransferError::SelectedCellUnavailable);
    }
    let old_capacity = plain[0].capacity_shannons;
    let new_capacity = old_capacity
        .checked_add(request.amount_shannons)
        .ok_or(TransferError::CapacityOverflow)?;

    let node = CkbRpcClient::new_with_timeout(request.node_url, Duration::from_secs(15))
        .map_err(|_| TransferError::ClientConfiguration)?;
    let acp_dep = acp_dep(request.network)?;
    let dependency = node.get_live_cell(acp_dep.out_point().into(), false)?;
    if dependency.status != "live" {
        return Err(TransferError::AcpDeployment);
    }
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(TransferError::MissingGenesis)?;
    let mut cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| TransferError::CellDeps(error.to_string()))?;
    let sender_dep = cell_deps
        .resolve(&sender_lock)
        .ok_or_else(|| TransferError::CellDeps("standard lock dependency is missing".into()))?;
    cell_deps.insert(
        ScriptId::from(&acp_lock),
        acp_dep.clone(),
        "Anyone-Can-Pay lock".into(),
    );
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector =
        DefaultCellCollector::new_with_timeout(request.node_url, Duration::from_secs(15))
            .map_err(|_| TransferError::CollectorConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    for point in excluded {
        collector.lock_cell(point.clone(), u64::MAX)?;
    }
    for cell in inventory.cells {
        let point = OutPoint::from(cell.out_point);
        if point != acp_input {
            collector.lock_cell(point, u64::MAX)?;
        }
    }

    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let balancer = CapacityBalancer::new_simple(sender_lock.clone(), placeholder, request.fee_rate);
    let mut unlockers: HashMap<ScriptId, Box<dyn ScriptUnlocker>> = HashMap::new();
    unlockers.insert(
        ScriptId::new_type(SIGHASH_TYPE_HASH),
        Box::new(SecpSighashUnlocker::from(
            Box::<SecpCkbRawKeySigner>::default() as Box<_>,
        )),
    );
    unlockers.insert(
        ScriptId::from(&acp_lock),
        Box::new(AcpUnlocker::from(
            Box::<SecpCkbRawKeySigner>::default() as Box<_>
        )),
    );
    let builder = AcpTransferBuilder::new(vec![AcpTransferReceiver::new(
        acp_lock.clone(),
        request.amount_shannons,
    )]);
    let tx = builder.build_balanced(
        &mut collector,
        &cell_deps,
        &header_deps,
        &tx_deps,
        &balancer,
        &unlockers,
    )?;
    let fee_shannons = validate_acp_deposit(
        &tx,
        &sender_lock,
        &acp_lock,
        &acp_input,
        old_capacity,
        new_capacity,
        &acp_dep,
        &sender_dep,
        &tx_deps,
    )?;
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

#[allow(clippy::too_many_arguments)]
fn validate_acp_deposit(
    tx: &TransactionView,
    sender_lock: &Script,
    acp_lock: &Script,
    acp_input: &OutPoint,
    old_capacity: u64,
    new_capacity: u64,
    acp_dep: &CellDep,
    sender_dep: &CellDep,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<u64, TransferError> {
    if tx.inputs().len() < 2
        || !(1..=2).contains(&tx.outputs().len())
        || tx.cell_deps().len() != 2
        || !tx.cell_deps().into_iter().any(|dep| dep == *acp_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == *sender_dep)
        || tx
            .inputs()
            .get(0)
            .is_none_or(|input| input.previous_output() != *acp_input)
    {
        return Err(TransferError::UnexpectedOutput);
    }
    let acp_output = tx.output(0).ok_or(TransferError::UnexpectedOutput)?;
    if acp_output.lock() != *acp_lock
        || acp_output.type_().to_opt().is_some()
        || Unpack::<u64>::unpack(&acp_output.capacity()) != new_capacity
    {
        return Err(TransferError::UnexpectedOutput);
    }
    if tx.outputs().len() == 2 {
        let change = tx.output(1).ok_or(TransferError::UnexpectedOutput)?;
        if change.lock() != *sender_lock || change.type_().to_opt().is_some() {
            return Err(TransferError::UnexpectedOutput);
        }
    }
    if tx.outputs_data().len() != tx.outputs().len()
        || tx
            .outputs_data()
            .into_iter()
            .any(|data| !data.raw_data().is_empty())
    {
        return Err(TransferError::UnexpectedOutput);
    }
    if tx.witnesses().len() != tx.inputs().len()
        || tx
            .witnesses()
            .get(0)
            .is_none_or(|witness| !witness.raw_data().is_empty())
    {
        return Err(TransferError::UnexpectedOutput);
    }
    let mut input_total = 0u64;
    for (index, input) in tx.inputs().into_iter().enumerate() {
        if Unpack::<u64>::unpack(&input.since()) != 0 {
            return Err(TransferError::UnsafeInput);
        }
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|error| TransferError::InputLookup(error.to_string()))?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|error| TransferError::InputLookup(error.to_string()))?;
        let expected = if index == 0 { acp_lock } else { sender_lock };
        if cell.lock() != *expected || cell.type_().to_opt().is_some() || !data.is_empty() {
            return Err(TransferError::UnsafeInput);
        }
        if index == 0 && Unpack::<u64>::unpack(&cell.capacity()) != old_capacity {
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

/// Close exactly one plain ACP cell controlled by the sender's key. The
/// standard output holds the cell's capacity less the network fee.
pub fn prepare_acp_withdrawal(
    request: &SendAllRequest<'_>,
    excluded: &[OutPoint],
) -> Result<PreparedTransfer, TransferError> {
    if request.fee_rate == 0 || request.max_fee_shannons == 0 || request.max_cells == 0 {
        return Err(TransferError::InvalidAmountOrFee);
    }
    let sender = Address::from_str(request.sender).map_err(|_| TransferError::InvalidAddress)?;
    let receiver =
        Address::from_str(request.receiver).map_err(|_| TransferError::InvalidAddress)?;
    if sender.network() != request.network || receiver.network() != request.network {
        return Err(TransferError::InvalidAddress);
    }
    let sender_lock = Script::from(&sender);
    let receiver_lock = Script::from(&receiver);
    if !is_standard_sighash_lock(&sender_lock) || !is_standard_sighash_lock(&receiver_lock) {
        return Err(TransferError::UnsupportedLock);
    }
    let acp_address = crate::acp_address_for_standard(request.sender)
        .map_err(|_| TransferError::AcpReceiverMismatch)?;
    let acp_lock = Script::from(
        &Address::from_str(&acp_address).map_err(|_| TransferError::AcpReceiverMismatch)?,
    );
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let inventory = source.address_inventory(&acp_address, request.max_cells)?;
    let plain: Vec<_> = inventory
        .cells
        .iter()
        .filter(|cell| cell.category == CellKind::Plain)
        .collect();
    if plain.len() != 1 {
        return Err(TransferError::AcpPlainCellCount);
    }
    let point = OutPoint::from(plain[0].out_point.clone());
    if excluded.contains(&point) {
        return Err(TransferError::SelectedCellUnavailable);
    }
    let node = CkbRpcClient::new_with_timeout(request.node_url, Duration::from_secs(15))
        .map_err(|_| TransferError::ClientConfiguration)?;
    let dependency = acp_dep(request.network)?;
    let deployment = node.get_live_cell(dependency.out_point().into(), false)?;
    if deployment.status != "live" {
        return Err(TransferError::AcpDeployment);
    }
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(TransferError::MissingGenesis)?;
    let mut cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| TransferError::CellDeps(error.to_string()))?;
    cell_deps.insert(
        ScriptId::from(&acp_lock),
        dependency,
        "Anyone-Can-Pay lock".into(),
    );
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector =
        DefaultCellCollector::new_with_timeout(request.node_url, Duration::from_secs(15))
            .map_err(|_| TransferError::CollectorConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let mut query = ckb_sdk::traits::CellQueryOptions::new_lock(acp_lock.clone());
    query.script_search_mode = Some(ckb_sdk::rpc::ckb_indexer::SearchMode::Exact);
    query.secondary_script_len_range = Some(ValueRangeOption::new_exact(0));
    query.data_len_range = Some(ValueRangeOption::new_exact(0));
    query.with_data = Some(true);
    query.min_total_capacity = u64::MAX;
    let (cells, _) = collector.collect_live_cells(&query, false)?;
    let cells: Vec<_> = cells
        .into_iter()
        .filter(|cell| cell.out_point == point)
        .collect();
    if cells.len() != 1 {
        return Err(TransferError::SelectedCellUnavailable);
    }
    let (tx, fee_shannons) = build_send_all_transaction(
        cells,
        acp_lock,
        receiver_lock,
        request.fee_rate,
        &cell_deps,
        &tx_deps,
    )?;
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

pub fn sign_prepared_acp_deposit(
    prepared: PreparedTransfer,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<crate::signing::SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_acp_view(
        prepared.unsigned,
        &tx_deps,
        phrase,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(crate::signing::SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

pub fn sign_prepared_acp_deposit_from_master(
    prepared: PreparedTransfer,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<crate::signing::SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_acp_view_from_master(
        prepared.unsigned,
        &tx_deps,
        master,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(crate::signing::SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

pub fn sign_prepared_acp_withdrawal(
    prepared: PreparedTransfer,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<crate::signing::SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_acp_owner_view(
        prepared.unsigned,
        &tx_deps,
        phrase,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(crate::signing::SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

pub fn sign_prepared_acp_withdrawal_from_master(
    prepared: PreparedTransfer,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<crate::signing::SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_acp_owner_view_from_master(
        prepared.unsigned,
        &tx_deps,
        master,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(crate::signing::SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ckb_sdk::test_util::{Context, random_out_point};
    use ckb_types::core::TransactionBuilder;
    use ckb_types::packed::{CellInput, CellOutput};

    const SENDER: &str = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";

    #[test]
    fn deposit_validator_rejects_mismatched_acp_cell_and_output() {
        let sender_lock = Script::from(&Address::from_str(SENDER).unwrap());
        let acp_address = crate::acp_address_for_standard(SENDER).unwrap();
        let acp_lock = Script::from(&Address::from_str(&acp_address).unwrap());
        assert!(is_official_acp_lock(&acp_lock, NetworkType::Mainnet));
        assert!(!is_official_acp_lock(&acp_lock, NetworkType::Testnet));
        let acp_input = random_out_point();
        let sender_input = random_out_point();
        let mut context = Context::default();
        context.add_simple_live_cell(acp_input.clone(), acp_lock.clone(), Some(100 * 100_000_000));
        context.add_simple_live_cell(
            sender_input.clone(),
            sender_lock.clone(),
            Some(200 * 100_000_000),
        );
        let acp_dep = acp_dep(NetworkType::Mainnet).unwrap();
        let sender_dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::DepGroup)
            .build();
        let acp_output = CellOutput::new_builder()
            .capacity(101 * 100_000_000u64)
            .lock(acp_lock.clone())
            .build();
        let change = CellOutput::new_builder()
            .capacity(199 * 100_000_000u64 - 553)
            .lock(sender_lock.clone())
            .build();
        let tx = TransactionBuilder::default()
            .cell_dep(acp_dep.clone())
            .cell_dep(sender_dep.clone())
            .input(CellInput::new(acp_input.clone(), 0))
            .input(CellInput::new(sender_input, 0))
            .output(acp_output.clone())
            .output(change)
            .output_data(Bytes::default().pack())
            .output_data(Bytes::default().pack())
            .witness(Bytes::default().pack())
            .witness(Bytes::default().pack())
            .build();
        let validate = |candidate: &TransactionView| {
            validate_acp_deposit(
                candidate,
                &sender_lock,
                &acp_lock,
                &acp_input,
                100 * 100_000_000,
                101 * 100_000_000,
                &acp_dep,
                &sender_dep,
                &context,
            )
        };
        assert_eq!(validate(&tx).unwrap(), 553);
        let draining = tx
            .as_advanced_builder()
            .set_outputs(vec![
                acp_output
                    .as_builder()
                    .capacity(100 * 100_000_000u64)
                    .build(),
                tx.output(1).unwrap(),
            ])
            .build();
        assert!(matches!(
            validate(&draining),
            Err(TransferError::UnexpectedOutput)
        ));
        let missing_dep = tx
            .as_advanced_builder()
            .set_cell_deps(vec![sender_dep.clone()])
            .build();
        assert!(matches!(
            validate(&missing_dep),
            Err(TransferError::UnexpectedOutput)
        ));
        let missing_acp_input = tx
            .as_advanced_builder()
            .set_inputs(vec![
                CellInput::new(random_out_point(), 0),
                tx.inputs().get(1).unwrap(),
            ])
            .build();
        assert!(matches!(
            validate(&missing_acp_input),
            Err(TransferError::UnexpectedOutput)
        ));
    }
}
