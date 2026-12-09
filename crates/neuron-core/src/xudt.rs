//! Basic xUDT issuance with zero extension flags.

use crate::{IndexerAddressSource, IndexerError, PreparedTransfer};
use ckb_sdk::constants::SIGHASH_TYPE_HASH;
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellDepResolver, DefaultCellCollector, DefaultCellDepResolver, DefaultHeaderDepResolver,
    DefaultTransactionDependencyProvider, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::CapacityBalancer;
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::bytes::Bytes;
use ckb_types::core::{
    BlockView, Capacity, DepType, FeeRate, ScriptHashType, TransactionBuilder, TransactionView,
};
use ckb_types::packed::{Byte32, CellDep, CellOutput, OutPoint, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::str::FromStr;
use thiserror::Error;

const DATA_HASH: &str = "50bd8d6680b8b9cf98b73f3c08faf8b2a21914311954118ad6609be6e78a1b95";
const MAINNET_DEP: &str = "c07844ce21b38e4b071dd0e1ee3b0e27afd8d7532491327f39b786343f558ab7";
const TESTNET_DEP: &str = "bf6fb538763efec2a70a6a3dcb7242787087e1030c4e7d86585bc63a9d337f5f";

pub struct XudtIssueRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub receiver: &'a str,
    pub amount: u128,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
}

#[derive(Debug, Error)]
pub enum XudtError {
    #[error("Sender and receiver must be standard CKB addresses on the selected network")]
    InvalidAddress,
    #[error("Token amount and fee settings must be greater than zero")]
    InvalidAmount,
    #[error("Official xUDT deployment is missing or has a different code hash")]
    Deployment,
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure the CKB RPC client or cell collector")]
    ClientConfiguration,
    #[error("Could not resolve the standard lock dependency")]
    LockDependency,
    #[error("Could not balance xUDT issuance: {0}")]
    Balance(String),
    #[error("Could not inspect issuance inputs: {0}")]
    InputLookup(String),
    #[error("Issuance transaction contains an unexpected input or output")]
    UnexpectedTransaction,
    #[error("Issuance capacity arithmetic overflowed or outputs exceed inputs")]
    CapacityOverflow,
    #[error("The xUDT output does not have enough capacity")]
    OccupiedCapacity,
    #[error("Prepared fee {actual} exceeds configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

pub fn basic_xudt_type(sender_lock: &Script) -> Script {
    let mut args = Vec::with_capacity(36);
    args.extend_from_slice(sender_lock.calc_script_hash().as_slice());
    args.extend_from_slice(&0u32.to_le_bytes());
    Script::new_builder()
        .code_hash(
            Byte32::from_slice(&hex::decode(DATA_HASH).expect("fixed hash"))
                .expect("fixed hash length"),
        )
        .hash_type(ScriptHashType::Data1)
        .args(Bytes::from(args))
        .build()
}

pub fn prepare_basic_xudt_issue(
    request: &XudtIssueRequest<'_>,
) -> Result<(PreparedTransfer, Script), XudtError> {
    if request.amount == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(XudtError::InvalidAmount);
    }
    let sender = Address::from_str(request.sender).map_err(|_| XudtError::InvalidAddress)?;
    let receiver = Address::from_str(request.receiver).map_err(|_| XudtError::InvalidAddress)?;
    if sender.network() != request.network || receiver.network() != request.network {
        return Err(XudtError::InvalidAddress);
    }
    let sender_lock = Script::from(&sender);
    let receiver_lock = Script::from(&receiver);
    if !is_standard(&sender_lock) || !is_standard(&receiver_lock) {
        return Err(XudtError::InvalidAddress);
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|_| XudtError::ClientConfiguration)?;
    let xudt_dep = verify_deployment(&node, request.network)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(XudtError::MissingGenesis)?;
    let deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|_| XudtError::LockDependency)?;
    let headers = DefaultHeaderDepResolver::new(request.node_url);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|_| XudtError::ClientConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let type_script = basic_xudt_type(&sender_lock);
    let (tx, fee) = build_issue(
        sender_lock,
        receiver_lock,
        type_script.clone(),
        request.amount,
        request.fee_rate,
        xudt_dep,
        &mut collector,
        &deps,
        &headers,
        &tx_deps,
    )?;
    if fee > request.max_fee_shannons {
        return Err(XudtError::FeeTooHigh {
            actual: fee,
            limit: request.max_fee_shannons,
        });
    }
    Ok((
        PreparedTransfer {
            fee_shannons: fee,
            indexer_tip_before_build: source.initial_indexer_tip(),
            unsigned: tx,
        },
        type_script,
    ))
}

fn is_standard(lock: &Script) -> bool {
    lock.code_hash() == SIGHASH_TYPE_HASH.pack()
        && lock.hash_type() == ScriptHashType::Type.into()
        && lock.args().raw_data().len() == 20
}

fn verify_deployment(node: &CkbRpcClient, network: NetworkType) -> Result<CellDep, XudtError> {
    let tx_hash = match network {
        NetworkType::Mainnet => MAINNET_DEP,
        NetworkType::Testnet => TESTNET_DEP,
        _ => return Err(XudtError::Deployment),
    };
    let out_point = OutPoint::new_builder()
        .tx_hash(
            Byte32::from_slice(&hex::decode(tx_hash).expect("fixed hash"))
                .expect("fixed hash length"),
        )
        .index(0u32)
        .build();
    let result = node.get_live_cell(out_point.clone().into(), true)?;
    let expected = Byte32::from_slice(&hex::decode(DATA_HASH).expect("fixed hash"))
        .expect("fixed hash length");
    if result.status != "live"
        || result
            .cell
            .and_then(|cell| cell.data)
            .is_none_or(|data| data.hash.pack() != expected)
    {
        return Err(XudtError::Deployment);
    }
    Ok(CellDep::new_builder()
        .out_point(out_point)
        .dep_type(DepType::Code)
        .build())
}

#[allow(clippy::too_many_arguments)]
fn build_issue(
    sender_lock: Script,
    receiver_lock: Script,
    type_script: Script,
    amount: u128,
    fee_rate: u64,
    xudt_dep: CellDep,
    collector: &mut dyn ckb_sdk::traits::CellCollector,
    deps: &dyn CellDepResolver,
    headers: &dyn ckb_sdk::traits::HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<(TransactionView, u64), XudtError> {
    let output = CellOutput::new_builder()
        .lock(receiver_lock)
        .type_(Some(type_script).pack())
        .build();
    let data = Bytes::copy_from_slice(&amount.to_le_bytes());
    let occupied = output
        .occupied_capacity(Capacity::bytes(data.len()).map_err(|_| XudtError::OccupiedCapacity)?)
        .map_err(|_| XudtError::OccupiedCapacity)?
        .as_u64();
    let output = output.as_builder().capacity(occupied).build();
    let base = TransactionBuilder::default()
        .cell_dep(xudt_dep.clone())
        .output(output.clone())
        .output_data(data.pack())
        .build();
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let mut balancer = CapacityBalancer::new_simple(sender_lock.clone(), placeholder, fee_rate);
    let tx = balancer
        .balance_tx_capacity(&base, collector, tx_deps, deps, headers)
        .map_err(|error| XudtError::Balance(error.to_string()))?;
    let fee = validate_issue(
        &tx,
        &sender_lock,
        &output,
        amount,
        &xudt_dep,
        tx_deps,
        fee_rate,
    )?;
    Ok((tx, fee))
}

fn validate_issue(
    tx: &TransactionView,
    sender_lock: &Script,
    output: &CellOutput,
    amount: u128,
    xudt_dep: &CellDep,
    tx_deps: &dyn TransactionDependencyProvider,
    fee_rate: u64,
) -> Result<u64, XudtError> {
    if tx.inputs().is_empty()
        || tx.outputs().len() > 2
        || tx.output(0) != Some(output.clone())
        || !tx.cell_deps().into_iter().any(|dep| dep == *xudt_dep)
        || tx
            .outputs_data()
            .get(0)
            .is_none_or(|data| data.raw_data().as_ref() != amount.to_le_bytes())
    {
        return Err(XudtError::UnexpectedTransaction);
    }
    let mut input_capacity = 0u64;
    for input in tx.inputs() {
        let since: u64 = input.since().unpack();
        if since != 0 {
            return Err(XudtError::UnexpectedTransaction);
        }
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|error| XudtError::InputLookup(error.to_string()))?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|error| XudtError::InputLookup(error.to_string()))?;
        if cell.lock() != *sender_lock || cell.type_().to_opt().is_some() || !data.is_empty() {
            return Err(XudtError::UnexpectedTransaction);
        }
        input_capacity = input_capacity
            .checked_add(cell.capacity().unpack())
            .ok_or(XudtError::CapacityOverflow)?;
    }
    for (index, cell) in tx.outputs().into_iter().enumerate().skip(1) {
        if index != 1
            || cell.lock() != *sender_lock
            || cell.type_().to_opt().is_some()
            || tx
                .outputs_data()
                .get(index)
                .is_none_or(|data| !data.raw_data().is_empty())
        {
            return Err(XudtError::UnexpectedTransaction);
        }
    }
    let output_capacity = tx
        .outputs()
        .into_iter()
        .try_fold(0u64, |sum, cell| sum.checked_add(cell.capacity().unpack()))
        .ok_or(XudtError::CapacityOverflow)?;
    let fee = input_capacity
        .checked_sub(output_capacity)
        .ok_or(XudtError::CapacityOverflow)?;
    let required = FeeRate::from_u64(fee_rate)
        .fee(tx.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee < required {
        return Err(XudtError::UnexpectedTransaction);
    }
    Ok(fee)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ckb_sdk::test_util::{Context, random_out_point};
    use ckb_sdk::types::ScriptId;

    #[test]
    fn basic_issuance_balances_capacity_and_preserves_token_amount() {
        let lock = Script::new_builder()
            .code_hash(SIGHASH_TYPE_HASH.pack())
            .hash_type(ScriptHashType::Type)
            .args(Bytes::from(vec![1; 20]))
            .build();
        let mut context = Context::default();
        context.add_simple_live_cell(random_out_point(), lock.clone(), Some(500 * 100_000_000));
        let lock_dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(
            lock_dep.clone(),
            CellOutput::default(),
            Bytes::default(),
            None,
        );
        context.add_cell_dep_map(ScriptId::from(&lock), lock_dep);
        let xudt_dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(
            xudt_dep.clone(),
            CellOutput::default(),
            Bytes::default(),
            None,
        );
        let amount = u128::MAX - 1;
        let (tx, fee) = build_issue(
            lock.clone(),
            lock.clone(),
            basic_xudt_type(&lock),
            amount,
            1_000,
            xudt_dep,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        assert_eq!(
            tx.outputs_data().get(0).unwrap().raw_data().as_ref(),
            amount.to_le_bytes()
        );
        assert!(fee > 0);
        let args = tx
            .output(0)
            .unwrap()
            .type_()
            .to_opt()
            .unwrap()
            .args()
            .raw_data();
        assert_eq!(&args[0..32], lock.calc_script_hash().as_slice());
        assert_eq!(&args[32..], &[0, 0, 0, 0]);
    }
}
