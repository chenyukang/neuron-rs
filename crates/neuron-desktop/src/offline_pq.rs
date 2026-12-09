use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::types::NetworkType;
use neuron_core::{
    AccountDescriptor, DescriptorNetwork, IndexerAddressSource, OfflinePostQuantumPackage,
    OfflinePostQuantumReview, PostQuantumKey, TransferRequest, create_offline_post_quantum_package,
    prepare_post_quantum_transfer_excluding,
};
use neuron_journal::{CellProtection, Journal, Submission};
use std::path::Path;
use std::time::Duration;

use crate::offline_plan::write_package_exclusive;
use crate::offline_sign::read_bounded_json;

pub fn create_post_quantum_plan(
    descriptor: &AccountDescriptor,
    node_url: &str,
    receiver: &str,
    amount_shannons: u64,
    fee_rate: u64,
    output: &Path,
) -> Result<OfflinePostQuantumReview, String> {
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Post-quantum transfers are limited to testnet".into());
    }
    if !output.is_absolute() {
        return Err("Choose an absolute package file path".into());
    }
    let sender = descriptor
        .post_quantum_address()
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints("testnet")?;
    let prepared = prepare_post_quantum_transfer_excluding(
        &TransferRequest {
            node_url,
            network: NetworkType::Testnet,
            sender: &sender,
            receiver,
            amount_shannons,
            fee_rate,
            max_fee_shannons: 100_000_000,
        },
        &excluded,
    )
    .map_err(|error| error.to_string())?;
    let package = create_offline_post_quantum_package(
        &prepared,
        DescriptorNetwork::Testnet,
        &sender,
        receiver,
        amount_shannons,
        node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_package_exclusive(output, &package)?;
    Ok(review)
}

pub fn read_post_quantum_package(
    path: &Path,
    signed: bool,
) -> Result<(OfflinePostQuantumPackage, OfflinePostQuantumReview), String> {
    let package: OfflinePostQuantumPackage = read_bounded_json(path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    if review.signed != signed {
        return Err(if signed {
            "Post-quantum package is not signed"
        } else {
            "Post-quantum package is already signed"
        }
        .into());
    }
    Ok((package, review))
}

pub fn sign_post_quantum_package(
    package: &OfflinePostQuantumPackage,
    vault: &Path,
    password: &str,
    output: &Path,
) -> Result<String, String> {
    let review = package.review().map_err(|error| error.to_string())?;
    if review.signed {
        return Err("Post-quantum package is already signed".into());
    }
    let secret = neuron_vault::unlock_post_quantum_key(vault, password)
        .map_err(|error| error.to_string())?;
    let key = PostQuantumKey::from_secret_bytes(&secret).map_err(|error| error.to_string())?;
    let signer_address = key
        .descriptor(DescriptorNetwork::Testnet)
        .and_then(|descriptor| descriptor.post_quantum_address().map_err(Into::into))
        .map_err(|error: neuron_core::PostQuantumError| error.to_string())?;
    if signer_address != review.sender {
        return Err("Post-quantum vault does not match the reviewed sender".into());
    }
    let signed = package.sign(&key).map_err(|error| error.to_string())?;
    let signed_review = signed.review().map_err(|error| error.to_string())?;
    if !signed_review.signed || signed_review.transaction_hash != review.transaction_hash {
        return Err("Signed post-quantum transaction differs from the reviewed package".into());
    }
    write_package_exclusive(output, &signed)?;
    Ok(format!("{:#x}", signed_review.transaction_hash))
}

pub fn submit_post_quantum_package(
    package: &OfflinePostQuantumPackage,
    node_url: &str,
) -> Result<String, String> {
    let review = package.review().map_err(|error| error.to_string())?;
    if !review.signed {
        return Err("Post-quantum package is not signed".into());
    }
    let signed = package
        .signed_transaction()
        .map_err(|error| error.to_string())?;
    CellProtection::open_local()?.ensure_unprotected("testnet", &signed)?;
    if signed.hash != review.transaction_hash {
        return Err("Signed transaction hash differs from the reviewed package".into());
    }
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(30))
        .map_err(|error| error.to_string())?;
    node.estimate_cycles(signed.inner.clone())
        .map_err(|error| format!("Post-quantum script validation failed: {error}"))?;
    let journal = Journal::open_local()?;
    journal.record_submission("testnet", signed.hash.clone())?;
    let returned_hash = node
        .send_transaction(signed.inner, None)
        .map_err(|error| {
            format!("Submission result is uncertain for {:#x}; check the journal and node before retrying: {error}", signed.hash)
        })?;
    if returned_hash != signed.hash {
        return Err(format!(
            "Node returned a different hash; check {:#x} and {returned_hash:#x} before retrying",
            signed.hash
        ));
    }
    journal.update_submission(&signed.hash, Submission::Accepted)?;
    Ok(format!("{returned_hash:#x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNSIGNED: &[u8] = include_bytes!("../tests/fixtures/testnet-pq-unsigned.json");
    const SIGNED: &[u8] = include_bytes!("../tests/fixtures/testnet-pq-signed.json");

    #[test]
    fn offline_post_quantum_files_keep_signed_state_and_parent_checks() {
        let temp = tempfile::tempdir().unwrap();
        let unsigned_path = temp.path().join("unsigned.json");
        let signed_path = temp.path().join("signed.json");
        std::fs::write(&unsigned_path, UNSIGNED).unwrap();
        std::fs::write(&signed_path, SIGNED).unwrap();
        let (_, unsigned_review) = read_post_quantum_package(&unsigned_path, false).unwrap();
        let (_, signed_review) = read_post_quantum_package(&signed_path, true).unwrap();
        assert_eq!(
            unsigned_review.transaction_hash,
            signed_review.transaction_hash
        );
        assert!(!unsigned_review.signed);
        assert!(signed_review.signed);
        assert!(read_post_quantum_package(&unsigned_path, true).is_err());
        assert!(read_post_quantum_package(&signed_path, false).is_err());

        let mut altered: serde_json::Value = serde_json::from_slice(UNSIGNED).unwrap();
        altered["parents"][0]["outputs"][0]["capacity"] = serde_json::json!("0x1");
        let altered_path = temp.path().join("altered.json");
        std::fs::write(&altered_path, serde_json::to_vec(&altered).unwrap()).unwrap();
        assert!(read_post_quantum_package(&altered_path, false).is_err());
    }

    #[test]
    fn different_post_quantum_vault_cannot_sign_reviewed_sender() {
        let temp = tempfile::tempdir().unwrap();
        let package: OfflinePostQuantumPackage = serde_json::from_slice(UNSIGNED).unwrap();
        let key = PostQuantumKey::generate().unwrap();
        let vault = temp.path().join("different-key.json");
        neuron_vault::create_post_quantum_key(&vault, &key.secret_bytes(), "long test password")
            .unwrap();
        let output = temp.path().join("signed.json");
        assert!(
            sign_post_quantum_package(&package, &vault, "long test password", &output)
                .unwrap_err()
                .contains("does not match")
        );
        assert!(!output.exists());
    }
}
