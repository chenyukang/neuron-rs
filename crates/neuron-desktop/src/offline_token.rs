use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::types::NetworkType;
use neuron_core::{
    AccountDescriptor, Branch, DescriptorNetwork, IndexerAddressSource, OfflineSignedTokenTransfer,
    OfflineTokenReview, OfflineTokenStandard, OfflineTokenTransferPackage, XudtTransferRequest,
    create_offline_token_package, prepare_basic_sudt_transfer, prepare_basic_xudt_transfer,
};
use neuron_journal::{CellProtection, Journal, Submission};
use neuron_vault::{VaultError, unlock, unlock_neuron_master_key};
use std::path::Path;
use std::time::Duration;

use crate::offline_plan::write_package_exclusive;
use crate::offline_sign::read_bounded_json;

pub struct TokenPlanRequest<'a> {
    pub descriptor: &'a AccountDescriptor,
    pub node_url: &'a str,
    pub standard: OfflineTokenStandard,
    pub type_args: &'a str,
    pub receiver: &'a str,
    pub branch: Branch,
    pub index: u32,
    pub amount: u128,
    pub fee_rate: u64,
    pub output: &'a Path,
}

/// Plan a testnet-only token transfer from a public descriptor, verify the
/// resulting package offline, and write it exclusively.
pub fn create_token_plan(request: TokenPlanRequest<'_>) -> Result<OfflineTokenReview, String> {
    let TokenPlanRequest {
        descriptor,
        node_url,
        standard,
        type_args,
        receiver,
        branch,
        index,
        amount,
        fee_rate,
        output,
    } = request;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Offline token planning is limited to testnet".into());
    }
    if !output.is_absolute() {
        return Err("Choose an absolute package file path".into());
    }
    if amount == 0 || fee_rate == 0 {
        return Err("Token amount and fee rate must be positive".into());
    }
    let sender = descriptor
        .address(branch, index)
        .map_err(|error| error.to_string())?;
    let prepared = match standard {
        OfflineTokenStandard::Sudt => prepare_basic_sudt_transfer(&XudtTransferRequest {
            node_url,
            network: NetworkType::Testnet,
            sender: &sender,
            receiver,
            type_args,
            amount,
            fee_rate,
            max_fee_shannons: 100_000_000,
            max_cells: 10_000,
        }),
        OfflineTokenStandard::Xudt => prepare_basic_xudt_transfer(&XudtTransferRequest {
            node_url,
            network: NetworkType::Testnet,
            sender: &sender,
            receiver,
            type_args,
            amount,
            fee_rate,
            max_fee_shannons: 100_000_000,
            max_cells: 10_000,
        }),
    }
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?.ensure_unprotected("testnet", &prepared.transaction())?;
    let package = create_offline_token_package(
        &prepared,
        standard,
        DescriptorNetwork::Testnet,
        type_args,
        &sender,
        receiver,
        branch,
        index,
        amount,
        fee_rate,
        node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_package_exclusive(output, &package)?;
    Ok(review)
}

pub fn read_token_package(
    path: &Path,
) -> Result<(OfflineTokenTransferPackage, OfflineTokenReview), String> {
    let package: OfflineTokenTransferPackage = read_bounded_json(path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    Ok((package, review))
}

pub fn sign_token_package(
    package: &OfflineTokenTransferPackage,
    vault: &Path,
    password: &str,
    output: &Path,
) -> Result<String, String> {
    let review = package.review().map_err(|error| error.to_string())?;
    let signed = match unlock(vault, password) {
        Ok(phrase) => package.sign_with_mnemonic(&phrase),
        Err(VaultError::InvalidFormat) => {
            let master =
                unlock_neuron_master_key(vault, password).map_err(|error| error.to_string())?;
            package.sign_with_master(&master)
        }
        Err(error) => return Err(error.to_string()),
    }
    .map_err(|error| error.to_string())?;
    let signed_review = signed.review().map_err(|error| error.to_string())?;
    if signed_review.transaction_hash != review.transaction_hash {
        return Err("Signed token transaction differs from the reviewed package".into());
    }
    write_package_exclusive(output, &signed)?;
    Ok(format!("{:#x}", signed.signed_transaction.hash))
}

pub fn read_signed_token_package(
    path: &Path,
) -> Result<(OfflineSignedTokenTransfer, OfflineTokenReview), String> {
    let signed: OfflineSignedTokenTransfer = read_bounded_json(path)?;
    let review = signed.review().map_err(|error| error.to_string())?;
    CellProtection::open_local()?.ensure_unprotected("testnet", &signed.signed_transaction)?;
    Ok((signed, review))
}

pub fn submit_signed_token_package(
    signed: &OfflineSignedTokenTransfer,
    node_url: &str,
) -> Result<String, String> {
    let review = signed.review().map_err(|error| error.to_string())?;
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(30))
        .map_err(|error| error.to_string())?;
    node.estimate_cycles(signed.signed_transaction.inner.clone())
        .map_err(|error| format!("Signed token transaction failed script validation: {error}"))?;
    let expected_hash = signed.signed_transaction.hash.clone();
    if expected_hash != review.transaction_hash {
        return Err("Signed token transaction hash differs from the reviewed package".into());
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

#[cfg(test)]
mod tests {
    use super::*;
    use neuron_core::NeuronAccount;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn token_planning_rejects_mainnet_before_network_access() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Mainnet);
        let temp = tempfile::tempdir().unwrap();
        let output = temp.path().join("token-package.json");
        let error = create_token_plan(TokenPlanRequest {
            descriptor: &descriptor,
            node_url: "http://127.0.0.1:1",
            standard: OfflineTokenStandard::Sudt,
            type_args: "00",
            receiver: "ckt1example",
            branch: Branch::Receiving,
            index: 0,
            amount: 1,
            fee_rate: 1_000,
            output: &output,
        })
        .unwrap_err();
        assert!(error.contains("testnet"));
        assert!(!output.exists());
    }

    #[test]
    fn token_planning_requires_a_positive_amount_and_absolute_output() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let zero = create_token_plan(TokenPlanRequest {
            descriptor: &descriptor,
            node_url: "http://127.0.0.1:1",
            standard: OfflineTokenStandard::Sudt,
            type_args: "00",
            receiver: "ckt1example",
            branch: Branch::Receiving,
            index: 0,
            amount: 0,
            fee_rate: 1_000,
            output: Path::new("/tmp/neuron-token-package.json"),
        })
        .unwrap_err();
        assert!(zero.contains("positive"));
        let relative = create_token_plan(TokenPlanRequest {
            descriptor: &descriptor,
            node_url: "http://127.0.0.1:1",
            standard: OfflineTokenStandard::Xudt,
            type_args: "00",
            receiver: "ckt1example",
            branch: Branch::Receiving,
            index: 0,
            amount: 1,
            fee_rate: 1_000,
            output: Path::new("token-package.json"),
        })
        .unwrap_err();
        assert!(relative.contains("absolute"));
    }

    #[cfg(unix)]
    #[test]
    fn token_package_reader_rejects_symlinks() {
        let temp = tempfile::tempdir().unwrap();
        let target = temp.path().join("target.json");
        std::fs::write(&target, b"{}").unwrap();
        let link = temp.path().join("link.json");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(read_token_package(&link).unwrap_err().contains("symlink"));
    }

    #[test]
    fn signed_token_reader_rejects_a_corrupt_package() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("signed.json");
        std::fs::write(&path, b"{\"version\":1}").unwrap();
        assert!(read_signed_token_package(&path).is_err());
    }
}
