use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::types::NetworkType;
use neuron_core::{IndexerAddressSource, OfflinePlainReview, OfflineSignedPlainTransfer};
use neuron_journal::{CellProtection, Journal, Submission};
use std::path::Path;
use std::time::Duration;

use crate::offline_sign::read_bounded_json;

pub fn read_signed_package(
    path: &Path,
) -> Result<(OfflineSignedPlainTransfer, OfflinePlainReview), String> {
    let signed: OfflineSignedPlainTransfer = read_bounded_json(path)?;
    let review = signed.review().map_err(|error| error.to_string())?;
    CellProtection::open_local()?.ensure_unprotected("testnet", &signed.signed_transaction)?;
    Ok((signed, review))
}

pub fn submit_signed_package(
    signed: &OfflineSignedPlainTransfer,
    node_url: &str,
) -> Result<String, String> {
    let review = signed.review().map_err(|error| error.to_string())?;
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(30))
        .map_err(|error| error.to_string())?;
    node.estimate_cycles(signed.signed_transaction.inner.clone())
        .map_err(|error| format!("Signed transaction failed script validation: {error}"))?;
    let expected_hash = signed.signed_transaction.hash.clone();
    if expected_hash != review.transaction_hash {
        return Err("Signed transaction hash differs from the reviewed package".into());
    }
    let journal = Journal::open_local()?;
    journal.record_submission("testnet", expected_hash.clone())?;
    let returned_hash = node
        .send_transaction(signed.signed_transaction.inner.clone(), None)
        .map_err(|error| {
            format!("Submission result is uncertain for {expected_hash:#x}; check the transaction journal and node before retrying: {error}")
        })?;
    if returned_hash != expected_hash {
        return Err(format!(
            "Node returned a different hash; check {expected_hash:#x} and {returned_hash:#x} before retrying"
        ));
    }
    journal.update_submission(&expected_hash, Submission::Accepted)?;
    Ok(format!("{returned_hash:#x}"))
}
