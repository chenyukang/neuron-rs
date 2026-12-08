//! Guarded Nervos DAO deposit construction for a single Neuron address.

use crate::{Branch, IndexerAddressSource, IndexerError, SignError};
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::constants::{DAO_TYPE_HASH, SIGHASH_TYPE_HASH};
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellDepResolver, DefaultCellCollector, DefaultCellDepResolver, DefaultHeaderDepResolver,
    DefaultTransactionDependencyProvider, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::dao::{DaoDepositBuilder, DaoDepositReceiver};
use ckb_sdk::tx_builder::{CapacityBalancer, TxBuilder};
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, Capacity, ScriptHashType, TransactionView};
use ckb_types::packed::{CellOutput, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Clone)]
pub struct DaoDepositRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub amount_shannons: u64,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
}

pub struct PreparedDaoDeposit {
    pub fee_shannons: u64,
    pub indexer_tip_before_build: u64,
    pub(crate) unsigned: TransactionView,
}

pub struct SignedDaoDeposit {
    pub transaction: JsonTransactionView,
    pub fee_shannons: u64,
}

impl PreparedDaoDeposit {
    pub fn transaction(&self) -> JsonTransactionView {
        self.unsigned.clone().into()
    }
}

#[derive(Debug, Error)]
pub enum DaoDepositError {
    #[error("DAO deposit requires a Neuron secp256k1 address on the selected network")]
    InvalidSender,
    #[error("DAO deposit amount and fee settings must be greater than zero")]
    InvalidAmountOrFee,
    #[error("DAO deposit requires at least {required} shannons of occupied capacity")]
    BelowOccupiedCapacity { required: u64 },
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure the CKB RPC client or cell collector")]
    ClientConfiguration,
    #[error("Could not resolve CKB cell dependencies: {0}")]
    CellDeps(String),
    #[error("Required DAO script dependency is missing")]
    MissingDaoDep,
    #[error("The deposit builder selected a nonplain or unexpected input")]
    UnsafeInput,
    #[error("The deposit builder produced an unexpected output")]
    UnexpectedOutput,
    #[error("DAO deposit capacity arithmetic overflowed or outputs exceed inputs")]
    CapacityOverflow,
    #[error("Prepared fee {actual} shannons exceeds the configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not inspect a transaction input: {0}")]
    InputLookup(String),
    #[error("Could not build a balanced DAO deposit: {0}")]
    Build(#[from] ckb_sdk::tx_builder::TxBuilderError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
}

pub fn prepare_dao_deposit(
    request: &DaoDepositRequest<'_>,
) -> Result<PreparedDaoDeposit, DaoDepositError> {
    let sender = Address::from_str(request.sender).map_err(|_| DaoDepositError::InvalidSender)?;
    if sender.network() != request.network {
        return Err(DaoDepositError::InvalidSender);
    }
    let sender_lock = Script::from(&sender);
    if sender_lock.code_hash() != SIGHASH_TYPE_HASH.pack()
        || sender_lock.hash_type() != ScriptHashType::Type.into()
    {
        return Err(DaoDepositError::InvalidSender);
    }
    if request.amount_shannons == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(DaoDepositError::InvalidAmountOrFee);
    }
    let dao_script = Script::new_builder()
        .code_hash(DAO_TYPE_HASH.pack())
        .hash_type(ScriptHashType::Type)
        .build();
    let output = CellOutput::new_builder()
        .capacity(request.amount_shannons)
        .lock(sender_lock.clone())
        .type_(Some(dao_script.clone()).pack())
        .build();
    let data_capacity = Capacity::bytes(8).map_err(|_| DaoDepositError::CapacityOverflow)?;
    let required = output
        .occupied_capacity(data_capacity)
        .map_err(|_| DaoDepositError::CapacityOverflow)?
        .as_u64();
    if request.amount_shannons < required {
        return Err(DaoDepositError::BelowOccupiedCapacity { required });
    }

    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, Duration::from_secs(15))
        .map_err(|_| DaoDepositError::ClientConfiguration)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(DaoDepositError::MissingGenesis)?;
    let cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| DaoDepositError::CellDeps(error.to_string()))?;
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector =
        DefaultCellCollector::new_with_timeout(request.node_url, Duration::from_secs(15))
            .map_err(|_| DaoDepositError::ClientConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let tx = build_balanced_dao_deposit(
        sender_lock.clone(),
        request.amount_shannons,
        request.fee_rate,
        &mut collector,
        &cell_deps,
        &header_deps,
        &tx_deps,
    )?;
    let fee_shannons = validate_dao_deposit(
        &tx,
        &sender_lock,
        &output,
        &dao_script,
        &cell_deps,
        &tx_deps,
    )?;
    if fee_shannons > request.max_fee_shannons {
        return Err(DaoDepositError::FeeTooHigh {
            actual: fee_shannons,
            limit: request.max_fee_shannons,
        });
    }
    Ok(PreparedDaoDeposit {
        fee_shannons,
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned: tx,
    })
}

/// Sign a reviewed DAO deposit without submitting it.
pub fn sign_prepared_dao_deposit(
    prepared: PreparedDaoDeposit,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedDaoDeposit, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = crate::signing::sign_view(
        prepared.unsigned,
        &tx_deps,
        phrase,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(SignedDaoDeposit {
        transaction: signed.into(),
        fee_shannons: prepared.fee_shannons,
    })
}

pub(crate) fn build_balanced_dao_deposit(
    sender_lock: Script,
    amount_shannons: u64,
    fee_rate: u64,
    collector: &mut dyn ckb_sdk::traits::CellCollector,
    cell_deps: &dyn CellDepResolver,
    header_deps: &dyn ckb_sdk::traits::HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<TransactionView, ckb_sdk::tx_builder::TxBuilderError> {
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let balancer = CapacityBalancer::new_simple(sender_lock.clone(), placeholder, fee_rate);
    DaoDepositBuilder::new(vec![DaoDepositReceiver::new(sender_lock, amount_shannons)])
        .build_balanced(
            collector,
            cell_deps,
            header_deps,
            tx_deps,
            &balancer,
            &HashMap::new(),
        )
}

pub(crate) fn validate_dao_deposit(
    tx: &TransactionView,
    sender_lock: &Script,
    requested_output: &CellOutput,
    dao_script: &Script,
    cell_deps: &dyn CellDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<u64, DaoDepositError> {
    if tx.inputs().is_empty() || !(1..=2).contains(&tx.outputs().len()) {
        return Err(DaoDepositError::UnexpectedOutput);
    }
    if tx.output(0) != Some(requested_output.clone())
        || tx.outputs_data().get(0).map(|data| data.raw_data()) != Some(Bytes::from(vec![0u8; 8]))
    {
        return Err(DaoDepositError::UnexpectedOutput);
    }
    if tx.outputs().len() == 2 {
        let change = tx.output(1).ok_or(DaoDepositError::UnexpectedOutput)?;
        if change.lock() != *sender_lock
            || change.type_().to_opt().is_some()
            || tx
                .outputs_data()
                .get(1)
                .is_none_or(|data| !data.raw_data().is_empty())
        {
            return Err(DaoDepositError::UnexpectedOutput);
        }
    }
    let dao_dep = cell_deps
        .resolve(dao_script)
        .ok_or(DaoDepositError::MissingDaoDep)?;
    if !tx.cell_deps().into_iter().any(|dep| dep == dao_dep) {
        return Err(DaoDepositError::MissingDaoDep);
    }
    let mut input_total = 0u64;
    for input in tx.inputs() {
        let since: u64 = input.since().unpack();
        if since != 0 {
            return Err(DaoDepositError::UnsafeInput);
        }
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|error| DaoDepositError::InputLookup(error.to_string()))?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|error| DaoDepositError::InputLookup(error.to_string()))?;
        if cell.lock() != *sender_lock || cell.type_().to_opt().is_some() || !data.is_empty() {
            return Err(DaoDepositError::UnsafeInput);
        }
        input_total = input_total
            .checked_add(cell.capacity().unpack())
            .ok_or(DaoDepositError::CapacityOverflow)?;
    }
    let output_total = tx
        .outputs()
        .into_iter()
        .try_fold(0u64, |sum, output| {
            sum.checked_add(output.capacity().unpack())
        })
        .ok_or(DaoDepositError::CapacityOverflow)?;
    input_total
        .checked_sub(output_total)
        .ok_or(DaoDepositError::CapacityOverflow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ckb_sdk::test_util::{Context, random_out_point};
    use ckb_sdk::types::ScriptId;
    use ckb_types::core::DepType;
    use ckb_types::packed::CellDep;

    const SENDER: &str = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn deposit_requires_occupied_capacity_before_network_access() {
        let request = DaoDepositRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Mainnet,
            sender: SENDER,
            amount_shannons: 1,
            fee_rate: 1_000,
            max_fee_shannons: 100_000_000,
        };
        assert!(matches!(
            prepare_dao_deposit(&request),
            Err(DaoDepositError::BelowOccupiedCapacity { .. })
        ));
    }

    #[test]
    fn balanced_deposit_uses_plain_inputs_and_dao_output() {
        let sender = Script::from(&Address::from_str(SENDER).unwrap());
        let dao_script = Script::new_builder()
            .code_hash(DAO_TYPE_HASH.pack())
            .hash_type(ScriptHashType::Type)
            .build();
        let amount = 120 * 100_000_000u64;
        let expected = CellOutput::new_builder()
            .capacity(amount)
            .lock(sender.clone())
            .type_(Some(dao_script.clone()).pack())
            .build();
        let mut context = Context::default();
        context.add_simple_live_cell(random_out_point(), sender.clone(), Some(200 * 100_000_000));
        for hash in [SIGHASH_TYPE_HASH, DAO_TYPE_HASH] {
            let dep = CellDep::new_builder()
                .out_point(random_out_point())
                .dep_type(DepType::Code)
                .build();
            context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
            context.add_cell_dep_map(ScriptId::new_type(hash), dep);
        }
        let tx = build_balanced_dao_deposit(
            sender.clone(),
            amount,
            1_000,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        let fee =
            validate_dao_deposit(&tx, &sender, &expected, &dao_script, &context, &context).unwrap();
        assert!(fee > 0 && fee < 1_000_000);
        assert_eq!(tx.output(0), Some(expected.clone()));
        assert_eq!(
            tx.outputs_data().get(0).unwrap().raw_data(),
            Bytes::from(vec![0; 8])
        );
        context.verify_tx_fee(&tx, 1_000).unwrap();
        let signed = crate::signing::sign_view(
            tx.clone(),
            &context,
            PHRASE,
            Branch::Receiving,
            0,
            NetworkType::Mainnet,
            SENDER,
        )
        .unwrap();
        assert_eq!(signed.hash(), tx.hash());
        assert_ne!(signed.witnesses().as_bytes(), tx.witnesses().as_bytes());

        let tampered = tx
            .as_advanced_builder()
            .set_outputs_data(vec![
                Bytes::from(vec![1; 8]).pack(),
                Bytes::default().pack(),
            ])
            .build();
        assert!(matches!(
            validate_dao_deposit(
                &tampered,
                &sender,
                &expected,
                &dao_script,
                &context,
                &context
            ),
            Err(DaoDepositError::UnexpectedOutput)
        ));
    }
}
