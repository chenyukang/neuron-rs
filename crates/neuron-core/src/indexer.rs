use crate::{AddressActivity, AddressActivitySource};
use ckb_jsonrpc_types::{Either, JsonBytes, OutPoint, ScriptHashType, Status, TransactionView};
use ckb_sdk::constants::DAO_TYPE_HASH;
use ckb_sdk::rpc::ckb_indexer::{
    CellType, Order, ScriptType, SearchKey, SearchKeyFilter, SearchMode, Tx,
};
use ckb_sdk::rpc::{CkbRpcClient, IndexerRpcClient, RpcError};
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::H256;
use serde::Serialize;
use std::collections::HashMap;
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

const MAINNET_GENESIS: &str = "0x92b197aa1fba0f63633922c61c92375c9c074a93e85963554f5499fe1450d0e5";
const TESTNET_GENESIS: &str = "0x10639e0895502b5688a6be8cf69460d76541bfa4821629d86d62ba0aae3f9606";
const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const LIVE_SNAPSHOT_ATTEMPTS: usize = 3;

#[derive(Debug, Error)]
pub enum IndexerError {
    #[error("Only CKB mainnet and testnet are supported by this indexer adapter")]
    UnsupportedNetwork,
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("CKB node did not return a genesis block hash")]
    MissingGenesis,
    #[error("CKB node is connected to a different network")]
    WrongNetwork,
    #[error("CKB full node is still downloading the chain")]
    NodeSyncing,
    #[error("CKB indexer is not ready")]
    IndexerNotReady,
    #[error("CKB indexer is {behind_by} blocks behind the node; wait for sync")]
    IndexerBehind { behind_by: u64 },
    #[error("CKB indexer tip is ahead of the connected node")]
    IndexerAhead,
    #[error("CKB indexer and node disagree on the indexed block hash")]
    IndexerForkMismatch,
    #[error("Address is invalid or belongs to a different network")]
    InvalidAddress,
    #[error("Address balance scan limit must be greater than zero")]
    InvalidBalanceLimit,
    #[error("DAO position scan limit must be greater than zero")]
    InvalidDaoLimit,
    #[error("Address has more DAO cells than the scan limit; increase the limit and retry")]
    DaoCellLimit,
    #[error("DAO cell has invalid 8-byte phase data")]
    MalformedDaoCell,
    #[error("Indexer tip changed during the DAO position scan; retry")]
    DaoTipChanged,
    #[error("Address has more live cells than the scan limit; increase the limit and retry")]
    BalanceCellLimit,
    #[error("Indexer omitted cell data requested for balance classification")]
    MissingCellData,
    #[error("Indexer returned a repeated pagination cursor")]
    RepeatedCursor,
    #[error("Indexer tip changed during the balance scan; retry")]
    BalanceTipChanged,
    #[error("Address capacity sum exceeded the supported range")]
    BalanceOverflow,
    #[error("A recognized token cell has fewer than 16 data bytes")]
    MalformedTokenCell,
    #[error("Token amount sum exceeded the supported range")]
    TokenOverflow,
    #[error("Address history scan limit must be greater than zero")]
    InvalidHistoryLimit,
    #[error("Indexer did not group transactions as requested")]
    HistoryNotGrouped,
    #[error("Indexed history snapshot is no longer canonical; retry")]
    HistorySnapshotInvalidated,
    #[error("Detailed history is limited to 100 transactions per query")]
    DetailedHistoryLimit,
    #[error("A committed history transaction or its parent output is unavailable")]
    HistoryTransactionMissing,
    #[error("The node and indexer disagree on a history transaction")]
    HistoryTransactionMismatch,
    #[error("A history transaction references an invalid input or output index")]
    HistoryIndexOutOfRange,
    #[error("History capacity arithmetic overflowed")]
    HistoryCapacityOverflow,
    #[error("CKB history RPC failed during {step}: {source}")]
    HistoryRpc {
        step: &'static str,
        #[source]
        source: Box<RpcError>,
    },
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] RpcError),
}

/// A read-only source backed by a full CKB node's built-in indexer RPC.
///
/// The node and indexer share one endpoint. Light-client RPC has different
/// transaction response shapes and needs a separate adapter.
pub struct IndexerAddressSource {
    node: CkbRpcClient,
    indexer: IndexerRpcClient,
    network: NetworkType,
    initial_indexer_tip: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct AddressBalance {
    pub plain_shannons: u64,
    pub dao_shannons: u64,
    pub typed_shannons: u64,
    pub data_shannons: u64,
    pub total_shannons: u64,
    pub live_cells: u32,
    pub indexer_tip: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TokenKind {
    Sudt,
    Xudt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TokenBalance {
    pub kind: TokenKind,
    pub type_script: ckb_jsonrpc_types::Script,
    /// Decimal string preserves all 128 bits in JSON consumers.
    pub amount: String,
    pub live_cells: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressInventory {
    pub balance: AddressBalance,
    pub tokens: Vec<TokenBalance>,
    pub unrecognized_typed_cells: u32,
    pub cells: Vec<CellSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CellSummary {
    pub out_point: OutPoint,
    pub block_number: u64,
    pub capacity_shannons: u64,
    pub category: CellKind,
    pub type_script: Option<ckb_jsonrpc_types::Script>,
    pub data_bytes: usize,
    pub token_kind: Option<TokenKind>,
    pub token_amount: Option<String>,
}

struct TokenAccumulator {
    kind: TokenKind,
    type_script: ckb_jsonrpc_types::Script,
    amount: u128,
    live_cells: u32,
}

const SUDT_MAINNET_CODE_HASH: &str =
    "5e7a36a77e68eecc013dfa2fe6a23f3b6c344b04005808694ae6dd45eea4cfd5";
const SUDT_TESTNET_CODE_HASH: &str =
    "c5e5dcf215925f7ef4dfaf5f4b4f105bc321c02776d6e7d52a1db3fcd9d011a4";
const XUDT_DATA1_CODE_HASH: &str =
    "50bd8d6680b8b9cf98b73f3c08faf8b2a21914311954118ad6609be6e78a1b95";
const XUDT_TESTNET_TYPE_CODE_HASH: &str =
    "25c29dc317811a6f6f3985a7a9ebc4838bd388d19d0feeecf0bcd60f6c0975bb";

fn token_kind(script: &ckb_jsonrpc_types::Script, network: NetworkType) -> Option<TokenKind> {
    if script.args.len() < 32 {
        return None;
    }
    let code_hash = &script.code_hash;
    let fixed_hash = |value: &str| H256::from_str(value).expect("fixed token code hash");
    if script.hash_type == ScriptHashType::Type
        && code_hash
            == &fixed_hash(match network {
                NetworkType::Mainnet => SUDT_MAINNET_CODE_HASH,
                NetworkType::Testnet => SUDT_TESTNET_CODE_HASH,
                _ => return None,
            })
    {
        Some(TokenKind::Sudt)
    } else if script.hash_type == ScriptHashType::Data1
        && code_hash == &fixed_hash(XUDT_DATA1_CODE_HASH)
        || network == NetworkType::Testnet
            && script.hash_type == ScriptHashType::Type
            && code_hash == &fixed_hash(XUDT_TESTNET_TYPE_CODE_HASH)
    {
        Some(TokenKind::Xudt)
    } else {
        None
    }
}

fn accumulate_token(
    tokens: &mut Vec<TokenAccumulator>,
    kind: TokenKind,
    script: &ckb_jsonrpc_types::Script,
    data: &JsonBytes,
) -> Result<(), IndexerError> {
    let amount_bytes: [u8; 16] = data
        .as_bytes()
        .get(..16)
        .ok_or(IndexerError::MalformedTokenCell)?
        .try_into()
        .expect("16-byte prefix");
    let amount = u128::from_le_bytes(amount_bytes);
    if let Some(existing) = tokens.iter_mut().find(|token| token.type_script == *script) {
        existing.amount = existing
            .amount
            .checked_add(amount)
            .ok_or(IndexerError::TokenOverflow)?;
        existing.live_cells = existing
            .live_cells
            .checked_add(1)
            .ok_or(IndexerError::BalanceCellLimit)?;
    } else {
        tokens.push(TokenAccumulator {
            kind,
            type_script: script.clone(),
            amount,
            live_cells: 1,
        });
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DaoPhase {
    Deposited,
    PreparingWithdrawal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DaoPosition {
    pub out_point: OutPoint,
    pub capacity_shannons: u64,
    pub block_number: u64,
    pub phase: DaoPhase,
    pub deposit_block_number: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DaoPositions {
    pub positions: Vec<DaoPosition>,
    pub indexer_tip: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressHistoryEntry {
    pub tx_hash: H256,
    pub block_number: u64,
    /// Block timestamp in milliseconds since the Unix epoch; 0 when the node
    /// did not return the header.
    #[serde(default)]
    pub timestamp_ms: u64,
    pub input_indices: Vec<u32>,
    pub output_indices: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressHistory {
    pub entries: Vec<AddressHistoryEntry>,
    pub indexer_tip: u64,
    pub indexer_tip_hash: H256,
    /// False means at least one more grouped transaction matched the lock.
    pub complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CapacityDirection {
    Inflow,
    Outflow,
    Neutral,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressHistoryDetail {
    #[serde(flatten)]
    pub entry: AddressHistoryEntry,
    pub input_capacity_shannons: u64,
    pub output_capacity_shannons: u64,
    /// Signed nominal-capacity delta for this exact lock, including change.
    pub net_capacity_delta_shannons: i128,
    pub capacity_direction: CapacityDirection,
    pub transaction_fee_shannons: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AddressHistoryDetails {
    pub entries: Vec<AddressHistoryDetail>,
    pub indexer_tip: u64,
    pub complete: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CellKind {
    Plain,
    Dao,
    Typed,
    Data,
}

fn classify_cell(type_script: Option<&ckb_jsonrpc_types::Script>, data: &JsonBytes) -> CellKind {
    if let Some(script) = type_script {
        if script.code_hash == DAO_TYPE_HASH
            && script.hash_type == ScriptHashType::Type
            && script.args.is_empty()
            && data.len() == 8
        {
            CellKind::Dao
        } else {
            CellKind::Typed
        }
    } else if data.is_empty() {
        CellKind::Plain
    } else {
        CellKind::Data
    }
}

impl IndexerAddressSource {
    pub fn connect(url: &str, network: NetworkType, max_lag: u64) -> Result<Self, IndexerError> {
        let expected_genesis = match network {
            NetworkType::Mainnet => MAINNET_GENESIS,
            NetworkType::Testnet => TESTNET_GENESIS,
            _ => return Err(IndexerError::UnsupportedNetwork),
        };
        let node = CkbRpcClient::new_with_timeout(url, RPC_TIMEOUT)
            .map_err(|_| IndexerError::ClientConfiguration)?;
        let indexer = IndexerRpcClient::new_with_timeout(url, RPC_TIMEOUT)
            .map_err(|_| IndexerError::ClientConfiguration)?;
        let genesis = node
            .get_block_hash(0u64.into())?
            .ok_or(IndexerError::MissingGenesis)?;
        if genesis
            != H256::from_str(expected_genesis.trim_start_matches("0x"))
                .expect("fixed genesis hash")
        {
            return Err(IndexerError::WrongNetwork);
        }
        if node.get_blockchain_info()?.is_initial_block_download {
            return Err(IndexerError::NodeSyncing);
        }
        let indexer_tip = indexer
            .get_indexer_tip()?
            .ok_or(IndexerError::IndexerNotReady)?;
        let initial_indexer_tip = indexer_tip.block_number.value();
        let mut node_tip = node.get_tip_block_number()?.value();
        if initial_indexer_tip > node_tip {
            // A block can arrive between two RPC calls; recheck once.
            node_tip = node.get_tip_block_number()?.value();
            if initial_indexer_tip > node_tip {
                return Err(IndexerError::IndexerAhead);
            }
        }
        let behind_by = node_tip - initial_indexer_tip;
        if behind_by > max_lag {
            return Err(IndexerError::IndexerBehind { behind_by });
        }
        let node_indexed_hash = node
            .get_block_hash(initial_indexer_tip.into())?
            .ok_or(IndexerError::IndexerForkMismatch)?;
        if node_indexed_hash != indexer_tip.block_hash {
            return Err(IndexerError::IndexerForkMismatch);
        }
        Ok(Self {
            node,
            indexer,
            network,
            initial_indexer_tip,
        })
    }

    pub fn initial_indexer_tip(&self) -> u64 {
        self.initial_indexer_tip
    }

    /// Classify all live cells under one exact lock script at a stable indexer tip.
    /// Plain capacity is not a spendable-balance promise: maturity and pending
    /// transactions still need to be checked when building a transfer.
    pub fn address_balance(
        &self,
        address: &str,
        max_cells: u32,
    ) -> Result<AddressBalance, IndexerError> {
        Ok(self.address_inventory(address, max_cells)?.balance)
    }

    /// List deployed sUDT and xUDT balances for one exact lock script.
    /// Each distinct type script is a separate asset. Unknown typed cells are
    /// counted, not interpreted as fungible tokens.
    pub fn address_inventory(
        &self,
        address: &str,
        max_cells: u32,
    ) -> Result<AddressInventory, IndexerError> {
        for attempt in 1..=LIVE_SNAPSHOT_ATTEMPTS {
            match self.address_inventory_once(address, max_cells) {
                Err(IndexerError::BalanceTipChanged) if attempt < LIVE_SNAPSHOT_ATTEMPTS => {}
                result => return result,
            }
        }
        unreachable!("snapshot retry loop always returns on its final attempt")
    }

    fn address_inventory_once(
        &self,
        address: &str,
        max_cells: u32,
    ) -> Result<AddressInventory, IndexerError> {
        if max_cells == 0 {
            return Err(IndexerError::InvalidBalanceLimit);
        }
        let address = Address::from_str(address).map_err(|_| IndexerError::InvalidAddress)?;
        if address.network() != self.network {
            return Err(IndexerError::InvalidAddress);
        }
        let before = self
            .indexer
            .get_indexer_tip()?
            .ok_or(IndexerError::IndexerNotReady)?;
        let script: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(&address).into();
        let mut search = exact_lock_search(script);
        search.with_data = Some(true);
        let mut balance = AddressBalance {
            indexer_tip: before.block_number.value(),
            ..Default::default()
        };
        let mut tokens = Vec::new();
        let mut unrecognized_typed_cells = 0u32;
        let mut cells = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        loop {
            let limit = max_cells
                .saturating_sub(balance.live_cells)
                .saturating_add(1)
                .min(100);
            let page =
                self.indexer
                    .get_cells(search.clone(), Order::Asc, limit.into(), cursor.clone())?;
            pages += 1;
            let short_page = page.objects.len() < limit as usize;
            if page.objects.is_empty() {
                break;
            }
            for cell in page.objects {
                balance.live_cells = balance
                    .live_cells
                    .checked_add(1)
                    .ok_or(IndexerError::BalanceCellLimit)?;
                if balance.live_cells > max_cells {
                    return Err(IndexerError::BalanceCellLimit);
                }
                let data = cell.output_data.ok_or(IndexerError::MissingCellData)?;
                let capacity = cell.output.capacity.value();
                let category = classify_cell(cell.output.type_.as_ref(), &data);
                let mut recognized_token = None;
                if let Some(type_script) = cell.output.type_.as_ref() {
                    if let Some(kind) = token_kind(type_script, self.network) {
                        accumulate_token(&mut tokens, kind, type_script, &data)?;
                        recognized_token = Some(kind);
                    } else if category == CellKind::Typed {
                        unrecognized_typed_cells = unrecognized_typed_cells
                            .checked_add(1)
                            .ok_or(IndexerError::BalanceCellLimit)?;
                    }
                }
                cells.push(CellSummary {
                    out_point: cell.out_point,
                    block_number: cell.block_number.value(),
                    capacity_shannons: capacity,
                    category,
                    type_script: cell.output.type_,
                    data_bytes: data.len(),
                    token_kind: recognized_token,
                    token_amount: recognized_token.map(|_| {
                        let mut amount = [0u8; 16];
                        amount.copy_from_slice(&data.as_bytes()[..16]);
                        u128::from_le_bytes(amount).to_string()
                    }),
                });
                let bucket = match category {
                    CellKind::Plain => &mut balance.plain_shannons,
                    CellKind::Dao => &mut balance.dao_shannons,
                    CellKind::Typed => &mut balance.typed_shannons,
                    CellKind::Data => &mut balance.data_shannons,
                };
                *bucket = bucket
                    .checked_add(capacity)
                    .ok_or(IndexerError::BalanceOverflow)?;
                balance.total_shannons = balance
                    .total_shannons
                    .checked_add(capacity)
                    .ok_or(IndexerError::BalanceOverflow)?;
            }
            if short_page {
                break;
            }
            if cursor.as_ref() == Some(&page.last_cursor) {
                return Err(IndexerError::RepeatedCursor);
            }
            cursor = Some(page.last_cursor);
        }
        let after = self
            .indexer
            .get_indexer_tip()?
            .ok_or(IndexerError::IndexerNotReady)?;
        if (before.block_hash != after.block_hash || before.block_number != after.block_number)
            && (pages != 1
                || self.node.get_block_hash(before.block_number)?.as_ref()
                    != Some(&before.block_hash))
        {
            return Err(IndexerError::BalanceTipChanged);
        }
        Ok(AddressInventory {
            balance,
            tokens: tokens
                .into_iter()
                .map(|token: TokenAccumulator| TokenBalance {
                    kind: token.kind,
                    type_script: token.type_script,
                    amount: token.amount.to_string(),
                    live_cells: token.live_cells,
                })
                .collect(),
            unrecognized_typed_cells,
            cells,
        })
    }

    /// Fetch committed transactions for one exact lock, newest first.
    /// This excludes mempool transactions and does not calculate net amounts.
    pub fn address_history(
        &self,
        address: &str,
        max_entries: u32,
    ) -> Result<AddressHistory, IndexerError> {
        if max_entries == 0 {
            return Err(IndexerError::InvalidHistoryLimit);
        }
        let address = Address::from_str(address).map_err(|_| IndexerError::InvalidAddress)?;
        if address.network() != self.network {
            return Err(IndexerError::InvalidAddress);
        }
        let before = self
            .indexer
            .get_indexer_tip()
            .map_err(|source| IndexerError::HistoryRpc {
                step: "indexer tip",
                source: Box::new(source),
            })?
            .ok_or(IndexerError::IndexerNotReady)?;
        let script: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(&address).into();
        let mut search = exact_lock_search(script);
        search.group_by_transaction = Some(true);
        let end = before
            .block_number
            .value()
            .checked_add(1)
            .ok_or(IndexerError::HistorySnapshotInvalidated)?;
        search.filter = Some(SearchKeyFilter {
            block_range: Some([0u64.into(), end.into()]),
            ..Default::default()
        });
        let mut entries = Vec::new();
        let mut cursor = None;
        let mut complete = true;
        loop {
            let limit = max_entries
                .saturating_sub(entries.len() as u32)
                .saturating_add(1)
                .min(100);
            let page = self
                .indexer
                .get_transactions(search.clone(), Order::Desc, limit.into(), cursor.clone())
                .map_err(|source| IndexerError::HistoryRpc {
                    step: "grouped transactions",
                    source: Box::new(source),
                })?;
            if page.objects.is_empty() {
                break;
            }
            for transaction in page.objects {
                if entries.len() >= max_entries as usize {
                    complete = false;
                    break;
                }
                entries.push(grouped_history_entry(transaction)?);
            }
            if !complete {
                break;
            }
            if cursor.as_ref() == Some(&page.last_cursor) {
                return Err(IndexerError::RepeatedCursor);
            }
            cursor = Some(page.last_cursor);
        }
        let canonical_hash = self
            .node
            .get_block_hash(before.block_number)
            .map_err(|source| IndexerError::HistoryRpc {
                step: "canonical block check",
                source: Box::new(source),
            })?;
        if canonical_hash.as_ref() != Some(&before.block_hash) {
            return Err(IndexerError::HistorySnapshotInvalidated);
        }
        let mut timestamps: HashMap<u64, u64> = HashMap::new();
        for entry in &mut entries {
            if let Some(timestamp) = timestamps.get(&entry.block_number) {
                entry.timestamp_ms = *timestamp;
                continue;
            }
            // The timestamp is cosmetic: a node that cannot serve the header
            // still yields the grouped history with a zero timestamp.
            let timestamp = self
                .node
                .get_header_by_number(entry.block_number.into())
                .ok()
                .flatten()
                .map_or(0, |header| header.inner.timestamp.value());
            timestamps.insert(entry.block_number, timestamp);
            entry.timestamp_ms = timestamp;
        }
        Ok(AddressHistory {
            entries,
            indexer_tip: before.block_number.value(),
            indexer_tip_hash: before.block_hash,
            complete,
        })
    }

    /// Resolve nominal CKB capacity deltas for at most 100 committed
    /// transactions at one exact lock. DAO compensation and token amounts are
    /// not part of the delta; callers should label it as nominal capacity.
    pub fn address_history_details(
        &self,
        address: &str,
        max_entries: u32,
    ) -> Result<AddressHistoryDetails, IndexerError> {
        if max_entries > 100 {
            return Err(IndexerError::DetailedHistoryLimit);
        }
        let history = self.address_history(address, max_entries)?;
        let address = Address::from_str(address).map_err(|_| IndexerError::InvalidAddress)?;
        let lock: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(&address).into();
        let mut cache = HashMap::new();
        let mut entries = Vec::with_capacity(history.entries.len());
        for entry in history.entries {
            let (tx, block_number, fee) =
                self.committed_history_transaction(&mut cache, &entry.tx_hash)?;
            if block_number != entry.block_number {
                return Err(IndexerError::HistoryTransactionMismatch);
            }
            entries.push(history_detail_from_transaction(
                entry,
                &tx,
                &lock,
                fee,
                |previous| {
                    let (parent, _, _) =
                        self.committed_history_transaction(&mut cache, &previous.tx_hash)?;
                    parent
                        .inner
                        .outputs
                        .get(previous.index.value() as usize)
                        .cloned()
                        .ok_or(IndexerError::HistoryIndexOutOfRange)
                },
            )?);
        }
        if self
            .node
            .get_block_hash(history.indexer_tip.into())?
            .as_ref()
            != Some(&history.indexer_tip_hash)
        {
            return Err(IndexerError::HistorySnapshotInvalidated);
        }
        Ok(AddressHistoryDetails {
            entries,
            indexer_tip: history.indexer_tip,
            complete: history.complete,
        })
    }

    fn committed_history_transaction(
        &self,
        cache: &mut HashMap<H256, (TransactionView, u64, Option<u64>)>,
        hash: &H256,
    ) -> Result<(TransactionView, u64, Option<u64>), IndexerError> {
        if let Some(cached) = cache.get(hash) {
            return Ok(cached.clone());
        }
        let response = self
            .node
            .get_transaction(hash.clone())?
            .ok_or(IndexerError::HistoryTransactionMissing)?;
        if response.tx_status.status != Status::Committed {
            return Err(IndexerError::HistoryTransactionMismatch);
        }
        let number = response
            .tx_status
            .block_number
            .ok_or(IndexerError::HistoryTransactionMissing)?
            .value();
        let transaction = response
            .transaction
            .ok_or(IndexerError::HistoryTransactionMissing)?;
        let Either::Left(transaction) = transaction.inner else {
            return Err(IndexerError::HistoryTransactionMissing);
        };
        if &transaction.hash != hash {
            return Err(IndexerError::HistoryTransactionMismatch);
        }
        let resolved = (transaction, number, response.fee.map(|fee| fee.value()));
        cache.insert(hash.clone(), resolved.clone());
        Ok(resolved)
    }

    /// List live Nervos DAO cells under one exact lock script.
    /// Capacity is nominal cell capacity, not claimable value.
    pub fn dao_positions(
        &self,
        address: &str,
        max_cells: u32,
    ) -> Result<DaoPositions, IndexerError> {
        for attempt in 1..=LIVE_SNAPSHOT_ATTEMPTS {
            match self.dao_positions_once(address, max_cells) {
                Err(IndexerError::DaoTipChanged) if attempt < LIVE_SNAPSHOT_ATTEMPTS => {}
                result => return result,
            }
        }
        unreachable!("snapshot retry loop always returns on its final attempt")
    }

    fn dao_positions_once(
        &self,
        address: &str,
        max_cells: u32,
    ) -> Result<DaoPositions, IndexerError> {
        if max_cells == 0 {
            return Err(IndexerError::InvalidDaoLimit);
        }
        let address = Address::from_str(address).map_err(|_| IndexerError::InvalidAddress)?;
        if address.network() != self.network {
            return Err(IndexerError::InvalidAddress);
        }
        let before = self
            .indexer
            .get_indexer_tip()?
            .ok_or(IndexerError::IndexerNotReady)?;
        let lock: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(&address).into();
        let dao_script = ckb_jsonrpc_types::Script {
            code_hash: DAO_TYPE_HASH,
            hash_type: ScriptHashType::Type,
            args: JsonBytes::from_vec(Vec::new()),
        };
        let mut search = exact_lock_search(lock);
        search.filter = Some(SearchKeyFilter {
            script: Some(dao_script.clone()),
            ..Default::default()
        });
        search.with_data = Some(true);
        let mut positions = Vec::new();
        let mut cursor = None;
        let mut pages = 0;
        loop {
            let limit = max_cells
                .saturating_sub(positions.len() as u32)
                .saturating_add(1)
                .min(100);
            let page =
                self.indexer
                    .get_cells(search.clone(), Order::Asc, limit.into(), cursor.clone())?;
            pages += 1;
            let short_page = page.objects.len() < limit as usize;
            if page.objects.is_empty() {
                break;
            }
            for cell in page.objects {
                // Secondary-script filters can use prefix matching; verify
                // the complete DAO type script before displaying a position.
                if cell.output.type_.as_ref() != Some(&dao_script) {
                    continue;
                }
                if positions.len() >= max_cells as usize {
                    return Err(IndexerError::DaoCellLimit);
                }
                let data = cell.output_data.ok_or(IndexerError::MissingCellData)?;
                let (phase, deposit_block_number) = dao_phase(&data)?;
                positions.push(DaoPosition {
                    out_point: cell.out_point,
                    capacity_shannons: cell.output.capacity.value(),
                    block_number: cell.block_number.value(),
                    phase,
                    deposit_block_number,
                });
            }
            if short_page {
                break;
            }
            if cursor.as_ref() == Some(&page.last_cursor) {
                return Err(IndexerError::RepeatedCursor);
            }
            cursor = Some(page.last_cursor);
        }
        let after = self
            .indexer
            .get_indexer_tip()?
            .ok_or(IndexerError::IndexerNotReady)?;
        if (before.block_hash != after.block_hash || before.block_number != after.block_number)
            && (pages != 1
                || self.node.get_block_hash(before.block_number)?.as_ref()
                    != Some(&before.block_hash))
        {
            return Err(IndexerError::DaoTipChanged);
        }
        Ok(DaoPositions {
            positions,
            indexer_tip: before.block_number.value(),
        })
    }
}

fn dao_phase(data: &JsonBytes) -> Result<(DaoPhase, Option<u64>), IndexerError> {
    let bytes: [u8; 8] = data
        .as_bytes()
        .try_into()
        .map_err(|_| IndexerError::MalformedDaoCell)?;
    let deposit_block_number = u64::from_le_bytes(bytes);
    if deposit_block_number == 0 {
        Ok((DaoPhase::Deposited, None))
    } else {
        Ok((DaoPhase::PreparingWithdrawal, Some(deposit_block_number)))
    }
}

fn grouped_history_entry(transaction: Tx) -> Result<AddressHistoryEntry, IndexerError> {
    let Tx::Grouped(transaction) = transaction else {
        return Err(IndexerError::HistoryNotGrouped);
    };
    let mut input_indices = Vec::new();
    let mut output_indices = Vec::new();
    for (kind, index) in transaction.cells {
        match kind {
            CellType::Input => input_indices.push(index.value()),
            CellType::Output => output_indices.push(index.value()),
        }
    }
    Ok(AddressHistoryEntry {
        tx_hash: transaction.tx_hash,
        block_number: transaction.block_number.value(),
        timestamp_ms: 0,
        input_indices,
        output_indices,
    })
}

fn history_detail_from_transaction(
    entry: AddressHistoryEntry,
    transaction: &TransactionView,
    lock: &ckb_jsonrpc_types::Script,
    fee: Option<u64>,
    mut parent_output: impl FnMut(&OutPoint) -> Result<ckb_jsonrpc_types::CellOutput, IndexerError>,
) -> Result<AddressHistoryDetail, IndexerError> {
    let mut inputs = 0u64;
    let mut outputs = 0u64;
    for &index in &entry.input_indices {
        let previous = &transaction
            .inner
            .inputs
            .get(index as usize)
            .ok_or(IndexerError::HistoryIndexOutOfRange)?
            .previous_output;
        let output = parent_output(previous)?;
        if output.lock != *lock {
            return Err(IndexerError::HistoryTransactionMismatch);
        }
        inputs = inputs
            .checked_add(output.capacity.value())
            .ok_or(IndexerError::HistoryCapacityOverflow)?;
    }
    for &index in &entry.output_indices {
        let output = transaction
            .inner
            .outputs
            .get(index as usize)
            .ok_or(IndexerError::HistoryIndexOutOfRange)?;
        if output.lock != *lock {
            return Err(IndexerError::HistoryTransactionMismatch);
        }
        outputs = outputs
            .checked_add(output.capacity.value())
            .ok_or(IndexerError::HistoryCapacityOverflow)?;
    }
    let delta = i128::from(outputs) - i128::from(inputs);
    let capacity_direction = if delta > 0 {
        CapacityDirection::Inflow
    } else if delta < 0 {
        CapacityDirection::Outflow
    } else {
        CapacityDirection::Neutral
    };
    Ok(AddressHistoryDetail {
        entry,
        input_capacity_shannons: inputs,
        output_capacity_shannons: outputs,
        net_capacity_delta_shannons: delta,
        capacity_direction,
        transaction_fee_shannons: fee,
    })
}

impl AddressActivitySource for IndexerAddressSource {
    type Error = IndexerError;

    fn activity(&self, address: &str) -> Result<AddressActivity, Self::Error> {
        let address = Address::from_str(address).map_err(|_| IndexerError::InvalidAddress)?;
        if address.network() != self.network {
            return Err(IndexerError::InvalidAddress);
        }
        let script: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(&address).into();
        let search = exact_lock_search(script);
        let capacity = self
            .indexer
            .get_cells_capacity(search.clone())?
            .map(|result| result.capacity.value())
            .unwrap_or_default();
        // Query history last. If a cell appears and is spent between calls,
        // the later history query still marks this address as used.
        let transactions = self
            .indexer
            .get_transactions(search, Order::Desc, 1u32.into(), None)?;
        Ok(AddressActivity {
            has_history: !transactions.objects.is_empty(),
            live_capacity_shannons: capacity,
        })
    }
}

fn exact_lock_search(script: ckb_jsonrpc_types::Script) -> SearchKey {
    SearchKey {
        script,
        script_type: ScriptType::Lock,
        script_search_mode: Some(SearchMode::Exact),
        filter: None,
        with_data: None,
        group_by_transaction: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;

    #[test]
    #[ignore = "requires a public testnet RPC service"]
    fn public_testnet_read_only_probe() {
        const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let source =
            IndexerAddressSource::connect("https://testnet.ckb.dev", NetworkType::Testnet, 10)
                .unwrap();
        let address =
            crate::derive_neuron_address(PHRASE, crate::Branch::Receiving, 0, NetworkType::Testnet)
                .unwrap();
        source.activity(&address).unwrap();
        source.address_balance(&address, 100).unwrap();
        source.address_history(&address, 100).unwrap();
        source.dao_positions(&address, 100).unwrap();
    }

    #[test]
    fn classifies_plain_dao_typed_and_data_cells() {
        let empty = JsonBytes::from_vec(vec![]);
        let data = JsonBytes::from_vec(vec![1]);
        let dao: ckb_jsonrpc_types::Script = serde_json::from_value(json!({
            "code_hash": DAO_TYPE_HASH,
            "hash_type": "type",
            "args": "0x"
        }))
        .unwrap();
        let other: ckb_jsonrpc_types::Script = serde_json::from_value(json!({
            "code_hash": MAINNET_GENESIS,
            "hash_type": "type",
            "args": "0x"
        }))
        .unwrap();
        assert!(matches!(classify_cell(None, &empty), CellKind::Plain));
        assert!(matches!(classify_cell(None, &data), CellKind::Data));
        assert!(matches!(
            classify_cell(Some(&other), &empty),
            CellKind::Typed
        ));
        assert!(matches!(
            classify_cell(Some(&dao), &JsonBytes::from_vec(vec![0; 8])),
            CellKind::Dao
        ));
        assert!(matches!(classify_cell(Some(&dao), &empty), CellKind::Typed));
    }

    fn token_script(code_hash: &str, hash_type: &str, owner: u8) -> ckb_jsonrpc_types::Script {
        serde_json::from_value(json!({
            "code_hash": format!("0x{code_hash}"),
            "hash_type": hash_type,
            "args": format!("0x{}", hex::encode([owner; 32])),
        }))
        .unwrap()
    }

    #[test]
    fn recognizes_only_pinned_token_deployments() {
        let mainnet_sudt = token_script(SUDT_MAINNET_CODE_HASH, "type", 1);
        let testnet_sudt = token_script(SUDT_TESTNET_CODE_HASH, "type", 1);
        let xudt = token_script(XUDT_DATA1_CODE_HASH, "data1", 2);
        let testnet_xudt_type = token_script(XUDT_TESTNET_TYPE_CODE_HASH, "type", 2);
        assert_eq!(
            token_kind(&mainnet_sudt, NetworkType::Mainnet),
            Some(TokenKind::Sudt)
        );
        assert_eq!(token_kind(&mainnet_sudt, NetworkType::Testnet), None);
        assert_eq!(
            token_kind(&testnet_sudt, NetworkType::Testnet),
            Some(TokenKind::Sudt)
        );
        assert_eq!(
            token_kind(&xudt, NetworkType::Mainnet),
            Some(TokenKind::Xudt)
        );
        assert_eq!(
            token_kind(&testnet_xudt_type, NetworkType::Testnet),
            Some(TokenKind::Xudt)
        );
        assert_eq!(token_kind(&testnet_xudt_type, NetworkType::Mainnet), None);
        let mut short_args = xudt.clone();
        short_args.args = JsonBytes::from_vec(vec![0; 31]);
        assert_eq!(token_kind(&short_args, NetworkType::Mainnet), None);
    }

    #[test]
    fn token_amounts_group_by_exact_type_script_without_losing_precision() {
        let first = token_script(SUDT_MAINNET_CODE_HASH, "type", 1);
        let second = token_script(SUDT_MAINNET_CODE_HASH, "type", 2);
        let mut tokens = Vec::new();
        accumulate_token(
            &mut tokens,
            TokenKind::Sudt,
            &first,
            &JsonBytes::from_vec((u64::MAX as u128 + 1).to_le_bytes().to_vec()),
        )
        .unwrap();
        accumulate_token(
            &mut tokens,
            TokenKind::Sudt,
            &first,
            &JsonBytes::from_vec(5u128.to_le_bytes().to_vec()),
        )
        .unwrap();
        accumulate_token(
            &mut tokens,
            TokenKind::Sudt,
            &second,
            &JsonBytes::from_vec(7u128.to_le_bytes().to_vec()),
        )
        .unwrap();
        assert_eq!(tokens.len(), 2);
        assert_eq!(tokens[0].amount.to_string(), "18446744073709551621");
        assert_eq!(tokens[0].live_cells, 2);
        assert_eq!(tokens[1].amount, 7);
        assert!(matches!(
            accumulate_token(
                &mut tokens,
                TokenKind::Sudt,
                &first,
                &JsonBytes::from_vec(vec![0; 15])
            ),
            Err(IndexerError::MalformedTokenCell)
        ));
        assert!(matches!(
            accumulate_token(
                &mut tokens,
                TokenKind::Sudt,
                &first,
                &JsonBytes::from_vec(u128::MAX.to_le_bytes().to_vec())
            ),
            Err(IndexerError::TokenOverflow)
        ));
    }

    #[test]
    fn inventory_rpc_reports_token_and_cell_details_at_one_tip() {
        let address = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
        let lock: ckb_jsonrpc_types::Script =
            ckb_types::packed::Script::from(&Address::from_str(address).unwrap()).into();
        let token = token_script(SUDT_MAINNET_CODE_HASH, "type", 7);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            for _ in 0..8 {
                let (mut stream, _) = listener.accept().unwrap();
                let request = {
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let mut length = 0;
                    loop {
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(value) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            length = value.trim().parse::<usize>().unwrap();
                        }
                    }
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    serde_json::from_slice::<serde_json::Value>(&body).unwrap()
                };
                let result = match request["method"].as_str().unwrap() {
                    "get_block_hash" => json!(MAINNET_GENESIS),
                    "get_blockchain_info" => json!({
                        "chain": "ckb", "median_time": "0x0", "epoch": "0x0",
                        "difficulty": "0x0", "is_initial_block_download": false, "alerts": []
                    }),
                    "get_tip_block_number" => json!("0xa"),
                    "get_indexer_tip" => json!({
                        "block_hash": MAINNET_GENESIS, "block_number": "0xa"
                    }),
                    "get_cells" => {
                        assert_eq!(request["params"][0]["script_search_mode"], "exact");
                        assert_eq!(request["params"][0]["with_data"], true);
                        json!({
                            "objects": [
                                {
                                    "output": {"capacity": "0x174876e800", "lock": lock, "type": null},
                                    "output_data": "0x", "out_point": {"tx_hash": MAINNET_GENESIS, "index": "0x0"},
                                    "block_number": "0x9", "tx_index": "0x0"
                                },
                                {
                                    "output": {"capacity": "0x2540be400", "lock": lock, "type": token},
                                    "output_data": format!("0x{}", hex::encode(42u128.to_le_bytes())),
                                    "out_point": {"tx_hash": MAINNET_GENESIS, "index": "0x1"},
                                    "block_number": "0xa", "tx_index": "0x0"
                                }
                            ], "last_cursor": "0x01"
                        })
                    }
                    other => panic!("unexpected method: {other}"),
                };
                let response =
                    json!({"jsonrpc":"2.0", "id":request["id"], "result":result}).to_string();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
            }
        });
        let source = IndexerAddressSource::connect(&url, NetworkType::Mainnet, 0).unwrap();
        let inventory = source.address_inventory(address, 100).unwrap();
        assert_eq!(inventory.balance.live_cells, 2);
        assert_eq!(inventory.tokens.len(), 1);
        assert_eq!(inventory.tokens[0].amount, "42");
        assert_eq!(inventory.cells.len(), 2);
        assert_eq!(inventory.cells[0].category, CellKind::Plain);
        assert_eq!(inventory.cells[1].token_amount.as_deref(), Some("42"));
        assert_eq!(inventory.cells[1].data_bytes, 16);
        server.join().unwrap();
    }

    #[test]
    fn search_matches_only_the_exact_lock() {
        let script: ckb_jsonrpc_types::Script = serde_json::from_value(json!({
            "code_hash": MAINNET_GENESIS,
            "hash_type": "type",
            "args": "0x1234"
        }))
        .unwrap();
        let search = serde_json::to_value(exact_lock_search(script)).unwrap();
        assert_eq!(search["script_type"], "lock");
        assert_eq!(search["script_search_mode"], "exact");
        assert_eq!(search["script"]["args"], "0x1234");
    }

    #[test]
    fn grouped_history_preserves_inputs_and_outputs() {
        let grouped: Tx = serde_json::from_value(json!({
            "tx_hash": MAINNET_GENESIS,
            "block_number": "0xa",
            "tx_index": "0x1",
            "cells": [["input", "0x2"], ["output", "0x3"], ["output", "0x4"]]
        }))
        .unwrap();
        assert_eq!(
            grouped_history_entry(grouped).unwrap(),
            AddressHistoryEntry {
                tx_hash: H256::from_str(MAINNET_GENESIS.trim_start_matches("0x")).unwrap(),
                block_number: 10,
                timestamp_ms: 0,
                input_indices: vec![2],
                output_indices: vec![3, 4],
            }
        );
        let ungrouped: Tx = serde_json::from_value(json!({
            "tx_hash": MAINNET_GENESIS,
            "block_number": "0xa",
            "tx_index": "0x1",
            "io_index": "0x2",
            "io_type": "input"
        }))
        .unwrap();
        assert!(matches!(
            grouped_history_entry(ungrouped),
            Err(IndexerError::HistoryNotGrouped)
        ));
    }

    #[test]
    fn detailed_history_counts_change_and_rejects_mismatched_inputs() {
        use ckb_types::prelude::*;

        let address = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
        let lock: ckb_jsonrpc_types::Script =
            ckb_types::packed::Script::from(&Address::from_str(address).unwrap()).into();
        let out_point = ckb_types::packed::OutPoint::new_builder()
            .tx_hash(ckb_types::packed::Byte32::zero())
            .index(0u32)
            .build();
        let output = ckb_types::packed::CellOutput::new_builder()
            .capacity(39u64)
            .lock(ckb_types::packed::Script::from(
                &Address::from_str(address).unwrap(),
            ))
            .build();
        let tx = ckb_types::core::TransactionBuilder::default()
            .input(ckb_types::packed::CellInput::new(out_point, 0))
            .output(output)
            .output_data(ckb_types::bytes::Bytes::new().pack())
            .build();
        let tx = TransactionView::from(tx);
        let entry = AddressHistoryEntry {
            tx_hash: tx.hash.clone(),
            block_number: 1,
            timestamp_ms: 0,
            input_indices: vec![0],
            output_indices: vec![0],
        };
        let previous = ckb_jsonrpc_types::CellOutput {
            capacity: 100u64.into(),
            lock: lock.clone(),
            type_: None,
        };
        let detail = history_detail_from_transaction(entry.clone(), &tx, &lock, None, |_| {
            Ok(previous.clone())
        })
        .unwrap();
        assert_eq!(detail.net_capacity_delta_shannons, -61);
        assert_eq!(detail.capacity_direction, CapacityDirection::Outflow);
        assert!(matches!(
            history_detail_from_transaction(
                AddressHistoryEntry {
                    input_indices: vec![1],
                    ..entry.clone()
                },
                &tx,
                &lock,
                None,
                |_| Ok(previous.clone()),
            ),
            Err(IndexerError::HistoryIndexOutOfRange)
        ));
        let mut wrong = previous;
        wrong.lock.args = JsonBytes::from_vec(vec![1; 20]);
        assert!(matches!(
            history_detail_from_transaction(entry, &tx, &lock, None, |_| Ok(wrong.clone())),
            Err(IndexerError::HistoryTransactionMismatch)
        ));
    }

    #[test]
    fn dao_phase_data_matches_rfc() {
        assert_eq!(
            dao_phase(&JsonBytes::from_vec([0u8; 8].to_vec())).unwrap(),
            (DaoPhase::Deposited, None)
        );
        assert_eq!(
            dao_phase(&JsonBytes::from_vec(42u64.to_le_bytes().to_vec())).unwrap(),
            (DaoPhase::PreparingWithdrawal, Some(42))
        );
        assert!(matches!(
            dao_phase(&JsonBytes::from_vec(vec![0; 7])),
            Err(IndexerError::MalformedDaoCell)
        ));
    }

    #[test]
    fn rpc_adapter_checks_network_and_queries_exact_address_activity() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let captured = Arc::clone(&requests);
        let server = thread::spawn(move || {
            for _ in 0..10 {
                let (mut stream, _) = listener.accept().unwrap();
                let request = {
                    let mut reader = BufReader::new(&mut stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    let mut content_length = 0;
                    loop {
                        line.clear();
                        reader.read_line(&mut line).unwrap();
                        if line == "\r\n" {
                            break;
                        }
                        if let Some(value) =
                            line.to_ascii_lowercase().strip_prefix("content-length:")
                        {
                            content_length = value.trim().parse::<usize>().unwrap();
                        }
                    }
                    let mut body = vec![0; content_length];
                    reader.read_exact(&mut body).unwrap();
                    serde_json::from_slice::<serde_json::Value>(&body).unwrap()
                };
                let request_index = captured.lock().unwrap().len();
                let result = match request["method"].as_str().unwrap() {
                    "get_block_hash" => json!(MAINNET_GENESIS),
                    "get_blockchain_info" => json!({
                        "chain": "ckb",
                        "median_time": "0x0",
                        "epoch": "0x0",
                        "difficulty": "0x0",
                        "is_initial_block_download": false,
                        "alerts": []
                    }),
                    "get_tip_block_number" => json!("0xa"),
                    "get_indexer_tip" => json!({
                        "block_hash": MAINNET_GENESIS,
                        "block_number": "0xa"
                    }),
                    "get_transactions" if request_index == 8 => json!({
                        "objects": [
                            {"tx_hash": MAINNET_GENESIS, "block_number": "0x9", "tx_index": "0x0", "cells": [["output", "0x0"]]},
                            {"tx_hash": TESTNET_GENESIS, "block_number": "0x8", "tx_index": "0x0", "cells": [["input", "0x0"]]}
                        ],
                        "last_cursor": "0x01"
                    }),
                    "get_transactions" => json!({"objects": [], "last_cursor": "0x"}),
                    "get_cells_capacity" => json!({
                        "capacity": "0x64",
                        "block_hash": MAINNET_GENESIS,
                        "block_number": "0xa"
                    }),
                    other => panic!("unexpected method: {other}"),
                };
                let response =
                    json!({"jsonrpc": "2.0", "id": request["id"], "result": result}).to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    response.len(),
                    response
                )
                .unwrap();
                captured.lock().unwrap().push(request);
            }
        });
        let source = IndexerAddressSource::connect(&url, NetworkType::Mainnet, 0).unwrap();
        assert_eq!(source.initial_indexer_tip(), 10);
        let address = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
        assert_eq!(
            source.activity(address).unwrap(),
            AddressActivity {
                has_history: false,
                live_capacity_shannons: 100,
            }
        );
        let history = source.address_history(address, 1).unwrap();
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].block_number, 9);
        assert_eq!(history.entries[0].output_indices, vec![0]);
        assert!(!history.complete);
        assert_eq!(history.indexer_tip, 10);
        server.join().unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(requests[0]["params"][0], "0x0");
        assert_eq!(requests[5]["method"], "get_cells_capacity");
        assert_eq!(requests[6]["method"], "get_transactions");
        for request in requests.iter().filter(|request| {
            matches!(
                request["method"].as_str(),
                Some("get_transactions" | "get_cells_capacity")
            )
        }) {
            assert_eq!(request["params"][0]["script_type"], "lock");
            assert_eq!(request["params"][0]["script_search_mode"], "exact");
            assert_eq!(
                request["params"][0]["script"]["args"],
                "0x196f6c1f21f7dbf0df814539b840059facbafc24"
            );
        }
        assert_eq!(requests[8]["params"][0]["group_by_transaction"], true);
        assert_eq!(
            requests[8]["params"][0]["filter"]["block_range"],
            json!(["0x0", "0xb"])
        );
    }
}
