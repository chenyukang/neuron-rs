//! Basic sUDT and xUDT issuance and transfers.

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
const SUDT_MAINNET_CODE_HASH: &str =
    "5e7a36a77e68eecc013dfa2fe6a23f3b6c344b04005808694ae6dd45eea4cfd5";
const SUDT_TESTNET_CODE_HASH: &str =
    "c5e5dcf215925f7ef4dfaf5f4b4f105bc321c02776d6e7d52a1db3fcd9d011a4";
const SUDT_MAINNET_DEP: &str = "c7813f6a415144643970c2e88e0bb6ca6a8edc5dd7c1022746f628284a9936d5";
const SUDT_TESTNET_DEP: &str = "e12877ebd2c3c364dc46c5c992bcfaf4fee33fa13eebdf82c591fc9825aab769";

pub struct XudtTransferRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub receiver: &'a str,
    pub type_args: &'a str,
    pub amount: u128,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
    pub max_cells: u32,
}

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
    #[error("Sender or receiver address is invalid or unsupported on the selected network")]
    InvalidAddress,
    #[error("Cheque lock does not match the supplied standard sender and recipient")]
    ChequeReceiverMismatch,
    #[error("ACP lock does not match the supplied standard recipient")]
    AcpReceiverMismatch,
    #[error("An ACP cell of this token type already exists")]
    AcpCellExists,
    #[error("Token amount and fee settings must be greater than zero")]
    InvalidAmount,
    #[error("Token type args are invalid for the selected standard")]
    InvalidTypeArgs,
    #[error("No matching token cells are available at this address")]
    NoTokenCells,
    #[error("Matching token cells cannot cover the requested amount")]
    InsufficientToken,
    #[error("The cell scan limit must be greater than zero")]
    InvalidCellLimit,
    #[error("Official token deployment is missing or has a different code hash")]
    Deployment,
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure the CKB RPC client or cell collector")]
    ClientConfiguration,
    #[error("Could not resolve the standard lock dependency")]
    LockDependency,
    #[error("Could not balance token transaction: {0}")]
    Balance(String),
    #[error("Could not inspect token transaction inputs: {0}")]
    InputLookup(String),
    #[error("Token transaction contains an unexpected input or output")]
    UnexpectedTransaction,
    #[error("Token transaction capacity arithmetic overflowed or outputs exceed inputs")]
    CapacityOverflow,
    #[error("A token output does not have enough capacity")]
    OccupiedCapacity,
    #[error("Prepared fee {actual} exceeds configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

pub fn basic_xudt_type_from_args(args: &str) -> Result<Script, XudtError> {
    let bytes =
        hex::decode(args.trim_start_matches("0x")).map_err(|_| XudtError::InvalidTypeArgs)?;
    if bytes.len() != 36 || bytes[32..] != [0; 4] {
        return Err(XudtError::InvalidTypeArgs);
    }
    Ok(Script::new_builder()
        .code_hash(
            Byte32::from_slice(&hex::decode(DATA_HASH).expect("fixed hash"))
                .expect("fixed hash length"),
        )
        .hash_type(ScriptHashType::Data1)
        .args(Bytes::from(bytes))
        .build())
}

pub fn prepare_basic_xudt_transfer(
    request: &XudtTransferRequest<'_>,
) -> Result<PreparedTransfer, XudtError> {
    let type_script = basic_xudt_type_from_args(request.type_args)?;
    prepare_token_transfer(request, type_script, verify_deployment, false)
}

pub fn prepare_basic_sudt_transfer(
    request: &XudtTransferRequest<'_>,
) -> Result<PreparedTransfer, XudtError> {
    let type_script = basic_sudt_type_from_args(request.type_args, request.network)?;
    prepare_token_transfer(request, type_script, verify_sudt_deployment, false)
}

/// Create a new sUDT Cheque cell for a standard recipient. The Cheque lock is
/// derived from the complete sender and recipient lock scripts, then matched
/// against the request's receiver before any network access.
pub fn prepare_basic_sudt_cheque_issue(
    request: &XudtTransferRequest<'_>,
    recipient: &str,
) -> Result<PreparedTransfer, XudtError> {
    let expected = crate::cheque_address(request.sender, recipient)
        .map_err(|_| XudtError::ChequeReceiverMismatch)?;
    if request.receiver != expected {
        return Err(XudtError::ChequeReceiverMismatch);
    }
    let type_script = basic_sudt_type_from_args(request.type_args, request.network)?;
    prepare_token_transfer(request, type_script, verify_sudt_deployment, true)
}

pub fn prepare_basic_xudt_acp_create(
    request: &XudtTransferRequest<'_>,
    recipient: &str,
) -> Result<PreparedTransfer, XudtError> {
    let type_script = basic_xudt_type_from_args(request.type_args)?;
    prepare_token_acp_create(request, recipient, type_script, verify_deployment)
}

pub fn prepare_basic_sudt_acp_create(
    request: &XudtTransferRequest<'_>,
    recipient: &str,
) -> Result<PreparedTransfer, XudtError> {
    let type_script = basic_sudt_type_from_args(request.type_args, request.network)?;
    prepare_token_acp_create(request, recipient, type_script, verify_sudt_deployment)
}

fn prepare_token_acp_create(
    request: &XudtTransferRequest<'_>,
    recipient: &str,
    type_script: Script,
    verify: fn(&CkbRpcClient, NetworkType) -> Result<CellDep, XudtError>,
) -> Result<PreparedTransfer, XudtError> {
    if request.amount == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(XudtError::InvalidAmount);
    }
    if request.max_cells == 0 {
        return Err(XudtError::InvalidCellLimit);
    }
    let expected =
        crate::acp_address_for_standard(recipient).map_err(|_| XudtError::AcpReceiverMismatch)?;
    if request.receiver != expected {
        return Err(XudtError::AcpReceiverMismatch);
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let json_type: ckb_jsonrpc_types::Script = type_script.clone().into();
    if source
        .address_inventory(&expected, request.max_cells)?
        .cells
        .iter()
        .any(|cell| cell.type_script.as_ref() == Some(&json_type))
    {
        return Err(XudtError::AcpCellExists);
    }
    prepare_token_transfer(request, type_script, verify, true)
}

fn prepare_token_transfer(
    request: &XudtTransferRequest<'_>,
    type_script: Script,
    verify: fn(&CkbRpcClient, NetworkType) -> Result<CellDep, XudtError>,
    special_receiver: bool,
) -> Result<PreparedTransfer, XudtError> {
    if request.amount == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(XudtError::InvalidAmount);
    }
    if request.max_cells == 0 {
        return Err(XudtError::InvalidCellLimit);
    }
    let sender = Address::from_str(request.sender).map_err(|_| XudtError::InvalidAddress)?;
    let receiver = Address::from_str(request.receiver).map_err(|_| XudtError::InvalidAddress)?;
    if sender.network() != request.network || receiver.network() != request.network {
        return Err(XudtError::InvalidAddress);
    }
    let sender_lock = Script::from(&sender);
    let receiver_lock = Script::from(&receiver);
    if !is_standard(&sender_lock) || (!special_receiver && !is_standard(&receiver_lock)) {
        return Err(XudtError::InvalidAddress);
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let inventory = source.address_inventory(request.sender, request.max_cells)?;
    let json_type: ckb_jsonrpc_types::Script = type_script.clone().into();
    let mut selected = Vec::new();
    let mut total = 0u128;
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    for summary in inventory.cells {
        if summary.type_script.as_ref() != Some(&json_type) {
            continue;
        }
        if summary.data_bytes != 16 {
            return Err(XudtError::UnexpectedTransaction);
        }
        let out_point = OutPoint::from(summary.out_point);
        let cell = tx_deps
            .get_cell(&out_point)
            .map_err(|error| XudtError::InputLookup(error.to_string()))?;
        let data = tx_deps
            .get_cell_data(&out_point)
            .map_err(|error| XudtError::InputLookup(error.to_string()))?;
        if cell.lock() != sender_lock
            || cell.type_().to_opt().as_ref() != Some(&type_script)
            || data.len() != 16
        {
            return Err(XudtError::UnexpectedTransaction);
        }
        let token_amount = u128::from_le_bytes(data.as_ref().try_into().expect("16 checked bytes"));
        total = total
            .checked_add(token_amount)
            .ok_or(XudtError::CapacityOverflow)?;
        selected.push((out_point, cell, token_amount));
        if total >= request.amount {
            break;
        }
    }
    if selected.is_empty() {
        return Err(XudtError::NoTokenCells);
    }
    if total < request.amount {
        return Err(XudtError::InsufficientToken);
    }
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|_| XudtError::ClientConfiguration)?;
    let xudt_dep = verify(&node, request.network)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(XudtError::MissingGenesis)?;
    let deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|_| XudtError::LockDependency)?;
    let headers = DefaultHeaderDepResolver::new(request.node_url);
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|_| XudtError::ClientConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let (tx, fee) = build_transfer(
        sender_lock,
        receiver_lock,
        type_script,
        selected,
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
    Ok(PreparedTransfer {
        fee_shannons: fee,
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned: tx,
    })
}

type SelectedTokenCell = (OutPoint, CellOutput, u128);

#[allow(clippy::too_many_arguments)]
fn build_transfer(
    sender_lock: Script,
    receiver_lock: Script,
    type_script: Script,
    selected: Vec<SelectedTokenCell>,
    amount: u128,
    fee_rate: u64,
    xudt_dep: CellDep,
    collector: &mut dyn ckb_sdk::traits::CellCollector,
    deps: &dyn CellDepResolver,
    headers: &dyn ckb_sdk::traits::HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<(TransactionView, u64), XudtError> {
    let selected_amount = selected
        .iter()
        .try_fold(0u128, |sum, (_, _, value)| sum.checked_add(*value))
        .ok_or(XudtError::CapacityOverflow)?;
    let remainder = selected_amount
        .checked_sub(amount)
        .ok_or(XudtError::InsufficientToken)?;
    let mut inputs = Vec::new();
    let mut selected_outpoints = Vec::new();
    for (out_point, _, _) in &selected {
        inputs.push(ckb_types::packed::CellInput::new(out_point.clone(), 0));
        selected_outpoints.push(out_point.clone());
    }
    let expected_receiver = receiver_lock.clone();
    let mut outputs = Vec::new();
    let mut outputs_data = Vec::new();
    for (lock, value) in [(receiver_lock, amount), (sender_lock.clone(), remainder)] {
        if value == 0 {
            continue;
        }
        let data = Bytes::copy_from_slice(&value.to_le_bytes());
        let output = CellOutput::new_builder()
            .lock(lock)
            .type_(Some(type_script.clone()).pack())
            .build();
        let occupied = output
            .occupied_capacity(
                Capacity::bytes(data.len()).map_err(|_| XudtError::OccupiedCapacity)?,
            )
            .map_err(|_| XudtError::OccupiedCapacity)?
            .as_u64();
        outputs.push(output.as_builder().capacity(occupied).build());
        outputs_data.push(data.pack());
    }
    let lock_dep = deps
        .resolve(&sender_lock)
        .ok_or(XudtError::LockDependency)?;
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let mut witnesses = vec![Bytes::default().pack(); inputs.len()];
    witnesses[0] = placeholder.as_bytes().pack();
    let base = TransactionBuilder::default()
        .cell_dep(xudt_dep.clone())
        .cell_dep(lock_dep)
        .set_inputs(inputs)
        .set_outputs(outputs)
        .set_outputs_data(outputs_data)
        .set_witnesses(witnesses)
        .build();
    let mut balancer = CapacityBalancer::new_simple(sender_lock.clone(), placeholder, fee_rate);
    let tx = balancer
        .balance_tx_capacity(&base, collector, tx_deps, deps, headers)
        .map_err(|error| XudtError::Balance(error.to_string()))?;
    let fee = validate_transfer(
        &tx,
        &sender_lock,
        &expected_receiver,
        &type_script,
        &selected_outpoints,
        selected_amount,
        amount,
        &xudt_dep,
        tx_deps,
        fee_rate,
    )?;
    Ok((tx, fee))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn validate_transfer(
    tx: &TransactionView,
    sender_lock: &Script,
    receiver_lock: &Script,
    type_script: &Script,
    selected_outpoints: &[OutPoint],
    selected_amount: u128,
    amount: u128,
    xudt_dep: &CellDep,
    tx_deps: &dyn TransactionDependencyProvider,
    fee_rate: u64,
) -> Result<u64, XudtError> {
    let remainder = selected_amount
        .checked_sub(amount)
        .ok_or(XudtError::InsufficientToken)?;
    let token_outputs = if remainder == 0 { 1 } else { 2 };
    if tx.inputs().is_empty()
        || tx.outputs().len() < token_outputs
        || tx.outputs().len() > token_outputs + 1
        || !tx.cell_deps().into_iter().any(|dep| dep == *xudt_dep)
    {
        return Err(XudtError::UnexpectedTransaction);
    }
    if tx.inputs().len() < selected_outpoints.len()
        || !tx
            .inputs()
            .into_iter()
            .zip(selected_outpoints)
            .all(|(input, expected)| input.previous_output() == *expected)
    {
        return Err(XudtError::UnexpectedTransaction);
    }
    let mut input_capacity = 0u64;
    let mut input_tokens = 0u128;
    for (index, input) in tx.inputs().into_iter().enumerate() {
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
        if cell.lock() != *sender_lock {
            return Err(XudtError::UnexpectedTransaction);
        }
        if cell.type_().to_opt().as_ref() == Some(type_script) && data.len() == 16 {
            if index >= selected_outpoints.len() {
                return Err(XudtError::UnexpectedTransaction);
            }
            let value = u128::from_le_bytes(data.as_ref().try_into().expect("16 checked bytes"));
            input_tokens = input_tokens
                .checked_add(value)
                .ok_or(XudtError::CapacityOverflow)?;
        } else if cell.type_().to_opt().is_some() || !data.is_empty() {
            return Err(XudtError::UnexpectedTransaction);
        }
        input_capacity = input_capacity
            .checked_add(cell.capacity().unpack())
            .ok_or(XudtError::CapacityOverflow)?;
    }
    if input_tokens != selected_amount {
        return Err(XudtError::UnexpectedTransaction);
    }
    for (index, output) in tx.outputs().into_iter().enumerate() {
        if index < token_outputs {
            if output.type_().to_opt().as_ref() != Some(type_script) {
                return Err(XudtError::UnexpectedTransaction);
            }
            let expected_lock = if index == 0 {
                receiver_lock
            } else {
                sender_lock
            };
            if &output.lock() != expected_lock {
                return Err(XudtError::UnexpectedTransaction);
            }
            let expected = if index == 0 { amount } else { remainder };
            if tx
                .outputs_data()
                .get(index)
                .is_none_or(|data| data.raw_data().as_ref() != expected.to_le_bytes())
            {
                return Err(XudtError::UnexpectedTransaction);
            }
            if output
                .occupied_capacity(Capacity::bytes(16).map_err(|_| XudtError::OccupiedCapacity)?)
                .map_err(|_| XudtError::OccupiedCapacity)?
                .as_u64()
                > output.capacity().unpack()
            {
                return Err(XudtError::OccupiedCapacity);
            }
        } else if output.lock() != *sender_lock
            || output.type_().to_opt().is_some()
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

pub fn basic_sudt_type(sender_lock: &Script, network: NetworkType) -> Result<Script, XudtError> {
    let code_hash = sudt_code_hash(network)?;
    Ok(Script::new_builder()
        .code_hash(code_hash)
        .hash_type(ScriptHashType::Type)
        .args(sender_lock.calc_script_hash().as_slice().to_vec())
        .build())
}

pub fn basic_sudt_type_from_args(args: &str, network: NetworkType) -> Result<Script, XudtError> {
    let bytes =
        hex::decode(args.trim_start_matches("0x")).map_err(|_| XudtError::InvalidTypeArgs)?;
    if bytes.len() != 32 {
        return Err(XudtError::InvalidTypeArgs);
    }
    Ok(Script::new_builder()
        .code_hash(sudt_code_hash(network)?)
        .hash_type(ScriptHashType::Type)
        .args(Bytes::from(bytes))
        .build())
}

fn sudt_code_hash(network: NetworkType) -> Result<Byte32, XudtError> {
    let value = match network {
        NetworkType::Mainnet => SUDT_MAINNET_CODE_HASH,
        NetworkType::Testnet => SUDT_TESTNET_CODE_HASH,
        _ => return Err(XudtError::Deployment),
    };
    Ok(Byte32::from_slice(&hex::decode(value).expect("fixed hash")).expect("fixed hash length"))
}

pub fn prepare_basic_xudt_issue(
    request: &XudtIssueRequest<'_>,
) -> Result<(PreparedTransfer, Script), XudtError> {
    prepare_token_issue(
        request,
        |lock, _| Ok(basic_xudt_type(lock)),
        verify_deployment,
    )
}

pub fn prepare_basic_sudt_issue(
    request: &XudtIssueRequest<'_>,
) -> Result<(PreparedTransfer, Script), XudtError> {
    prepare_token_issue(request, basic_sudt_type, verify_sudt_deployment)
}

fn prepare_token_issue(
    request: &XudtIssueRequest<'_>,
    type_for_owner: fn(&Script, NetworkType) -> Result<Script, XudtError>,
    verify: fn(&CkbRpcClient, NetworkType) -> Result<CellDep, XudtError>,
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
    let xudt_dep = verify(&node, request.network)?;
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
    let type_script = type_for_owner(&sender_lock, request.network)?;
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

pub(crate) fn is_standard(lock: &Script) -> bool {
    lock.code_hash() == SIGHASH_TYPE_HASH.pack()
        && lock.hash_type() == ScriptHashType::Type.into()
        && lock.args().raw_data().len() == 20
}

/// Basic xUDT deployment dependency pinned by network. This is public data,
/// so offline verification can pin it without node access.
pub(crate) fn pinned_xudt_dep(network: NetworkType) -> Result<CellDep, XudtError> {
    let tx_hash = match network {
        NetworkType::Mainnet => MAINNET_DEP,
        NetworkType::Testnet => TESTNET_DEP,
        _ => return Err(XudtError::Deployment),
    };
    Ok(CellDep::new_builder()
        .out_point(
            OutPoint::new_builder()
                .tx_hash(
                    Byte32::from_slice(&hex::decode(tx_hash).expect("fixed hash"))
                        .expect("fixed hash length"),
                )
                .index(0u32)
                .build(),
        )
        .dep_type(DepType::Code)
        .build())
}

/// Basic sUDT deployment dependency pinned by network.
pub(crate) fn pinned_sudt_dep(network: NetworkType) -> Result<CellDep, XudtError> {
    let tx_hash = match network {
        NetworkType::Mainnet => SUDT_MAINNET_DEP,
        NetworkType::Testnet => SUDT_TESTNET_DEP,
        _ => return Err(XudtError::Deployment),
    };
    Ok(CellDep::new_builder()
        .out_point(
            OutPoint::new_builder()
                .tx_hash(
                    Byte32::from_slice(&hex::decode(tx_hash).expect("fixed hash"))
                        .expect("fixed hash length"),
                )
                .index(0u32)
                .build(),
        )
        .dep_type(DepType::Code)
        .build())
}

pub(crate) fn verify_deployment(
    node: &CkbRpcClient,
    network: NetworkType,
) -> Result<CellDep, XudtError> {
    let dep = pinned_xudt_dep(network)?;
    let out_point = dep.out_point();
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
    Ok(dep)
}

pub(crate) fn verify_sudt_deployment(
    node: &CkbRpcClient,
    network: NetworkType,
) -> Result<CellDep, XudtError> {
    let dep = pinned_sudt_dep(network)?;
    let out_point = dep.out_point();
    let result = node.get_live_cell(out_point.clone().into(), true)?;
    let expected = sudt_code_hash(network)?;
    if result.status != "live"
        || result
            .cell
            .and_then(|cell| CellOutput::from(cell.output).type_().to_opt())
            .is_none_or(|script| script.calc_script_hash() != expected)
    {
        return Err(XudtError::Deployment);
    }
    Ok(dep)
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
    fn acp_creation_requires_the_exact_owner_lock_before_network_access() {
        let sender = "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqguq99mtzgjgklp53mq9alxrf0wcx6202ggvt55c";
        let recipient = "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqdm58z2npe0zwumtm94k3kphvmkklf942sgvf6ry";
        let request = XudtTransferRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Testnet,
            sender,
            receiver: recipient,
            type_args: "ac50c334ff2ee57f236deb094699f0df81a27718993f31def1e90ff8413f0c1e00000000",
            amount: 1,
            fee_rate: 1_000,
            max_fee_shannons: 100_000_000,
            max_cells: 100,
        };
        assert!(matches!(
            prepare_basic_xudt_acp_create(&request, recipient),
            Err(XudtError::AcpReceiverMismatch)
        ));
        let sudt_request = XudtTransferRequest {
            type_args: "0000000000000000000000000000000000000000000000000000000000000000",
            ..request
        };
        assert!(matches!(
            prepare_basic_sudt_acp_create(&sudt_request, recipient),
            Err(XudtError::AcpReceiverMismatch)
        ));
    }

    #[test]
    fn cheque_issuance_requires_the_exact_ordered_participants() {
        let sender = "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqguq99mtzgjgklp53mq9alxrf0wcx6202ggvt55c";
        let recipient = "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqdm58z2npe0zwumtm94k3kphvmkklf942sgvf6ry";
        let request = XudtTransferRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Testnet,
            sender,
            receiver: recipient,
            type_args: "0000000000000000000000000000000000000000000000000000000000000000",
            amount: 1,
            fee_rate: 1_000,
            max_fee_shannons: 100_000_000,
            max_cells: 100,
        };
        assert!(matches!(
            prepare_basic_sudt_cheque_issue(&request, recipient),
            Err(XudtError::ChequeReceiverMismatch)
        ));
    }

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

    #[test]
    fn basic_transfer_sums_multiple_cells_and_preserves_remainder() {
        let sender = Script::new_builder()
            .code_hash(SIGHASH_TYPE_HASH.pack())
            .hash_type(ScriptHashType::Type)
            .args(Bytes::from(vec![1; 20]))
            .build();
        let receiver = sender
            .clone()
            .as_builder()
            .args(Bytes::from(vec![2; 20]))
            .build();
        let type_script = basic_xudt_type(&sender);
        let mut context = Context::default();
        let mut selected = Vec::new();
        for value in [6u128, 7] {
            let out_point = random_out_point();
            let cell = CellOutput::new_builder()
                .capacity(146 * 100_000_000u64)
                .lock(sender.clone())
                .type_(Some(type_script.clone()).pack())
                .build();
            context.add_live_cell(
                ckb_types::packed::CellInput::new(out_point.clone(), 0),
                cell.clone(),
                Bytes::copy_from_slice(&value.to_le_bytes()),
                None,
            );
            selected.push((out_point, cell, value));
        }
        context.add_simple_live_cell(random_out_point(), sender.clone(), Some(500 * 100_000_000));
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
        context.add_cell_dep_map(ScriptId::from(&sender), lock_dep);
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
        let (tx, fee) = build_transfer(
            sender.clone(),
            receiver.clone(),
            type_script.clone(),
            selected,
            10,
            1_000,
            xudt_dep,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        assert_eq!(tx.outputs().len(), 3);
        assert_eq!(tx.output(0).unwrap().lock(), receiver);
        assert_eq!(tx.output(1).unwrap().lock(), sender);
        assert_eq!(
            tx.outputs_data().get(0).unwrap().raw_data().as_ref(),
            10u128.to_le_bytes()
        );
        assert_eq!(
            tx.outputs_data().get(1).unwrap().raw_data().as_ref(),
            3u128.to_le_bytes()
        );
        assert!(fee > 0);
        let mut invalid = type_script.args().raw_data().to_vec();
        invalid[32] = 1;
        assert!(basic_xudt_type_from_args(&hex::encode(invalid)).is_err());
    }

    #[test]
    fn sudt_type_is_network_pinned_and_uses_the_owner_lock_hash() {
        let owner = Script::new_builder()
            .code_hash(SIGHASH_TYPE_HASH.pack())
            .hash_type(ScriptHashType::Type)
            .args(Bytes::from(vec![3; 20]))
            .build();
        let mainnet = basic_sudt_type(&owner, NetworkType::Mainnet).unwrap();
        let testnet = basic_sudt_type(&owner, NetworkType::Testnet).unwrap();
        assert_ne!(mainnet.code_hash(), testnet.code_hash());
        assert_eq!(
            testnet.args().raw_data().as_ref(),
            owner.calc_script_hash().as_slice()
        );
        assert_eq!(testnet.hash_type(), ScriptHashType::Type.into());
        let parsed = basic_sudt_type_from_args(
            &format!("0x{}", hex::encode(testnet.args().raw_data())),
            NetworkType::Testnet,
        )
        .unwrap();
        assert_eq!(parsed, testnet);
        assert!(basic_sudt_type_from_args("0x1234", NetworkType::Testnet).is_err());
    }
}
