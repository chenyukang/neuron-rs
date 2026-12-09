//! Claim a typed Cheque into an existing standard sUDT cell.

use crate::{IndexerAddressSource, IndexerError, PreparedTransfer, XudtError, cheque_address};
use ckb_sdk::constants::CHEQUE_CELL_SINCE;
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellDepResolver, DefaultCellCollector, DefaultCellDepResolver, DefaultHeaderDepResolver,
    DefaultTransactionDependencyProvider, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::CapacityBalancer;
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, DepType, EpochNumberWithFraction, FeeRate, TransactionBuilder};
use ckb_types::packed::{Byte32, CellDep, CellInput, CellOutput, OutPoint, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::str::FromStr;
use thiserror::Error;

const MAINNET_CHEQUE_DEP: &str = "04632cc459459cf5c9d384b43dee3e36f542a464bdd4127be7d6618ac6f8d268";
const TESTNET_CHEQUE_DEP: &str = "7f96858be0a9d584b4a9ea190e0420835156a6010a5fde15ffcdc9d9c721ccab";

pub struct ChequeClaimRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub receiver: &'a str,
    pub type_args: &'a str,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
    pub max_cells: u32,
}

pub struct ChequeWithdrawRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub receiver: &'a str,
    pub type_args: &'a str,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
    pub max_cells: u32,
}

#[derive(Debug, Error)]
pub enum ChequeClaimError {
    #[error("Cheque sender and recipient must be standard addresses on the selected network")]
    InvalidParticipants,
    #[error("Fee settings and cell limit must be greater than zero")]
    InvalidSettings,
    #[error("No matching live Cheque cell exists for this sender and recipient")]
    NoCheque,
    #[error("The matching ACP token cell is malformed")]
    MalformedAcpTokenCell,
    #[error("The pinned Cheque dep group is unavailable")]
    ChequeDeployment,
    #[error("The selected Cheque or recipient token cell changed during planning")]
    StaleCell,
    #[error("Cheque token amount or capacity overflowed")]
    Overflow,
    #[error("The balanced Cheque claim changed an expected input or output")]
    UnexpectedTransaction,
    #[error("Prepared fee {actual} exceeds configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not build Cheque claim: {0}")]
    Build(String),
    #[error(transparent)]
    Token(#[from] XudtError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

#[derive(Debug, Error)]
pub enum ChequeWithdrawError {
    #[error("Cheque sender and recipient must be standard addresses on the selected network")]
    InvalidParticipants,
    #[error("Fee settings and cell limit must be greater than zero")]
    InvalidSettings,
    #[error("No matching live Cheque cell exists for this sender and recipient")]
    NoCheque,
    #[error("The Cheque has not reached its six-epoch sender withdrawal delay")]
    Immature,
    #[error("The selected Cheque changed during planning")]
    StaleCell,
    #[error("The pinned Cheque dep group is unavailable")]
    ChequeDeployment,
    #[error("The balanced Cheque withdrawal changed an expected input or output")]
    UnexpectedTransaction,
    #[error("Cheque capacity overflowed")]
    Overflow,
    #[error("Prepared fee {actual} exceeds configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not build Cheque withdrawal: {0}")]
    Build(String),
    #[error(transparent)]
    Token(#[from] XudtError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

pub fn prepare_basic_sudt_cheque_withdrawal(
    request: &ChequeWithdrawRequest<'_>,
) -> Result<PreparedTransfer, ChequeWithdrawError> {
    if request.fee_rate == 0 || request.max_fee_shannons == 0 || request.max_cells == 0 {
        return Err(ChequeWithdrawError::InvalidSettings);
    }
    let cheque_address = cheque_address(request.sender, request.receiver)
        .map_err(|_| ChequeWithdrawError::InvalidParticipants)?;
    let sender_address =
        Address::from_str(request.sender).map_err(|_| ChequeWithdrawError::InvalidParticipants)?;
    if sender_address.network() != request.network {
        return Err(ChequeWithdrawError::InvalidParticipants);
    }
    let sender_lock = Script::from(&sender_address);
    let cheque_lock =
        Script::from(&Address::from_str(&cheque_address).expect("derived Cheque address is valid"));
    let type_script = crate::xudt::basic_sudt_type_from_args(request.type_args, request.network)?;
    let json_type: ckb_jsonrpc_types::Script = type_script.clone().into();
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let summary = source
        .address_inventory(&cheque_address, request.max_cells)?
        .cells
        .into_iter()
        .find(|cell| cell.type_script.as_ref() == Some(&json_type) && cell.data_bytes == 16)
        .ok_or(ChequeWithdrawError::NoCheque)?;
    let cheque_point = OutPoint::from(summary.out_point);
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|error| ChequeWithdrawError::Build(error.to_string()))?;
    let created = node
        .get_header_by_number(summary.block_number.into())?
        .ok_or(ChequeWithdrawError::StaleCell)?;
    let tip = node.get_tip_header()?;
    if !withdrawal_mature(
        EpochNumberWithFraction::from_full_value(created.inner.epoch.value()),
        EpochNumberWithFraction::from_full_value(tip.inner.epoch.value()),
    ) {
        return Err(ChequeWithdrawError::Immature);
    }
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let cheque_cell = tx_deps
        .get_cell(&cheque_point)
        .map_err(|_| ChequeWithdrawError::StaleCell)?;
    let cheque_data = tx_deps
        .get_cell_data(&cheque_point)
        .map_err(|_| ChequeWithdrawError::StaleCell)?;
    if cheque_cell.lock() != cheque_lock
        || cheque_cell.type_().to_opt() != Some(type_script)
        || cheque_data.len() != 16
    {
        return Err(ChequeWithdrawError::StaleCell);
    }
    let cheque_dep =
        cheque_dep(&node, request.network).map_err(|_| ChequeWithdrawError::ChequeDeployment)?;
    let sudt_dep = crate::xudt::verify_sudt_deployment(&node, request.network)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(ChequeWithdrawError::ChequeDeployment)?;
    let deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| ChequeWithdrawError::Build(error.to_string()))?;
    let sender_dep = deps
        .resolve(&sender_lock)
        .ok_or(ChequeWithdrawError::ChequeDeployment)?;
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let sender_output = cheque_cell
        .clone()
        .as_builder()
        .lock(sender_lock.clone())
        .build();
    let base = TransactionBuilder::default()
        .cell_dep(cheque_dep.clone())
        .cell_dep(sudt_dep.clone())
        .cell_dep(sender_dep.clone())
        .input(CellInput::new(cheque_point.clone(), CHEQUE_CELL_SINCE))
        .output(sender_output.clone())
        .output_data(cheque_data.clone().pack())
        .witness(placeholder.as_bytes().pack())
        .build();
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|error| ChequeWithdrawError::Build(error.to_string()))?;
    collector.set_acceptable_indexer_leftbehind(10);
    let headers = DefaultHeaderDepResolver::new(request.node_url);
    let mut balancer =
        CapacityBalancer::new_simple(sender_lock.clone(), placeholder, request.fee_rate);
    let tx = balancer
        .balance_tx_capacity(&base, &mut collector, &tx_deps, &deps, &headers)
        .map_err(|error| ChequeWithdrawError::Build(error.to_string()))?;
    let inputs = tx.inputs().into_iter().collect::<Vec<_>>();
    let outputs = tx.outputs().into_iter().collect::<Vec<_>>();
    let output_data = tx.outputs_data().into_iter().collect::<Vec<_>>();
    let cheque_since: u64 = inputs
        .first()
        .map(|input| input.since().unpack())
        .unwrap_or(0);
    if inputs.len() < 2
        || outputs.is_empty()
        || outputs.len() > 2
        || inputs[0].previous_output() != cheque_point
        || cheque_since != CHEQUE_CELL_SINCE
        || outputs[0] != sender_output
        || output_data[0].raw_data() != cheque_data
        || !tx.cell_deps().into_iter().any(|dep| dep == cheque_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == sudt_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == sender_dep)
    {
        return Err(ChequeWithdrawError::UnexpectedTransaction);
    }
    let mut input_capacity = 0u64;
    for (index, input) in inputs.iter().enumerate() {
        let since: u64 = input.since().unpack();
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|_| ChequeWithdrawError::StaleCell)?;
        if index > 0
            && (since != 0 || cell.lock() != sender_lock || cell.type_().to_opt().is_some())
        {
            return Err(ChequeWithdrawError::UnexpectedTransaction);
        }
        input_capacity = input_capacity
            .checked_add(cell.capacity().unpack())
            .ok_or(ChequeWithdrawError::Overflow)?;
    }
    if outputs.len() == 2
        && (outputs[1].lock() != sender_lock
            || outputs[1].type_().to_opt().is_some()
            || !output_data[1].raw_data().is_empty())
    {
        return Err(ChequeWithdrawError::UnexpectedTransaction);
    }
    let output_capacity = outputs
        .iter()
        .try_fold(0u64, |sum, cell| sum.checked_add(cell.capacity().unpack()))
        .ok_or(ChequeWithdrawError::Overflow)?;
    let fee = input_capacity
        .checked_sub(output_capacity)
        .ok_or(ChequeWithdrawError::Overflow)?;
    let required = FeeRate::from_u64(request.fee_rate)
        .fee(tx.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee < required {
        return Err(ChequeWithdrawError::UnexpectedTransaction);
    }
    if fee > request.max_fee_shannons {
        return Err(ChequeWithdrawError::FeeTooHigh {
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

fn withdrawal_mature(created: EpochNumberWithFraction, tip: EpochNumberWithFraction) -> bool {
    let Some(required_number) = created.number().checked_add(6) else {
        return false;
    };
    if tip.number() != required_number {
        return tip.number() > required_number;
    }
    u128::from(tip.index()) * u128::from(created.length())
        >= u128::from(created.index()) * u128::from(tip.length())
}

pub fn prepare_basic_sudt_cheque_claim(
    request: &ChequeClaimRequest<'_>,
) -> Result<PreparedTransfer, ChequeClaimError> {
    if request.fee_rate == 0 || request.max_fee_shannons == 0 || request.max_cells == 0 {
        return Err(ChequeClaimError::InvalidSettings);
    }
    let cheque_address = cheque_address(request.sender, request.receiver)
        .map_err(|_| ChequeClaimError::InvalidParticipants)?;
    let sender_address =
        Address::from_str(request.sender).map_err(|_| ChequeClaimError::InvalidParticipants)?;
    let receiver_address =
        Address::from_str(request.receiver).map_err(|_| ChequeClaimError::InvalidParticipants)?;
    if sender_address.network() != request.network || receiver_address.network() != request.network
    {
        return Err(ChequeClaimError::InvalidParticipants);
    }
    let sender_lock = Script::from(&sender_address);
    let receiver_lock = Script::from(&receiver_address);
    let cheque_lock =
        Script::from(&Address::from_str(&cheque_address).expect("derived Cheque address is valid"));
    let type_script = crate::xudt::basic_sudt_type_from_args(request.type_args, request.network)?;
    let json_type: ckb_jsonrpc_types::Script = type_script.clone().into();
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let cheque_point = source
        .address_inventory(&cheque_address, request.max_cells)?
        .cells
        .into_iter()
        .find(|cell| cell.type_script.as_ref() == Some(&json_type) && cell.data_bytes == 16)
        .map(|cell| OutPoint::from(cell.out_point))
        .ok_or(ChequeClaimError::NoCheque)?;
    let receiver_point = source
        .address_inventory(request.receiver, request.max_cells)?
        .cells
        .into_iter()
        .find(|cell| cell.type_script.as_ref() == Some(&json_type) && cell.data_bytes == 16)
        .map(|cell| OutPoint::from(cell.out_point));
    let acp_address = if receiver_point.is_none() {
        Some(
            crate::acp_address_for_standard(request.receiver)
                .map_err(|_| ChequeClaimError::InvalidParticipants)?,
        )
    } else {
        None
    };
    let acp_point = if let Some(acp_address) = &acp_address {
        let acp_inventory = source.address_inventory(acp_address, request.max_cells)?;
        let match_cell = acp_inventory
            .cells
            .into_iter()
            .find(|cell| cell.type_script.as_ref() == Some(&json_type));
        match match_cell {
            Some(cell) if cell.data_bytes == 16 => Some(OutPoint::from(cell.out_point)),
            Some(_) => return Err(ChequeClaimError::MalformedAcpTokenCell),
            None => None,
        }
    } else {
        None
    };
    let acp_lock = acp_address.as_ref().map(|acp_address| {
        Script::from(&Address::from_str(acp_address).expect("derived ACP address is valid"))
    });
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let cheque_cell = tx_deps
        .get_cell(&cheque_point)
        .map_err(|_| ChequeClaimError::StaleCell)?;
    let cheque_data = tx_deps
        .get_cell_data(&cheque_point)
        .map_err(|_| ChequeClaimError::StaleCell)?;
    let recipient_point = receiver_point.as_ref().or(acp_point.as_ref());
    let (recipient_output, receiver_amount) = if let Some(point) = recipient_point {
        let cell = tx_deps
            .get_cell(point)
            .map_err(|_| ChequeClaimError::StaleCell)?;
        let data = tx_deps
            .get_cell_data(point)
            .map_err(|_| ChequeClaimError::StaleCell)?;
        let expected_lock = if receiver_point.is_some() {
            &receiver_lock
        } else {
            acp_lock.as_ref().expect("ACP lock exists with ACP input")
        };
        if cell.lock() != *expected_lock
            || cell.type_().to_opt() != Some(type_script.clone())
            || data.len() != 16
        {
            return Err(ChequeClaimError::StaleCell);
        }
        (
            cell,
            u128::from_le_bytes(data.as_ref().try_into().expect("16 bytes")),
        )
    } else {
        let cell = CellOutput::new_builder()
            .lock(acp_lock.expect("ACP lock exists without standard token cell"))
            .type_(Some(type_script.clone()).pack())
            .build();
        let occupied = cell
            .occupied_capacity(ckb_types::core::Capacity::bytes(16).expect("fixed data length"))
            .map_err(|_| ChequeClaimError::Overflow)?;
        (cell.as_builder().capacity(occupied).build(), 0)
    };
    if cheque_cell.lock() != cheque_lock
        || cheque_cell.type_().to_opt() != Some(type_script.clone())
        || cheque_data.len() != 16
    {
        return Err(ChequeClaimError::StaleCell);
    }
    let cheque_amount = u128::from_le_bytes(cheque_data.as_ref().try_into().expect("16 bytes"));
    let new_amount = cheque_amount
        .checked_add(receiver_amount)
        .ok_or(ChequeClaimError::Overflow)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|error| ChequeClaimError::Build(error.to_string()))?;
    let cheque_dep = cheque_dep(&node, request.network)?;
    let sudt_dep = crate::xudt::verify_sudt_deployment(&node, request.network)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(ChequeClaimError::ChequeDeployment)?;
    let deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| ChequeClaimError::Build(error.to_string()))?;
    let receiver_dep = deps
        .resolve(&receiver_lock)
        .ok_or(ChequeClaimError::ChequeDeployment)?;
    let acp_dep = if acp_point.is_some() {
        let dep = crate::acp_tx::acp_dep(request.network)
            .map_err(|_| ChequeClaimError::ChequeDeployment)?;
        if node.get_live_cell(dep.out_point().into(), false)?.status != "live" {
            return Err(ChequeClaimError::ChequeDeployment);
        }
        Some(dep)
    } else {
        None
    };
    let data = Bytes::from(new_amount.to_le_bytes().to_vec());
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let mut base = TransactionBuilder::default()
        .cell_dep(cheque_dep.clone())
        .cell_dep(sudt_dep.clone())
        .cell_dep(receiver_dep.clone())
        .input(CellInput::new(cheque_point.clone(), 0))
        .output(recipient_output.clone())
        .output_data(data.pack())
        .output(
            CellOutput::new_builder()
                .capacity(cheque_cell.capacity())
                .lock(sender_lock.clone())
                .build(),
        )
        .output_data(Bytes::new().pack())
        .witness(Bytes::new().pack());
    if let Some(dep) = &acp_dep {
        base = base.cell_dep(dep.clone());
    }
    if let Some(point) = recipient_point {
        base = base
            .input(CellInput::new(point.clone(), 0))
            .witness(if receiver_point.is_some() {
                placeholder.as_bytes().pack()
            } else {
                Bytes::new().pack()
            });
    }
    let base = base.build();
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|error| ChequeClaimError::Build(error.to_string()))?;
    collector.set_acceptable_indexer_leftbehind(10);
    let headers = DefaultHeaderDepResolver::new(request.node_url);
    let mut balancer =
        CapacityBalancer::new_simple(receiver_lock.clone(), placeholder, request.fee_rate);
    let tx = balancer
        .balance_tx_capacity(&base, &mut collector, &tx_deps, &deps, &headers)
        .map_err(|error| ChequeClaimError::Build(error.to_string()))?;
    let inputs = tx.inputs().into_iter().collect::<Vec<_>>();
    let outputs = tx.outputs().into_iter().collect::<Vec<_>>();
    let output_data = tx.outputs_data().into_iter().collect::<Vec<_>>();
    let fee_payer_start = if recipient_point.is_some() { 2 } else { 1 };
    if inputs.len() <= fee_payer_start
        || outputs.len() < 2
        || outputs.len() > 3
        || inputs[0].previous_output() != cheque_point
        || recipient_point.is_some_and(|point| inputs[1].previous_output() != *point)
        || outputs[0] != recipient_output
        || output_data[0].raw_data() != data
        || outputs[1].lock() != sender_lock
        || outputs[1].type_().to_opt().is_some()
        || outputs[1].capacity() != cheque_cell.capacity()
        || !output_data[1].raw_data().is_empty()
        || !tx.cell_deps().into_iter().any(|dep| dep == cheque_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == sudt_dep)
        || !tx.cell_deps().into_iter().any(|dep| dep == receiver_dep)
        || acp_dep
            .as_ref()
            .is_some_and(|expected| !tx.cell_deps().into_iter().any(|dep| dep == *expected))
    {
        return Err(ChequeClaimError::UnexpectedTransaction);
    }
    let mut input_capacity = 0u64;
    for (index, input) in inputs.iter().enumerate() {
        let since: u64 = input.since().unpack();
        if since != 0 {
            return Err(ChequeClaimError::UnexpectedTransaction);
        }
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|_| ChequeClaimError::StaleCell)?;
        if index >= fee_payer_start
            && (cell.lock() != receiver_lock || cell.type_().to_opt().is_some())
        {
            return Err(ChequeClaimError::UnexpectedTransaction);
        }
        input_capacity = input_capacity
            .checked_add(cell.capacity().unpack())
            .ok_or(ChequeClaimError::Overflow)?;
    }
    if outputs.len() == 3
        && (outputs[2].lock() != receiver_lock
            || outputs[2].type_().to_opt().is_some()
            || !output_data[2].raw_data().is_empty())
    {
        return Err(ChequeClaimError::UnexpectedTransaction);
    }
    let output_capacity = outputs
        .iter()
        .try_fold(0u64, |sum, cell| sum.checked_add(cell.capacity().unpack()))
        .ok_or(ChequeClaimError::Overflow)?;
    let fee = input_capacity
        .checked_sub(output_capacity)
        .ok_or(ChequeClaimError::Overflow)?;
    let required = FeeRate::from_u64(request.fee_rate)
        .fee(tx.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee < required {
        return Err(ChequeClaimError::UnexpectedTransaction);
    }
    if fee > request.max_fee_shannons {
        return Err(ChequeClaimError::FeeTooHigh {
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

fn cheque_dep(node: &CkbRpcClient, network: NetworkType) -> Result<CellDep, ChequeClaimError> {
    let hash = match network {
        NetworkType::Mainnet => MAINNET_CHEQUE_DEP,
        NetworkType::Testnet => TESTNET_CHEQUE_DEP,
        _ => return Err(ChequeClaimError::ChequeDeployment),
    };
    let out_point = OutPoint::new_builder()
        .tx_hash(
            Byte32::from_slice(&hex::decode(hash).expect("fixed hash")).expect("fixed hash length"),
        )
        .index(0u32)
        .build();
    if node.get_live_cell(out_point.clone().into(), false)?.status != "live" {
        return Err(ChequeClaimError::ChequeDeployment);
    }
    Ok(CellDep::new_builder()
        .out_point(out_point)
        .dep_type(DepType::DepGroup)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claim_rejects_invalid_settings_before_network_access() {
        let request = ChequeClaimRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Testnet,
            sender: "invalid",
            receiver: "invalid",
            type_args: "invalid",
            fee_rate: 0,
            max_fee_shannons: 1,
            max_cells: 1,
        };
        assert!(matches!(
            prepare_basic_sudt_cheque_claim(&request),
            Err(ChequeClaimError::InvalidSettings)
        ));
    }

    #[test]
    fn sender_withdrawal_waits_for_six_complete_epochs() {
        let created = EpochNumberWithFraction::new(100, 50, 100);
        assert!(!withdrawal_mature(
            created,
            EpochNumberWithFraction::new(106, 99, 200)
        ));
        assert!(withdrawal_mature(
            created,
            EpochNumberWithFraction::new(106, 100, 200)
        ));
        assert!(withdrawal_mature(
            created,
            EpochNumberWithFraction::new(107, 0, 100)
        ));
    }
}
