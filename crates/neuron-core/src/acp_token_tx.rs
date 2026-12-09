//! Deposit basic sUDT units into one existing ACP cell.

use crate::{IndexerAddressSource, IndexerError, PreparedTransfer, XudtError};
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellDepResolver, DefaultCellCollector, DefaultCellDepResolver, DefaultHeaderDepResolver,
    DefaultTransactionDependencyProvider, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::CapacityBalancer;
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, Capacity, FeeRate, TransactionBuilder};
use ckb_types::packed::{CellInput, CellOutput, OutPoint, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::str::FromStr;
use thiserror::Error;

pub struct AcpSudtDepositRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub recipient: &'a str,
    pub type_args: &'a str,
    pub amount: u128,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
    pub max_cells: u32,
}

#[derive(Clone, Copy)]
enum TokenFlavor {
    Sudt,
    Xudt,
}

pub struct AcpSudtWithdrawRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub owner: &'a str,
    pub type_args: &'a str,
    /// None withdraws the entire typed cell; Some leaves the remaining units at ACP.
    pub amount: Option<u128>,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
    pub max_cells: u32,
}

#[derive(Debug, Error)]
pub enum AcpSudtDepositError {
    #[error("Sender and ACP recipient must be standard addresses on the selected network")]
    InvalidParticipants,
    #[error("Token amount, fee settings, and cell limit must be greater than zero")]
    InvalidSettings,
    #[error("Exactly one existing ACP cell of this token type is required")]
    AcpCellCount,
    #[error("No matching standard sender token cells are available")]
    NoSenderTokenCells,
    #[error("Sender token cells cannot cover the requested amount")]
    InsufficientToken,
    #[error("An input changed during planning")]
    StaleCell,
    #[error("ACP deployment is unavailable")]
    AcpDeployment,
    #[error("Token amount or capacity overflowed")]
    Overflow,
    #[error("The balanced ACP token deposit changed an expected input or output")]
    UnexpectedTransaction,
    #[error("Prepared fee {actual} exceeds configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not build ACP token deposit: {0}")]
    Build(String),
    #[error(transparent)]
    Token(#[from] XudtError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

#[derive(Debug, Error)]
pub enum AcpSudtWithdrawError {
    #[error("Owner must be a standard address on the selected network")]
    InvalidOwner,
    #[error("Fee settings and cell limit must be greater than zero")]
    InvalidSettings,
    #[error("Withdrawal amount must be positive and no greater than the ACP token balance")]
    InvalidAmount,
    #[error("Exactly one existing ACP cell of this token type is required")]
    AcpCellCount,
    #[error("The ACP cell changed during planning")]
    StaleCell,
    #[error("ACP deployment is unavailable")]
    AcpDeployment,
    #[error("Capacity overflowed")]
    Overflow,
    #[error("The balanced ACP token withdrawal changed an expected input or output")]
    UnexpectedTransaction,
    #[error("Prepared fee {actual} exceeds configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not build ACP token withdrawal: {0}")]
    Build(String),
    #[error(transparent)]
    Token(#[from] XudtError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

pub fn prepare_acp_sudt_withdrawal(
    request: &AcpSudtWithdrawRequest<'_>,
) -> Result<PreparedTransfer, AcpSudtWithdrawError> {
    prepare_acp_token_withdrawal(request, TokenFlavor::Sudt)
}

pub fn prepare_acp_xudt_withdrawal(
    request: &AcpSudtWithdrawRequest<'_>,
) -> Result<PreparedTransfer, AcpSudtWithdrawError> {
    prepare_acp_token_withdrawal(request, TokenFlavor::Xudt)
}

fn prepare_acp_token_withdrawal(
    request: &AcpSudtWithdrawRequest<'_>,
    flavor: TokenFlavor,
) -> Result<PreparedTransfer, AcpSudtWithdrawError> {
    if request.fee_rate == 0 || request.max_fee_shannons == 0 || request.max_cells == 0 {
        return Err(AcpSudtWithdrawError::InvalidSettings);
    }
    let owner = Address::from_str(request.owner).map_err(|_| AcpSudtWithdrawError::InvalidOwner)?;
    if owner.network() != request.network {
        return Err(AcpSudtWithdrawError::InvalidOwner);
    }
    let owner_lock = Script::from(&owner);
    let acp_address = crate::acp_address_for_standard(request.owner)
        .map_err(|_| AcpSudtWithdrawError::InvalidOwner)?;
    let acp_lock = Script::from(&Address::from_str(&acp_address).expect("derived ACP address"));
    let type_script = match flavor {
        TokenFlavor::Sudt => {
            crate::xudt::basic_sudt_type_from_args(request.type_args, request.network)?
        }
        TokenFlavor::Xudt => crate::xudt::basic_xudt_type_from_args(request.type_args)?,
    };
    let json_type: ckb_jsonrpc_types::Script = type_script.clone().into();
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let cells = source
        .address_inventory(&acp_address, request.max_cells)?
        .cells;
    let matches = cells
        .into_iter()
        .filter(|cell| cell.type_script.as_ref() == Some(&json_type))
        .map(|cell| (OutPoint::from(cell.out_point), cell.data_bytes))
        .collect::<Vec<_>>();
    if matches.len() != 1 || matches[0].1 != 16 {
        return Err(AcpSudtWithdrawError::AcpCellCount);
    }
    let acp_point = matches[0].0.clone();
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let acp_cell = tx_deps
        .get_cell(&acp_point)
        .map_err(|_| AcpSudtWithdrawError::StaleCell)?;
    let acp_data = tx_deps
        .get_cell_data(&acp_point)
        .map_err(|_| AcpSudtWithdrawError::StaleCell)?;
    if acp_cell.lock() != acp_lock
        || acp_cell.type_().to_opt() != Some(type_script)
        || acp_data.len() != 16
    {
        return Err(AcpSudtWithdrawError::StaleCell);
    }
    let balance = u128::from_le_bytes(acp_data.as_ref().try_into().expect("16 checked bytes"));
    let amount = request.amount.unwrap_or(balance);
    if amount == 0 || amount > balance {
        return Err(AcpSudtWithdrawError::InvalidAmount);
    }
    let remainder = balance - amount;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|error| AcpSudtWithdrawError::Build(error.to_string()))?;
    let acp_dep =
        crate::acp_tx::acp_dep(request.network).map_err(|_| AcpSudtWithdrawError::AcpDeployment)?;
    if node
        .get_live_cell(acp_dep.out_point().into(), false)?
        .status
        != "live"
    {
        return Err(AcpSudtWithdrawError::AcpDeployment);
    }
    let token_dep = match flavor {
        TokenFlavor::Sudt => crate::xudt::verify_sudt_deployment(&node, request.network)?,
        TokenFlavor::Xudt => crate::xudt::verify_deployment(&node, request.network)?,
    };
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(AcpSudtWithdrawError::AcpDeployment)?;
    let deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| AcpSudtWithdrawError::Build(error.to_string()))?;
    let owner_dep = deps
        .resolve(&owner_lock)
        .ok_or(AcpSudtWithdrawError::AcpDeployment)?;
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let owner_output = acp_cell
        .clone()
        .as_builder()
        .lock(owner_lock.clone())
        .build();
    let mut base = TransactionBuilder::default()
        .cell_dep(acp_dep.clone())
        .cell_dep(token_dep.clone())
        .cell_dep(owner_dep.clone())
        .input(CellInput::new(acp_point.clone(), 0))
        .output(owner_output.clone())
        .output_data(Bytes::copy_from_slice(&amount.to_le_bytes()).pack())
        .witness(placeholder.as_bytes().pack());
    if remainder > 0 {
        base = base
            .output(acp_cell.clone())
            .output_data(Bytes::copy_from_slice(&remainder.to_le_bytes()).pack());
    }
    let base = base.build();
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|error| AcpSudtWithdrawError::Build(error.to_string()))?;
    collector.set_acceptable_indexer_leftbehind(10);
    let headers = DefaultHeaderDepResolver::new(request.node_url);
    let mut balancer =
        CapacityBalancer::new_simple(owner_lock.clone(), placeholder, request.fee_rate);
    let tx = balancer
        .balance_tx_capacity(&base, &mut collector, &tx_deps, &deps, &headers)
        .map_err(|error| AcpSudtWithdrawError::Build(error.to_string()))?;
    let inputs = tx.inputs().into_iter().collect::<Vec<_>>();
    let outputs = tx.outputs().into_iter().collect::<Vec<_>>();
    let output_data = tx.outputs_data().into_iter().collect::<Vec<_>>();
    if inputs.len() < 2
        || outputs.is_empty()
        || outputs.len() > if remainder > 0 { 3 } else { 2 }
        || inputs[0].previous_output() != acp_point
        || outputs[0] != owner_output
        || output_data[0].raw_data().as_ref() != amount.to_le_bytes()
        || !tx.cell_deps().into_iter().any(|dep| dep == acp_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == token_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == owner_dep)
    {
        return Err(AcpSudtWithdrawError::UnexpectedTransaction);
    }
    let mut input_capacity = 0u64;
    for (index, input) in inputs.iter().enumerate() {
        let since: u64 = input.since().unpack();
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|_| AcpSudtWithdrawError::StaleCell)?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|_| AcpSudtWithdrawError::StaleCell)?;
        if since != 0
            || index > 0
                && (cell.lock() != owner_lock
                    || cell.type_().to_opt().is_some()
                    || !data.is_empty())
        {
            return Err(AcpSudtWithdrawError::UnexpectedTransaction);
        }
        input_capacity = input_capacity
            .checked_add(cell.capacity().unpack())
            .ok_or(AcpSudtWithdrawError::Overflow)?;
    }
    let change_index = if remainder > 0 {
        if outputs.len() < 2
            || outputs[1] != acp_cell
            || output_data[1].raw_data().as_ref() != remainder.to_le_bytes()
        {
            return Err(AcpSudtWithdrawError::UnexpectedTransaction);
        }
        2
    } else {
        1
    };
    if outputs.len() > change_index
        && (outputs[change_index].lock() != owner_lock
            || outputs[change_index].type_().to_opt().is_some()
            || !output_data[change_index].raw_data().is_empty())
    {
        return Err(AcpSudtWithdrawError::UnexpectedTransaction);
    }
    let output_capacity = outputs
        .iter()
        .try_fold(0u64, |sum, cell| sum.checked_add(cell.capacity().unpack()))
        .ok_or(AcpSudtWithdrawError::Overflow)?;
    let fee = input_capacity
        .checked_sub(output_capacity)
        .ok_or(AcpSudtWithdrawError::Overflow)?;
    let required = FeeRate::from_u64(request.fee_rate)
        .fee(tx.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee < required {
        return Err(AcpSudtWithdrawError::UnexpectedTransaction);
    }
    if fee > request.max_fee_shannons {
        return Err(AcpSudtWithdrawError::FeeTooHigh {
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

pub fn prepare_acp_sudt_deposit(
    request: &AcpSudtDepositRequest<'_>,
) -> Result<PreparedTransfer, AcpSudtDepositError> {
    prepare_acp_token_deposit(request, TokenFlavor::Sudt)
}

pub fn prepare_acp_xudt_deposit(
    request: &AcpSudtDepositRequest<'_>,
) -> Result<PreparedTransfer, AcpSudtDepositError> {
    prepare_acp_token_deposit(request, TokenFlavor::Xudt)
}

fn prepare_acp_token_deposit(
    request: &AcpSudtDepositRequest<'_>,
    flavor: TokenFlavor,
) -> Result<PreparedTransfer, AcpSudtDepositError> {
    if request.amount == 0
        || request.fee_rate == 0
        || request.max_fee_shannons == 0
        || request.max_cells == 0
    {
        return Err(AcpSudtDepositError::InvalidSettings);
    }
    let sender =
        Address::from_str(request.sender).map_err(|_| AcpSudtDepositError::InvalidParticipants)?;
    let recipient = Address::from_str(request.recipient)
        .map_err(|_| AcpSudtDepositError::InvalidParticipants)?;
    if sender.network() != request.network || recipient.network() != request.network {
        return Err(AcpSudtDepositError::InvalidParticipants);
    }
    let sender_lock = Script::from(&sender);
    let acp_address = crate::acp_address_for_standard(request.recipient)
        .map_err(|_| AcpSudtDepositError::InvalidParticipants)?;
    let acp_lock = Script::from(&Address::from_str(&acp_address).expect("derived ACP address"));
    let type_script = match flavor {
        TokenFlavor::Sudt => {
            crate::xudt::basic_sudt_type_from_args(request.type_args, request.network)?
        }
        TokenFlavor::Xudt => crate::xudt::basic_xudt_type_from_args(request.type_args)?,
    };
    let json_type: ckb_jsonrpc_types::Script = type_script.clone().into();
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let acp_points = source
        .address_inventory(&acp_address, request.max_cells)?
        .cells
        .into_iter()
        .filter(|cell| cell.type_script.as_ref() == Some(&json_type))
        .map(|cell| (OutPoint::from(cell.out_point), cell.data_bytes))
        .collect::<Vec<_>>();
    if acp_points.len() != 1 || acp_points[0].1 != 16 {
        return Err(AcpSudtDepositError::AcpCellCount);
    }
    let acp_point = acp_points[0].0.clone();
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let acp_cell = tx_deps
        .get_cell(&acp_point)
        .map_err(|_| AcpSudtDepositError::StaleCell)?;
    let acp_data = tx_deps
        .get_cell_data(&acp_point)
        .map_err(|_| AcpSudtDepositError::StaleCell)?;
    if acp_cell.lock() != acp_lock
        || acp_cell.type_().to_opt() != Some(type_script.clone())
        || acp_data.len() != 16
    {
        return Err(AcpSudtDepositError::StaleCell);
    }
    let old_acp_amount = u128::from_le_bytes(acp_data.as_ref().try_into().expect("16 bytes"));
    let new_acp_amount = old_acp_amount
        .checked_add(request.amount)
        .ok_or(AcpSudtDepositError::Overflow)?;
    let mut selected = Vec::new();
    let mut selected_amount = 0u128;
    for summary in source
        .address_inventory(request.sender, request.max_cells)?
        .cells
    {
        if summary.type_script.as_ref() != Some(&json_type) {
            continue;
        }
        if summary.data_bytes != 16 {
            return Err(AcpSudtDepositError::StaleCell);
        }
        let point = OutPoint::from(summary.out_point);
        let cell = tx_deps
            .get_cell(&point)
            .map_err(|_| AcpSudtDepositError::StaleCell)?;
        let data = tx_deps
            .get_cell_data(&point)
            .map_err(|_| AcpSudtDepositError::StaleCell)?;
        if cell.lock() != sender_lock
            || cell.type_().to_opt() != Some(type_script.clone())
            || data.len() != 16
        {
            return Err(AcpSudtDepositError::StaleCell);
        }
        let amount = u128::from_le_bytes(data.as_ref().try_into().expect("16 bytes"));
        selected_amount = selected_amount
            .checked_add(amount)
            .ok_or(AcpSudtDepositError::Overflow)?;
        selected.push(point);
        if selected_amount >= request.amount {
            break;
        }
    }
    if selected.is_empty() {
        return Err(AcpSudtDepositError::NoSenderTokenCells);
    }
    if selected_amount < request.amount {
        return Err(AcpSudtDepositError::InsufficientToken);
    }
    let remainder = selected_amount - request.amount;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|error| AcpSudtDepositError::Build(error.to_string()))?;
    let acp_dep =
        crate::acp_tx::acp_dep(request.network).map_err(|_| AcpSudtDepositError::AcpDeployment)?;
    if node
        .get_live_cell(acp_dep.out_point().into(), false)?
        .status
        != "live"
    {
        return Err(AcpSudtDepositError::AcpDeployment);
    }
    let token_dep = match flavor {
        TokenFlavor::Sudt => crate::xudt::verify_sudt_deployment(&node, request.network)?,
        TokenFlavor::Xudt => crate::xudt::verify_deployment(&node, request.network)?,
    };
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(AcpSudtDepositError::AcpDeployment)?;
    let deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| AcpSudtDepositError::Build(error.to_string()))?;
    let sender_dep = deps
        .resolve(&sender_lock)
        .ok_or(AcpSudtDepositError::AcpDeployment)?;
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let mut base = TransactionBuilder::default()
        .cell_dep(acp_dep.clone())
        .cell_dep(token_dep.clone())
        .cell_dep(sender_dep.clone())
        .input(CellInput::new(acp_point.clone(), 0))
        .witness(Bytes::new().pack())
        .output(acp_cell.clone())
        .output_data(Bytes::from(new_acp_amount.to_le_bytes().to_vec()).pack());
    for (index, point) in selected.iter().enumerate() {
        base = base
            .input(CellInput::new(point.clone(), 0))
            .witness(if index == 0 {
                placeholder.as_bytes().pack()
            } else {
                Bytes::new().pack()
            });
    }
    if remainder != 0 {
        let change_data = Bytes::from(remainder.to_le_bytes().to_vec());
        let change = CellOutput::new_builder()
            .lock(sender_lock.clone())
            .type_(Some(type_script.clone()).pack())
            .build();
        let occupied = change
            .occupied_capacity(Capacity::bytes(16).expect("fixed data length"))
            .map_err(|_| AcpSudtDepositError::Overflow)?;
        base = base
            .output(change.as_builder().capacity(occupied).build())
            .output_data(change_data.pack());
    }
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|error| AcpSudtDepositError::Build(error.to_string()))?;
    collector.set_acceptable_indexer_leftbehind(10);
    let headers = DefaultHeaderDepResolver::new(request.node_url);
    let mut balancer =
        CapacityBalancer::new_simple(sender_lock.clone(), placeholder, request.fee_rate);
    let tx = balancer
        .balance_tx_capacity(&base.build(), &mut collector, &tx_deps, &deps, &headers)
        .map_err(|error| AcpSudtDepositError::Build(error.to_string()))?;
    let inputs = tx.inputs().into_iter().collect::<Vec<_>>();
    let outputs = tx.outputs().into_iter().collect::<Vec<_>>();
    let output_data = tx.outputs_data().into_iter().collect::<Vec<_>>();
    let typed_outputs = if remainder == 0 { 1 } else { 2 };
    if inputs.len() < selected.len() + 1
        || outputs.len() < typed_outputs
        || outputs.len() > typed_outputs + 1
        || inputs[0].previous_output() != acp_point
        || outputs[0] != acp_cell
        || output_data[0].raw_data().as_ref() != new_acp_amount.to_le_bytes()
        || !tx.cell_deps().into_iter().any(|dep| dep == acp_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == token_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == sender_dep)
    {
        return Err(AcpSudtDepositError::UnexpectedTransaction);
    }
    let mut input_capacity = 0u64;
    for (index, input) in inputs.iter().enumerate() {
        let since: u64 = input.since().unpack();
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|_| AcpSudtDepositError::StaleCell)?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|_| AcpSudtDepositError::StaleCell)?;
        if since != 0
            || index > 0 && cell.lock() != sender_lock
            || index > selected.len() && (!data.is_empty() || cell.type_().to_opt().is_some())
            || index > 0
                && index <= selected.len()
                && input.previous_output() != selected[index - 1]
        {
            return Err(AcpSudtDepositError::UnexpectedTransaction);
        }
        input_capacity = input_capacity
            .checked_add(cell.capacity().unpack())
            .ok_or(AcpSudtDepositError::Overflow)?;
    }
    if remainder != 0 {
        let change = &outputs[1];
        if change.lock() != sender_lock
            || change.type_().to_opt() != Some(type_script)
            || output_data[1].raw_data().as_ref() != remainder.to_le_bytes()
        {
            return Err(AcpSudtDepositError::UnexpectedTransaction);
        }
    }
    if outputs.len() > typed_outputs {
        let change = &outputs[typed_outputs];
        if change.lock() != sender_lock
            || change.type_().to_opt().is_some()
            || !output_data[typed_outputs].raw_data().is_empty()
        {
            return Err(AcpSudtDepositError::UnexpectedTransaction);
        }
    }
    let output_capacity = outputs
        .iter()
        .try_fold(0u64, |sum, cell| sum.checked_add(cell.capacity().unpack()))
        .ok_or(AcpSudtDepositError::Overflow)?;
    let fee = input_capacity
        .checked_sub(output_capacity)
        .ok_or(AcpSudtDepositError::Overflow)?;
    let required = FeeRate::from_u64(request.fee_rate)
        .fee(tx.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee < required {
        return Err(AcpSudtDepositError::UnexpectedTransaction);
    }
    if fee > request.max_fee_shannons {
        return Err(AcpSudtDepositError::FeeTooHigh {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zero_amount_before_network_access() {
        let request = AcpSudtDepositRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Testnet,
            sender: "invalid",
            recipient: "invalid",
            type_args: "invalid",
            amount: 0,
            fee_rate: 1000,
            max_fee_shannons: 1000,
            max_cells: 100,
        };
        assert!(matches!(
            prepare_acp_sudt_deposit(&request),
            Err(AcpSudtDepositError::InvalidSettings)
        ));
    }

    #[test]
    fn withdrawal_rejects_invalid_settings_before_network_access() {
        let request = AcpSudtWithdrawRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Testnet,
            owner: "invalid",
            type_args: "invalid",
            amount: None,
            fee_rate: 0,
            max_fee_shannons: 1000,
            max_cells: 100,
        };
        assert!(matches!(
            prepare_acp_sudt_withdrawal(&request),
            Err(AcpSudtWithdrawError::InvalidSettings)
        ));
    }
}
