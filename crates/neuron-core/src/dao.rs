//! Guarded Nervos DAO deposit and phase-one withdrawal construction.

use crate::{Branch, IndexerAddressSource, IndexerError, SignError};
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::constants::{DAO_TYPE_HASH, SIGHASH_TYPE_HASH};
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellDepResolver, DefaultCellCollector, DefaultCellDepResolver, DefaultHeaderDepResolver,
    DefaultTransactionDependencyProvider, HeaderDepResolver, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::dao::{
    DaoDepositBuilder, DaoDepositReceiver, DaoPrepareBuilder, DaoWithdrawBuilder, DaoWithdrawItem,
    DaoWithdrawReceiver,
};
use ckb_sdk::tx_builder::{CapacityBalancer, TxBuilder};
use ckb_sdk::types::{Address, NetworkType, Since, SinceType};
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, Capacity, FeeRate, ScriptHashType, TransactionView};
use ckb_types::packed::{CellInput, CellOutput, OutPoint, Script, WitnessArgs};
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

#[derive(Debug, Clone)]
pub struct DaoPrepareRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub deposit_out_point: OutPoint,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
}

pub struct PreparedDaoWithdrawal {
    pub fee_shannons: u64,
    pub indexer_tip_before_build: u64,
    pub(crate) unsigned: TransactionView,
}

#[derive(Debug, Clone)]
pub struct DaoClaimRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub sender: &'a str,
    pub prepared_out_point: OutPoint,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
}

pub struct PreparedDaoClaim {
    pub fee_shannons: u64,
    pub maximum_withdraw_shannons: u64,
    pub unlock_epoch_full_value: u64,
    pub indexer_tip_before_build: u64,
    pub(crate) unsigned: TransactionView,
}

impl PreparedDaoClaim {
    pub fn transaction(&self) -> JsonTransactionView {
        self.unsigned.clone().into()
    }
}

/// Sign a reviewed phase-two DAO claim without submitting it.
pub fn sign_prepared_dao_claim(
    prepared: PreparedDaoClaim,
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

pub fn sign_prepared_dao_claim_from_master(
    prepared: PreparedDaoClaim,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedDaoDeposit, SignError> {
    sign_dao_from_master(
        prepared.unsigned,
        prepared.fee_shannons,
        master,
        branch,
        index,
        network,
        expected_sender,
        node_url,
    )
}

#[derive(Debug, Error)]
pub enum DaoClaimError {
    #[error("DAO claim requires a standard secp256k1 sender address")]
    InvalidSender,
    #[error("DAO claim fee rate and limit must be greater than zero")]
    InvalidFee,
    #[error("The requested phase-one DAO cell is not live or does not match the sender")]
    InvalidPreparedCell,
    #[error("The DAO deposit and preparation headers are missing or invalid")]
    InvalidHeaders,
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure the CKB RPC client or cell collector")]
    ClientConfiguration,
    #[error("Could not resolve CKB cell dependencies: {0}")]
    CellDeps(String),
    #[error("The DAO claim builder produced an unexpected transaction")]
    UnexpectedTransaction,
    #[error("DAO claim capacity arithmetic overflowed")]
    CapacityOverflow,
    #[error("Prepared fee {actual} shannons exceeds the configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not resolve a DAO header: {0}")]
    HeaderLookup(String),
    #[error("Could not build a DAO claim: {0}")]
    Build(#[from] ckb_sdk::tx_builder::TxBuilderError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
}

impl PreparedDaoWithdrawal {
    pub fn transaction(&self) -> JsonTransactionView {
        self.unsigned.clone().into()
    }
}

/// Sign a reviewed phase-one DAO withdrawal preparation without submitting it.
pub fn sign_prepared_dao_withdrawal(
    prepared: PreparedDaoWithdrawal,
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

pub fn sign_prepared_dao_withdrawal_from_master(
    prepared: PreparedDaoWithdrawal,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedDaoDeposit, SignError> {
    sign_dao_from_master(
        prepared.unsigned,
        prepared.fee_shannons,
        master,
        branch,
        index,
        network,
        expected_sender,
        node_url,
    )
}

#[derive(Debug, Error)]
pub enum DaoPrepareError {
    #[error("DAO withdrawal preparation requires a standard secp256k1 sender address")]
    InvalidSender,
    #[error("DAO withdrawal fee rate and limit must be greater than zero")]
    InvalidFee,
    #[error(
        "The requested DAO deposit cell is not live, belongs to another lock, or has invalid data"
    )]
    InvalidDeposit,
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure the CKB RPC client or cell collector")]
    ClientConfiguration,
    #[error("Could not resolve CKB cell dependencies: {0}")]
    CellDeps(String),
    #[error("The DAO withdrawal builder produced an unexpected transaction")]
    UnexpectedTransaction,
    #[error("DAO withdrawal capacity arithmetic overflowed")]
    CapacityOverflow,
    #[error("Prepared fee {actual} shannons exceeds the configured limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Could not inspect a transaction input: {0}")]
    InputLookup(String),
    #[error("Could not resolve the DAO deposit block: {0}")]
    HeaderLookup(String),
    #[error("Could not build a DAO withdrawal preparation: {0}")]
    Build(#[from] ckb_sdk::tx_builder::TxBuilderError),
    #[error("Could not balance a DAO withdrawal preparation: {0}")]
    Balance(#[from] ckb_sdk::tx_builder::BalanceTxCapacityError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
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

/// Prepare one live DAO deposit cell for withdrawal. This is phase one only;
/// the resulting cell must mature before a separate claim transaction.
pub fn prepare_dao_withdrawal(
    request: &DaoPrepareRequest<'_>,
) -> Result<PreparedDaoWithdrawal, DaoPrepareError> {
    let sender = Address::from_str(request.sender).map_err(|_| DaoPrepareError::InvalidSender)?;
    if sender.network() != request.network {
        return Err(DaoPrepareError::InvalidSender);
    }
    let sender_lock = Script::from(&sender);
    if sender_lock.code_hash() != SIGHASH_TYPE_HASH.pack()
        || sender_lock.hash_type() != ScriptHashType::Type.into()
        || sender_lock.args().raw_data().len() != 20
    {
        return Err(DaoPrepareError::InvalidSender);
    }
    if request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(DaoPrepareError::InvalidFee);
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, Duration::from_secs(15))
        .map_err(|_| DaoPrepareError::ClientConfiguration)?;
    let live = node.get_live_cell(request.deposit_out_point.clone().into(), true)?;
    if live.status != "live" {
        return Err(DaoPrepareError::InvalidDeposit);
    }
    let live_block_hash = live.block_hash;
    let cell = live.cell.ok_or(DaoPrepareError::InvalidDeposit)?;
    let deposit = CellOutput::from(cell.output);
    let dao_script = Script::new_builder()
        .code_hash(DAO_TYPE_HASH.pack())
        .hash_type(ScriptHashType::Type)
        .build();
    if deposit.lock() != sender_lock
        || deposit.type_().to_opt() != Some(dao_script.clone())
        || cell
            .data
            .as_ref()
            .is_none_or(|data| data.content.as_bytes() != [0u8; 8])
    {
        return Err(DaoPrepareError::InvalidDeposit);
    }
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(DaoPrepareError::MissingGenesis)?;
    let cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| DaoPrepareError::CellDeps(error.to_string()))?;
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let deposit_header = header_deps
        .resolve_by_tx(&request.deposit_out_point.tx_hash())
        .map_err(|error| DaoPrepareError::HeaderLookup(error.to_string()))?
        .ok_or(DaoPrepareError::InvalidDeposit)?;
    let deposit_header_hash: ckb_types::H256 = deposit_header.hash().unpack();
    if live_block_hash != Some(deposit_header_hash) {
        return Err(DaoPrepareError::InvalidDeposit);
    }
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector =
        DefaultCellCollector::new_with_timeout(request.node_url, Duration::from_secs(15))
            .map_err(|_| DaoPrepareError::ClientConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let tx = build_balanced_dao_prepare(
        request.deposit_out_point.clone(),
        sender_lock.clone(),
        request.fee_rate,
        &mut collector,
        &cell_deps,
        &header_deps,
        &tx_deps,
    )?;
    let fee_shannons = validate_dao_prepare(
        &tx,
        &request.deposit_out_point,
        &deposit,
        &sender_lock,
        &dao_script,
        deposit_header.number(),
        &deposit_header.hash(),
        &cell_deps,
        &tx_deps,
    )?;
    if fee_shannons > request.max_fee_shannons {
        return Err(DaoPrepareError::FeeTooHigh {
            actual: fee_shannons,
            limit: request.max_fee_shannons,
        });
    }
    Ok(PreparedDaoWithdrawal {
        fee_shannons,
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned: tx,
    })
}

/// Build phase two of a DAO withdrawal. `unlock_epoch_full_value` is the
/// absolute epoch encoded into the input's `since`; nodes reject an early claim.
pub fn prepare_dao_claim(request: &DaoClaimRequest<'_>) -> Result<PreparedDaoClaim, DaoClaimError> {
    let sender = Address::from_str(request.sender).map_err(|_| DaoClaimError::InvalidSender)?;
    if sender.network() != request.network {
        return Err(DaoClaimError::InvalidSender);
    }
    let sender_lock = Script::from(&sender);
    if sender_lock.code_hash() != SIGHASH_TYPE_HASH.pack()
        || sender_lock.hash_type() != ScriptHashType::Type.into()
        || sender_lock.args().raw_data().len() != 20
    {
        return Err(DaoClaimError::InvalidSender);
    }
    if request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(DaoClaimError::InvalidFee);
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, Duration::from_secs(15))
        .map_err(|_| DaoClaimError::ClientConfiguration)?;
    let live = node.get_live_cell(request.prepared_out_point.clone().into(), true)?;
    if live.status != "live" {
        return Err(DaoClaimError::InvalidPreparedCell);
    }
    let live_block_hash = live.block_hash;
    let cell = live.cell.ok_or(DaoClaimError::InvalidPreparedCell)?;
    let prepared_cell = CellOutput::from(cell.output);
    let dao_script = Script::new_builder()
        .code_hash(DAO_TYPE_HASH.pack())
        .hash_type(ScriptHashType::Type)
        .build();
    let data = cell.data.ok_or(DaoClaimError::InvalidPreparedCell)?.content;
    let deposit_number = if data.as_bytes().len() == 8 {
        u64::from_le_bytes(data.as_bytes().try_into().unwrap())
    } else {
        return Err(DaoClaimError::InvalidPreparedCell);
    };
    if deposit_number == 0
        || prepared_cell.lock() != sender_lock
        || prepared_cell.type_().to_opt() != Some(dao_script.clone())
    {
        return Err(DaoClaimError::InvalidPreparedCell);
    }
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(DaoClaimError::MissingGenesis)?;
    let cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|error| DaoClaimError::CellDeps(error.to_string()))?;
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let prepare_header = header_deps
        .resolve_by_tx(&request.prepared_out_point.tx_hash())
        .map_err(|error| DaoClaimError::HeaderLookup(error.to_string()))?
        .ok_or(DaoClaimError::InvalidHeaders)?;
    let prepare_header_hash: ckb_types::H256 = prepare_header.hash().unpack();
    if live_block_hash != Some(prepare_header_hash) {
        return Err(DaoClaimError::InvalidHeaders);
    }
    let deposit_header = header_deps
        .resolve_by_number(deposit_number)
        .map_err(|error| DaoClaimError::HeaderLookup(error.to_string()))?
        .ok_or(DaoClaimError::InvalidHeaders)?;
    if deposit_header.number() > prepare_header.number()
        || deposit_header.epoch().number() > prepare_header.epoch().number()
    {
        return Err(DaoClaimError::InvalidHeaders);
    }
    let deposit_dao = deposit_header.dao().raw_data();
    let prepare_dao = prepare_header.dao().raw_data();
    if deposit_dao[8..16] == [0u8; 8] || prepare_dao[8..16] == [0u8; 8] {
        return Err(DaoClaimError::InvalidHeaders);
    }
    let occupied = prepared_cell
        .occupied_capacity(Capacity::bytes(8).map_err(|_| DaoClaimError::CapacityOverflow)?)
        .map_err(|_| DaoClaimError::CapacityOverflow)?
        .as_u64();
    let maximum_withdraw_shannons = ckb_sdk::util::calculate_dao_maximum_withdraw4(
        &deposit_header,
        &prepare_header,
        &prepared_cell,
        occupied,
    );
    let unlock_epoch = ckb_sdk::util::minimal_unlock_point(&deposit_header, &prepare_header);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let mut collector =
        DefaultCellCollector::new_with_timeout(request.node_url, Duration::from_secs(15))
            .map_err(|_| DaoClaimError::ClientConfiguration)?;
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let builder = DaoWithdrawBuilder::new(
        vec![DaoWithdrawItem::new(
            request.prepared_out_point.clone(),
            Some(placeholder),
        )],
        DaoWithdrawReceiver::LockScript {
            script: sender_lock.clone(),
            fee_rate: Some(FeeRate::from_u64(request.fee_rate)),
        },
    );
    let tx = builder.build_base(&mut collector, &cell_deps, &header_deps, &tx_deps)?;
    let fee_shannons = validate_dao_claim(
        &tx,
        &request.prepared_out_point,
        &sender_lock,
        maximum_withdraw_shannons,
        unlock_epoch.full_value(),
        &deposit_header.hash(),
        &prepare_header.hash(),
        request.fee_rate,
    )?;
    if fee_shannons > request.max_fee_shannons {
        return Err(DaoClaimError::FeeTooHigh {
            actual: fee_shannons,
            limit: request.max_fee_shannons,
        });
    }
    Ok(PreparedDaoClaim {
        fee_shannons,
        maximum_withdraw_shannons,
        unlock_epoch_full_value: unlock_epoch.full_value(),
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned: tx,
    })
}

#[allow(clippy::too_many_arguments)]
fn validate_dao_claim(
    tx: &TransactionView,
    prepared_out_point: &OutPoint,
    sender_lock: &Script,
    maximum_withdraw_shannons: u64,
    unlock_epoch_full_value: u64,
    deposit_header_hash: &ckb_types::packed::Byte32,
    prepare_header_hash: &ckb_types::packed::Byte32,
    fee_rate: u64,
) -> Result<u64, DaoClaimError> {
    if tx.inputs().len() != 1
        || tx.outputs().len() != 1
        || tx.outputs_data().len() != 1
        || tx.cell_deps().len() < 2
    {
        return Err(DaoClaimError::UnexpectedTransaction);
    }
    let input = tx
        .inputs()
        .get(0)
        .ok_or(DaoClaimError::UnexpectedTransaction)?;
    let expected_since = Since::new(
        SinceType::EpochNumberWithFraction,
        unlock_epoch_full_value,
        false,
    )
    .value();
    let actual_since: u64 = input.since().unpack();
    if input.previous_output() != *prepared_out_point || actual_since != expected_since {
        return Err(DaoClaimError::UnexpectedTransaction);
    }
    let output = tx.output(0).ok_or(DaoClaimError::UnexpectedTransaction)?;
    if output.lock() != *sender_lock
        || output.type_().to_opt().is_some()
        || !tx.outputs_data().get(0).unwrap().raw_data().is_empty()
        || !tx
            .header_deps()
            .into_iter()
            .any(|hash| hash == *deposit_header_hash)
        || !tx
            .header_deps()
            .into_iter()
            .any(|hash| hash == *prepare_header_hash)
    {
        return Err(DaoClaimError::UnexpectedTransaction);
    }
    let witness = tx
        .witnesses()
        .get(0)
        .ok_or(DaoClaimError::UnexpectedTransaction)?
        .raw_data();
    let witness =
        WitnessArgs::from_slice(&witness).map_err(|_| DaoClaimError::UnexpectedTransaction)?;
    if witness.lock().to_opt().is_none_or(|lock| {
        let bytes = lock.raw_data();
        bytes.len() != 65 || bytes.iter().any(|byte| *byte != 0)
    }) || witness
        .input_type()
        .to_opt()
        .is_none_or(|data| data.raw_data().as_ref() != [0u8; 8])
    {
        return Err(DaoClaimError::UnexpectedTransaction);
    }
    let output_capacity: u64 = output.capacity().unpack();
    let fee_shannons = maximum_withdraw_shannons
        .checked_sub(output_capacity)
        .ok_or(DaoClaimError::CapacityOverflow)?;
    let minimum_fee = FeeRate::from_u64(fee_rate)
        .fee(tx.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee_shannons < minimum_fee {
        return Err(DaoClaimError::UnexpectedTransaction);
    }
    Ok(fee_shannons)
}

fn build_balanced_dao_prepare(
    deposit_out_point: OutPoint,
    sender_lock: Script,
    fee_rate: u64,
    collector: &mut dyn ckb_sdk::traits::CellCollector,
    cell_deps: &dyn CellDepResolver,
    header_deps: &dyn HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<TransactionView, DaoPrepareError> {
    let builder = DaoPrepareBuilder::from(vec![CellInput::new(deposit_out_point, 0)]);
    let base = builder.build_base(collector, cell_deps, header_deps, tx_deps)?;
    let placeholder = WitnessArgs::new_builder()
        .lock(Some(Bytes::from(vec![0u8; 65])).pack())
        .build();
    let base = base
        .as_advanced_builder()
        .set_witnesses(vec![placeholder.as_bytes().pack()])
        .build();
    let mut balancer = CapacityBalancer::new_simple(sender_lock, placeholder, fee_rate);
    Ok(balancer.balance_tx_capacity(&base, collector, tx_deps, cell_deps, header_deps)?)
}

#[allow(clippy::too_many_arguments)]
fn validate_dao_prepare(
    tx: &TransactionView,
    deposit_out_point: &OutPoint,
    deposit: &CellOutput,
    sender_lock: &Script,
    dao_script: &Script,
    deposit_block_number: u64,
    deposit_block_hash: &ckb_types::packed::Byte32,
    cell_deps: &dyn CellDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<u64, DaoPrepareError> {
    if tx.inputs().is_empty()
        || !(1..=2).contains(&tx.outputs().len())
        || tx.inputs().get(0).unwrap().previous_output() != *deposit_out_point
        || tx.output(0) != Some(deposit.clone())
        || tx.outputs_data().get(0).map(|data| data.raw_data())
            != Some(Bytes::from(deposit_block_number.to_le_bytes().to_vec()))
        || !tx
            .header_deps()
            .into_iter()
            .any(|hash| hash == *deposit_block_hash)
    {
        return Err(DaoPrepareError::UnexpectedTransaction);
    }
    for (index, output) in tx.outputs().into_iter().enumerate().skip(1) {
        if output.lock() != *sender_lock
            || output.type_().to_opt().is_some()
            || tx
                .outputs_data()
                .get(index)
                .is_none_or(|data| !data.raw_data().is_empty())
        {
            return Err(DaoPrepareError::UnexpectedTransaction);
        }
    }
    let dao_dep = cell_deps
        .resolve(dao_script)
        .ok_or(DaoPrepareError::UnexpectedTransaction)?;
    if !tx.cell_deps().into_iter().any(|dep| dep == dao_dep) {
        return Err(DaoPrepareError::UnexpectedTransaction);
    }
    let mut input_total = 0u64;
    for (index, input) in tx.inputs().into_iter().enumerate() {
        let since: u64 = input.since().unpack();
        if since != 0 {
            return Err(DaoPrepareError::UnexpectedTransaction);
        }
        let cell = tx_deps
            .get_cell(&input.previous_output())
            .map_err(|error| DaoPrepareError::InputLookup(error.to_string()))?;
        let data = tx_deps
            .get_cell_data(&input.previous_output())
            .map_err(|error| DaoPrepareError::InputLookup(error.to_string()))?;
        let valid = if index == 0 {
            cell == *deposit && data.as_ref() == [0u8; 8]
        } else {
            cell.lock() == *sender_lock && cell.type_().to_opt().is_none() && data.is_empty()
        };
        if !valid {
            return Err(DaoPrepareError::UnexpectedTransaction);
        }
        input_total = input_total
            .checked_add(cell.capacity().unpack())
            .ok_or(DaoPrepareError::CapacityOverflow)?;
    }
    let output_total = tx
        .outputs()
        .into_iter()
        .try_fold(0u64, |sum, output| {
            sum.checked_add(output.capacity().unpack())
        })
        .ok_or(DaoPrepareError::CapacityOverflow)?;
    input_total
        .checked_sub(output_total)
        .ok_or(DaoPrepareError::CapacityOverflow)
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

pub fn sign_prepared_dao_deposit_from_master(
    prepared: PreparedDaoDeposit,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedDaoDeposit, SignError> {
    sign_dao_from_master(
        prepared.unsigned,
        prepared.fee_shannons,
        master,
        branch,
        index,
        network,
        expected_sender,
        node_url,
    )
}

#[allow(clippy::too_many_arguments)]
fn sign_dao_from_master(
    unsigned: TransactionView,
    fee_shannons: u64,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedDaoDeposit, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = crate::signing::sign_view_from_master(
        unsigned,
        &tx_deps,
        master,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(SignedDaoDeposit {
        transaction: signed.into(),
        fee_shannons,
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
    fn dao_prepare_requires_nonzero_fee_before_network_access() {
        let request = DaoPrepareRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Mainnet,
            sender: SENDER,
            deposit_out_point: random_out_point(),
            fee_rate: 0,
            max_fee_shannons: 100_000_000,
        };
        assert!(matches!(
            prepare_dao_withdrawal(&request),
            Err(DaoPrepareError::InvalidFee)
        ));
    }

    #[test]
    fn dao_claim_requires_nonzero_fee_before_network_access() {
        let request = DaoClaimRequest {
            node_url: "http://127.0.0.1:1",
            network: NetworkType::Mainnet,
            sender: SENDER,
            prepared_out_point: random_out_point(),
            fee_rate: 0,
            max_fee_shannons: 100_000_000,
        };
        assert!(matches!(
            prepare_dao_claim(&request),
            Err(DaoClaimError::InvalidFee)
        ));
    }

    #[test]
    fn dao_claim_sets_maturity_and_compensation_without_extra_inputs() {
        use ckb_types::core::HeaderBuilder;
        use ckb_types::packed::Byte32;

        fn header(number: u64, epoch: u64, ar: u64) -> ckb_types::core::HeaderView {
            let mut dao = [0u8; 32];
            dao[8..16].copy_from_slice(&ar.to_le_bytes());
            HeaderBuilder::default()
                .number(number)
                .epoch(ckb_types::core::EpochNumberWithFraction::new(epoch, 0, 100).full_value())
                .dao(Byte32::from_slice(&dao).unwrap())
                .build()
        }
        let sender = Script::from(&Address::from_str(SENDER).unwrap());
        let dao_script = Script::new_builder()
            .code_hash(DAO_TYPE_HASH.pack())
            .hash_type(ScriptHashType::Type)
            .build();
        let prepared_cell = CellOutput::new_builder()
            .capacity(220 * 100_000_000u64)
            .lock(sender.clone())
            .type_(Some(dao_script).pack())
            .build();
        let deposit_header = header(100, 1, 10_000_000_000_123_456);
        let prepare_header = header(18_100, 181, 10_100_000_000_123_456);
        let out_point = random_out_point();
        let mut context = Context::default();
        context.add_header(deposit_header.clone());
        context.add_header(prepare_header.clone());
        context.add_live_cell(
            CellInput::new(out_point.clone(), 0),
            prepared_cell.clone(),
            Bytes::from(100u64.to_le_bytes().to_vec()),
            Some(prepare_header.hash()),
        );
        for hash in [SIGHASH_TYPE_HASH, DAO_TYPE_HASH] {
            let dep = CellDep::new_builder()
                .out_point(random_out_point())
                .dep_type(DepType::Code)
                .build();
            context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
            context.add_cell_dep_map(ScriptId::new_type(hash), dep);
        }
        let placeholder = WitnessArgs::new_builder()
            .lock(Some(Bytes::from(vec![0u8; 65])).pack())
            .build();
        let builder = DaoWithdrawBuilder::new(
            vec![DaoWithdrawItem::new(out_point.clone(), Some(placeholder))],
            DaoWithdrawReceiver::LockScript {
                script: sender.clone(),
                fee_rate: Some(FeeRate::from_u64(1_000)),
            },
        );
        let tx = builder
            .build_base(
                &mut context.to_live_cells_context(),
                &context,
                &context,
                &context,
            )
            .unwrap();
        let occupied = prepared_cell
            .occupied_capacity(Capacity::bytes(8).unwrap())
            .unwrap()
            .as_u64();
        let maximum = ckb_sdk::util::calculate_dao_maximum_withdraw4(
            &deposit_header,
            &prepare_header,
            &prepared_cell,
            occupied,
        );
        let unlock = ckb_sdk::util::minimal_unlock_point(&deposit_header, &prepare_header);
        let fee = validate_dao_claim(
            &tx,
            &out_point,
            &sender,
            maximum,
            unlock.full_value(),
            &deposit_header.hash(),
            &prepare_header.hash(),
            1_000,
        )
        .unwrap();
        assert!(fee > 0 && fee < 1_000_000);
        assert_eq!(tx.inputs().len(), 1);
        let claim_capacity: u64 = tx.output(0).unwrap().capacity().unpack();
        let deposit_capacity: u64 = prepared_cell.capacity().unpack();
        assert!(claim_capacity > deposit_capacity);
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
        context.verify_tx_fee(&signed, 1_000).unwrap();
        let master: [u8; 64] = hex::decode("1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e")
            .unwrap().try_into().unwrap();
        let imported_signed = crate::signing::sign_view_from_master(
            tx,
            &context,
            &master,
            Branch::Receiving,
            0,
            NetworkType::Mainnet,
            SENDER,
        )
        .unwrap();
        assert_eq!(
            signed.witnesses().as_slice(),
            imported_signed.witnesses().as_slice()
        );
    }

    #[test]
    fn dao_prepare_preserves_deposit_capacity_and_records_deposit_block() {
        use ckb_types::core::HeaderBuilder;

        let sender = Script::from(&Address::from_str(SENDER).unwrap());
        let dao_script = Script::new_builder()
            .code_hash(DAO_TYPE_HASH.pack())
            .hash_type(ScriptHashType::Type)
            .build();
        let deposit = CellOutput::new_builder()
            .capacity(120 * 100_000_000u64)
            .lock(sender.clone())
            .type_(Some(dao_script.clone()).pack())
            .build();
        let header = HeaderBuilder::default()
            .number(100)
            .epoch(ckb_types::core::EpochNumberWithFraction::new(1, 0, 100).full_value())
            .build();
        let out_point = random_out_point();
        let mut context = Context::default();
        context.add_header(header.clone());
        context.add_live_cell(
            CellInput::new(out_point.clone(), 0),
            deposit.clone(),
            Bytes::from(vec![0u8; 8]),
            Some(header.hash()),
        );
        context.add_simple_live_cell(random_out_point(), sender.clone(), Some(100 * 100_000_000));
        for hash in [SIGHASH_TYPE_HASH, DAO_TYPE_HASH] {
            let dep = CellDep::new_builder()
                .out_point(random_out_point())
                .dep_type(DepType::Code)
                .build();
            context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
            context.add_cell_dep_map(ScriptId::new_type(hash), dep);
        }
        let tx = build_balanced_dao_prepare(
            out_point.clone(),
            sender.clone(),
            1_000,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        let fee = validate_dao_prepare(
            &tx,
            &out_point,
            &deposit,
            &sender,
            &dao_script,
            100,
            &header.hash(),
            &context,
            &context,
        )
        .unwrap();
        assert!(fee > 0 && fee < 1_000_000);
        assert_eq!(tx.output(0), Some(deposit));
        assert_eq!(
            tx.outputs_data().get(0).unwrap().raw_data(),
            Bytes::from(100u64.to_le_bytes().to_vec())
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
        context.verify_tx_fee(&signed, 1_000).unwrap();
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
