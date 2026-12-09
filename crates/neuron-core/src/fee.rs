//! Read-only fee-rate context from a synced CKB full node.

use crate::{IndexerAddressSource, IndexerError};
use ckb_sdk::rpc::{CkbRpcClient, RpcError};
use ckb_sdk::types::NetworkType;
use serde::Serialize;
use std::time::Duration;
use thiserror::Error;

const FALLBACK_RATE: u64 = 1_000;
const MAX_DISPLAY_RATE: u64 = 100_000_000;

#[derive(Debug, Error)]
pub enum FeeQuoteError {
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("Could not read CKB transaction-pool fee information: {0}")]
    Rpc(#[from] RpcError),
    #[error("Node fee rate exceeds the wallet's supported preview range")]
    RateTooHigh,
}

#[derive(Debug, Clone, Serialize)]
pub struct FeeQuote {
    pub pool_tip: u64,
    pub node_minimum_shannons_per_kilo: u64,
    pub recent_median_shannons_per_kilo: Option<u64>,
    pub baseline_shannons_per_kilo: u64,
    pub historical_window_blocks: u8,
}

pub fn fee_quote(node_url: &str, network: NetworkType) -> Result<FeeQuote, FeeQuoteError> {
    IndexerAddressSource::connect(node_url, network, 10)?;
    let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(15))
        .map_err(|_| FeeQuoteError::ClientConfiguration)?;
    let pool = node.tx_pool_info()?;
    let minimum = pool.min_fee_rate.value();
    let median = node
        .get_fee_rate_statistics(None)
        .ok()
        .flatten()
        .map(|item| item.median.value());
    let baseline = [Some(FALLBACK_RATE), Some(minimum), median]
        .into_iter()
        .flatten()
        .max()
        .expect("fallback fee rate");
    if baseline > MAX_DISPLAY_RATE {
        return Err(FeeQuoteError::RateTooHigh);
    }
    Ok(FeeQuote {
        pool_tip: pool.tip_number.value(),
        node_minimum_shannons_per_kilo: minimum,
        recent_median_shannons_per_kilo: median,
        baseline_shannons_per_kilo: baseline,
        historical_window_blocks: 21,
    })
}
