//! Read-only progress for the configured CKB node.
//!
//! This rewrite does not bundle a node or a light client, so the only sync
//! state available is the one the configured full node reports about itself:
//! `get_sync_state` gives the best known block and whether the node is in
//! initial block download, and the indexer reports how far its own tip has
//! advanced. The percentage mirrors CKB's own guidance: `tip / best known`.

use ckb_sdk::rpc::{CkbRpcClient, IndexerRpcClient, RpcError};
use ckb_sdk::types::NetworkType;
use ckb_types::H256;
use serde::Serialize;
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

const RPC_TIMEOUT: Duration = Duration::from_secs(15);
const MAINNET_GENESIS: &str = "0x92b197aa1fba0f63633922c61c92375c9c074a93e85963554f5499fe1450d0e5";
const TESTNET_GENESIS: &str = "0x10639e0895502b5688a6be8cf69460d76541bfa4821629d86d62ba0aae3f9606";

#[derive(Debug, Error)]
pub enum SyncError {
    #[error("The selected network has no pinned genesis hash")]
    UnsupportedNetwork,
    #[error("The node reports a different genesis hash; check the RPC URL and network")]
    WrongNetwork,
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("The node has no genesis block")]
    MissingGenesis,
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] RpcError),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncProgress {
    /// Node tip block number.
    pub tip_number: u64,
    /// Best block number the node has observed from its peers.
    pub best_known_block_number: u64,
    /// Node indexer tip, when the node serves the built-in indexer.
    pub indexer_tip: Option<u64>,
    /// Whether the node is still in initial block download.
    pub ibd: bool,
    /// `tip / best known`, capped at 99 until the tip actually reaches it.
    pub percent: u8,
    /// `best known - tip`.
    pub blocks_behind: u64,
    /// `tip - indexer tip`, when the indexer is behind the node.
    pub indexer_lag: Option<u64>,
    /// True when the node left IBD and its tip reached the best known block.
    pub synced: bool,
}

/// Percentage of the chain the node has downloaded, following the CKB
/// reference: `get_sync_state` returns B and `get_tip_block_number` returns T,
/// so the node has synchronized T/B blocks.
pub fn sync_percent(tip_number: u64, best_known_block_number: u64) -> u8 {
    let target = tip_number.max(best_known_block_number);
    if target == 0 {
        return 100;
    }
    let percent = tip_number.saturating_mul(100) / target;
    percent.min(100) as u8
}

pub fn node_sync_progress(node_url: &str, network: NetworkType) -> Result<SyncProgress, SyncError> {
    let expected_genesis = match network {
        NetworkType::Mainnet => MAINNET_GENESIS,
        NetworkType::Testnet => TESTNET_GENESIS,
        _ => return Err(SyncError::UnsupportedNetwork),
    };
    let node = CkbRpcClient::new_with_timeout(node_url, RPC_TIMEOUT)
        .map_err(|_| SyncError::ClientConfiguration)?;
    let genesis = node
        .get_block_hash(0u64.into())?
        .ok_or(SyncError::MissingGenesis)?;
    if genesis != H256::from_str(expected_genesis.trim_start_matches("0x")).expect("fixed genesis")
    {
        return Err(SyncError::WrongNetwork);
    }
    let state = node.sync_state()?;
    let tip_number = node.get_tip_block_number()?.value();
    let best_known_block_number = state.best_known_block_number.value();
    let ibd = state.ibd;
    let blocks_behind = best_known_block_number.saturating_sub(tip_number);
    let percent = if ibd {
        sync_percent(tip_number, best_known_block_number).min(99)
    } else {
        sync_percent(tip_number, best_known_block_number)
    };
    let indexer_tip = IndexerRpcClient::new_with_timeout(node_url, RPC_TIMEOUT)
        .ok()
        .and_then(|indexer| indexer.get_indexer_tip().ok().flatten())
        .map(|tip| tip.block_number.value());
    let indexer_lag = indexer_tip.map(|indexer| tip_number.saturating_sub(indexer));
    Ok(SyncProgress {
        tip_number,
        best_known_block_number,
        indexer_tip,
        ibd,
        percent,
        blocks_behind,
        indexer_lag,
        synced: !ibd && tip_number.saturating_add(1) >= best_known_block_number,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_follows_tip_over_best_known() {
        assert_eq!(sync_percent(0, 0), 100);
        assert_eq!(sync_percent(50, 100), 50);
        assert_eq!(sync_percent(99, 100), 99);
        assert_eq!(sync_percent(100, 100), 100);
        assert_eq!(sync_percent(120, 100), 100);
        assert_eq!(sync_percent(1, 0), 100);
    }
}
