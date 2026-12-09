//! Read-only transaction state from a connected, network-checked CKB node.

use crate::{IndexerAddressSource, IndexerError};
use ckb_jsonrpc_types::{Status, TransactionWithStatusResponse};
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::types::NetworkType;
use ckb_types::H256;
use serde::Serialize;
use std::time::Duration;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TransactionStatusReport {
    pub tx_hash: H256,
    pub status: Status,
    pub block_number: Option<u64>,
    pub block_hash: Option<H256>,
    pub fee_shannons: Option<u64>,
    pub rejection_reason: Option<String>,
}

#[derive(Debug, Error)]
pub enum TransactionStatusError {
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
    #[error("Committed transaction status is missing its block reference")]
    MissingBlockReference,
    #[error("Transaction commitment changed during the lookup; retry")]
    ReorgDuringLookup,
}

/// Query a single hash. `Unknown` means this node cannot currently find it;
/// it does not prove a previously submitted transaction was never accepted.
pub fn transaction_status(
    node_url: &str,
    network: NetworkType,
    tx_hash: H256,
) -> Result<TransactionStatusReport, TransactionStatusError> {
    TransactionStatusSource::connect(node_url, network)?.status(tx_hash)
}

/// Reuse one checked node connection when reconciling a batch of local hashes.
pub struct TransactionStatusSource {
    node: CkbRpcClient,
}

impl TransactionStatusSource {
    pub fn connect(node_url: &str, network: NetworkType) -> Result<Self, TransactionStatusError> {
        IndexerAddressSource::connect(node_url, network, 10)?;
        let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(15))
            .map_err(|_| TransactionStatusError::ClientConfiguration)?;
        Ok(Self { node })
    }

    pub fn status(&self, tx_hash: H256) -> Result<TransactionStatusReport, TransactionStatusError> {
        let response = self.node.get_transaction(tx_hash.clone())?;
        let report = status_report(tx_hash, response)?;
        if report.status == Status::Committed {
            let number = report
                .block_number
                .ok_or(TransactionStatusError::MissingBlockReference)?;
            let hash = report
                .block_hash
                .as_ref()
                .ok_or(TransactionStatusError::MissingBlockReference)?;
            if self.node.get_block_hash(number.into())?.as_ref() != Some(hash) {
                return Err(TransactionStatusError::ReorgDuringLookup);
            }
        }
        Ok(report)
    }
}

fn status_report(
    tx_hash: H256,
    response: Option<TransactionWithStatusResponse>,
) -> Result<TransactionStatusReport, TransactionStatusError> {
    let Some(response) = response else {
        return Ok(TransactionStatusReport {
            tx_hash,
            status: Status::Unknown,
            block_number: None,
            block_hash: None,
            fee_shannons: None,
            rejection_reason: None,
        });
    };
    let status = response.tx_status;
    if status.status == Status::Committed
        && (status.block_number.is_none() || status.block_hash.is_none())
    {
        return Err(TransactionStatusError::MissingBlockReference);
    }
    Ok(TransactionStatusReport {
        tx_hash,
        status: status.status,
        block_number: status.block_number.map(|number| number.value()),
        block_hash: status.block_hash,
        fee_shannons: response.fee.map(|fee| fee.value()),
        rejection_reason: status.reason,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::str::FromStr;

    const HASH: &str = "0x92b197aa1fba0f63633922c61c92375c9c074a93e85963554f5499fe1450d0e5";

    fn hash() -> H256 {
        H256::from_str(HASH.trim_start_matches("0x")).unwrap()
    }

    #[test]
    fn missing_transaction_is_unknown_and_never_claimed_failed() {
        let report = status_report(hash(), None).unwrap();
        assert_eq!(report.status, Status::Unknown);
        assert_eq!(report.rejection_reason, None);
    }

    #[test]
    fn committed_status_requires_a_block_reference() {
        let malformed: TransactionWithStatusResponse = serde_json::from_value(json!({
            "transaction": null,
            "tx_status": {"status": "committed", "block_number": "0x1", "block_hash": null, "tx_index": "0x0", "reason": null}
        })).unwrap();
        assert!(matches!(
            status_report(hash(), Some(malformed)),
            Err(TransactionStatusError::MissingBlockReference)
        ));
        let committed: TransactionWithStatusResponse = serde_json::from_value(json!({
            "transaction": null,
            "fee": "0x64",
            "tx_status": {"status": "committed", "block_number": "0x1", "block_hash": HASH, "tx_index": "0x0", "reason": null}
        })).unwrap();
        let report = status_report(hash(), Some(committed)).unwrap();
        assert_eq!(report.block_number, Some(1));
        assert_eq!(report.fee_shannons, Some(100));
    }

    #[test]
    fn rejection_reason_is_preserved() {
        let rejected: TransactionWithStatusResponse = serde_json::from_value(json!({
            "transaction": null,
            "tx_status": {"status": "rejected", "block_number": null, "block_hash": null, "tx_index": null, "reason": "fee too low"}
        })).unwrap();
        let report = status_report(hash(), Some(rejected)).unwrap();
        assert_eq!(report.status, Status::Rejected);
        assert_eq!(report.rejection_reason.as_deref(), Some("fee too low"));
    }
}
