//! One-screen CKB sending: plan in memory, sign with a vault, broadcast.
//!
//! This is the everyday path for a testnet wallet. The portable package flow
//! in `offline_plan`/`offline_sign`/`offline_submit` stays available for
//! air-gapped review, but it is no longer required to send CKB.

use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::types::NetworkType;
use neuron_core::{
    AccountDescriptor, Branch, DescriptorNetwork, IndexerAddressSource, PreparedTransfer,
    SendAllRequest, TransferRequest, prepare_send_all_selected, prepare_transfer_selected,
    sign_prepared_transfer, sign_prepared_transfer_from_master,
};
use neuron_journal::{CellProtection, Journal, Submission};
use neuron_vault::{VaultError, unlock, unlock_neuron_master_key};
use std::path::Path;
use std::time::Duration;

pub const MAX_FEE_SHANNONS: u64 = 100_000_000;
const MAX_CELLS: u32 = 1_000;

pub struct QuickSendRequest<'a> {
    pub descriptor: &'a AccountDescriptor,
    pub node_url: &'a str,
    pub receiver: &'a str,
    pub branch: Branch,
    pub index: u32,
    /// `None` sweeps every mature plain cell at the sender address.
    pub amount_shannons: Option<u64>,
    pub fee_rate: u64,
}

#[derive(Clone, Debug)]
pub struct QuickSendPlan {
    pub sender: String,
    pub receiver: String,
    pub branch: Branch,
    pub index: u32,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub input_count: usize,
    pub output_count: usize,
    pub transaction_hash: ckb_types::H256,
    prepared: PreparedTransfer,
}

/// Parse a user-typed CKB amount, for example `1`, `1.5`, or `0.00000001`.
pub fn parse_ckb_amount(value: &str) -> Result<u64, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("Enter an amount in CKB".into());
    }
    let (whole, fraction) = match value.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (value, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.len() > 8
        || value.matches('.').count() > 1
    {
        return Err("Use a positive CKB amount with at most 8 decimals".into());
    }
    if whole.len() > 12 {
        return Err("Amount is too large".into());
    }
    let whole_units = whole
        .parse::<u64>()
        .map_err(|_| "Amount is too large".to_owned())?;
    let mut fraction_units = fraction.to_owned();
    while fraction_units.len() < 8 {
        fraction_units.push('0');
    }
    let fraction_units = fraction_units
        .parse::<u64>()
        .map_err(|_| "Use at most 8 decimals".to_owned())?;
    whole_units
        .checked_mul(100_000_000)
        .and_then(|whole| whole.checked_add(fraction_units))
        .ok_or_else(|| "Amount is too large".to_owned())
}

/// Build an in-memory plan. No vault is unlocked and nothing is signed.
pub fn plan_quick_send(request: QuickSendRequest<'_>) -> Result<QuickSendPlan, String> {
    let QuickSendRequest {
        descriptor,
        node_url,
        receiver,
        branch,
        index,
        amount_shannons,
        fee_rate,
    } = request;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Quick sending is limited to testnet until security review".into());
    }
    if fee_rate == 0 {
        return Err("Fee rate must be positive".into());
    }
    if amount_shannons == Some(0) {
        return Err("Amount must be positive".into());
    }
    let sender = descriptor
        .address(branch, index)
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints("testnet")?;
    let prepared = match amount_shannons {
        Some(amount_shannons) => prepare_transfer_selected(
            &TransferRequest {
                node_url,
                network: NetworkType::Testnet,
                sender: &sender,
                receiver,
                amount_shannons,
                fee_rate,
                max_fee_shannons: MAX_FEE_SHANNONS,
            },
            &excluded,
            &[],
        ),
        None => prepare_send_all_selected(
            &SendAllRequest {
                node_url,
                network: NetworkType::Testnet,
                sender: &sender,
                receiver,
                fee_rate,
                max_fee_shannons: MAX_FEE_SHANNONS,
                max_cells: MAX_CELLS,
            },
            &excluded,
            &[],
        ),
    }
    .map_err(|error| error.to_string())?;
    let transaction = prepared.transaction();
    let amount_shannons = transaction
        .inner
        .outputs
        .first()
        .ok_or("Prepared transfer has no output")?
        .capacity
        .value();
    let plan = QuickSendPlan {
        sender,
        receiver: receiver.to_owned(),
        branch,
        index,
        amount_shannons,
        fee_shannons: prepared.fee_shannons,
        input_count: transaction.inner.inputs.len(),
        output_count: transaction.inner.outputs.len(),
        transaction_hash: transaction.hash.clone(),
        prepared,
    };
    CellProtection::open_local()?.ensure_unprotected("testnet", &plan.prepared.transaction())?;
    Ok(plan)
}

/// Sign the reviewed plan with the vault, validate the script on the node,
/// journal the expected hash, then broadcast.
pub fn send_quick_plan(
    plan: &QuickSendPlan,
    vault: &Path,
    password: &str,
    node_url: &str,
) -> Result<String, String> {
    let signed = match unlock(vault, password) {
        Ok(phrase) => sign_prepared_transfer(
            plan.prepared.clone(),
            &phrase,
            plan.branch,
            plan.index,
            NetworkType::Testnet,
            &plan.sender,
            node_url,
        ),
        Err(VaultError::InvalidFormat) => {
            let master =
                unlock_neuron_master_key(vault, password).map_err(|error| error.to_string())?;
            sign_prepared_transfer_from_master(
                plan.prepared.clone(),
                &master,
                plan.branch,
                plan.index,
                NetworkType::Testnet,
                &plan.sender,
                node_url,
            )
        }
        Err(error) => return Err(error.to_string()),
    }
    .map_err(|error| error.to_string())?;
    if signed.transaction.hash != plan.transaction_hash {
        return Err("Signed transaction differs from the reviewed transfer".into());
    }
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(30))
        .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| format!("Transaction failed script validation: {error}"))?
        .cycles
        .value();
    let expected_hash = plan.transaction_hash.clone();
    let journal = Journal::open_local()?;
    journal.record_submission("testnet", expected_hash.clone())?;
    let returned_hash = node
        .send_transaction(signed.transaction.inner.clone(), None)
        .map_err(|error| {
            format!(
                "Submission result is uncertain for {expected_hash:#x} ({cycles} cycles); check the transaction journal and node before retrying: {error}"
            )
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

    fn testnet_descriptor() -> AccountDescriptor {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet)
    }

    #[test]
    fn ckb_amounts_parse_with_eight_decimals() {
        assert_eq!(parse_ckb_amount("1").unwrap(), 100_000_000);
        assert_eq!(parse_ckb_amount("1.5").unwrap(), 150_000_000);
        assert_eq!(parse_ckb_amount("0.00000001").unwrap(), 1);
        assert_eq!(parse_ckb_amount(" 12.34 ").unwrap(), 1_234_000_000);
        for invalid in [
            "",
            "-1",
            "+1",
            "1.2.3",
            ".5",
            "1..2",
            "1.123456789",
            "abc",
            "1e6",
        ] {
            assert!(parse_ckb_amount(invalid).is_err(), "{invalid}");
        }
        assert!(parse_ckb_amount("999999999999").is_err());
    }

    #[test]
    fn quick_send_rejects_mainnet_before_network_access() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Mainnet);
        let error = plan_quick_send(QuickSendRequest {
            descriptor: &descriptor,
            node_url: "http://127.0.0.1:1",
            receiver: "ckt1example",
            branch: Branch::Receiving,
            index: 0,
            amount_shannons: Some(100_000_000),
            fee_rate: 1_000,
        })
        .unwrap_err();
        assert!(error.contains("testnet"));
    }

    #[test]
    fn quick_send_rejects_empty_amounts_and_zero_fee() {
        let descriptor = testnet_descriptor();
        let zero = plan_quick_send(QuickSendRequest {
            descriptor: &descriptor,
            node_url: "http://127.0.0.1:1",
            receiver: "ckt1example",
            branch: Branch::Receiving,
            index: 0,
            amount_shannons: Some(0),
            fee_rate: 1_000,
        })
        .unwrap_err();
        assert!(zero.contains("positive"));
        let fee = plan_quick_send(QuickSendRequest {
            descriptor: &descriptor,
            node_url: "http://127.0.0.1:1",
            receiver: "ckt1example",
            branch: Branch::Receiving,
            index: 0,
            amount_shannons: Some(100_000_000),
            fee_rate: 0,
        })
        .unwrap_err();
        assert!(fee.contains("Fee rate"));
    }
}
