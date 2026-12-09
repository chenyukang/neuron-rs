//! Portable, testnet-only packages for standard Neuron plain CKB transfers.
//!
//! Parent transactions authenticate the input cells by their transaction
//! hashes. They do not prove that the cells are still live; submission must
//! validate the signed transaction against a synced node.

use crate::signing::{sign_view, sign_view_from_master};
use crate::transfer::{is_official_post_quantum_lock, is_standard_sighash_lock};
use crate::{Branch, DescriptorNetwork, PreparedTransfer, SignError};
use ckb_jsonrpc_types::{Either, Status, TransactionView as JsonTransactionView};
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::OffchainTransactionDependencyProvider;
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::H256;
use ckb_types::core::{Capacity, DepType, TransactionView};
use ckb_types::packed::{Byte32, CellDep, OutPoint, Script, WitnessArgs};
use ckb_types::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

const VERSION: u8 = 1;
pub(crate) const TESTNET_SIGHASH_DEP_TX: &str =
    "f8de3bb47d055cdf460d93a2a6e1b05f7432f9777c8c474abf4eec1d4aee5d37";
const MAX_INPUTS: usize = 100;
const MAX_FEE_SHANNONS: u64 = 100_000_000;

#[derive(Debug, Error)]
pub enum OfflineError {
    #[error("Offline plain signing is limited to testnet until security review")]
    MainnetDisabled,
    #[error("Unsupported or malformed offline transfer package")]
    InvalidPackage,
    #[error("The unsigned or parent transaction hash does not match its contents")]
    HashMismatch,
    #[error("An input's full parent transaction is missing or duplicated")]
    ParentMismatch,
    #[error("The package contains a nonplain input or an unexpected sender lock")]
    UnsafeInput,
    #[error("The package contains an unexpected output, dependency, or witness")]
    UnsafeTransaction,
    #[error("The package's amount or fee does not match its transaction")]
    AmountMismatch,
    #[error("The package's token standard, type, or amount does not match its transaction")]
    TokenMismatch,
    #[error("Could not configure the CKB RPC client")]
    ClientConfiguration,
    #[error("Could not resolve a committed input transaction: {0}")]
    Rpc(Box<ckb_sdk::rpc::RpcError>),
    #[error("Could not sign the verified package: {0}")]
    Signing(Box<SignError>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflinePlainTransferPackage {
    pub version: u8,
    pub network: DescriptorNetwork,
    pub sender: String,
    pub receiver: String,
    pub sender_branch: Branch,
    pub sender_index: u32,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub transaction: JsonTransactionView,
    pub parents: Vec<JsonTransactionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineSignedPlainTransfer {
    pub version: u8,
    pub unsigned: OfflinePlainTransferPackage,
    pub signed_transaction: JsonTransactionView,
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflinePlainReview {
    pub network: DescriptorNetwork,
    pub sender: String,
    pub receiver: String,
    pub sender_branch: Branch,
    pub sender_index: u32,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub input_count: usize,
    pub output_count: usize,
    pub transaction_hash: H256,
}

struct VerifiedPackage {
    transaction: TransactionView,
    provider: OffchainTransactionDependencyProvider,
    review: OfflinePlainReview,
}

/// Export a reviewed online plan with the full parent transactions needed to
/// verify its input cells and sign on a disconnected computer.
#[allow(clippy::too_many_arguments)]
pub fn create_offline_plain_package(
    prepared: &PreparedTransfer,
    network: DescriptorNetwork,
    sender: &str,
    receiver: &str,
    branch: Branch,
    index: u32,
    amount_shannons: u64,
    node_url: &str,
) -> Result<OfflinePlainTransferPackage, OfflineError> {
    if network != DescriptorNetwork::Testnet {
        return Err(OfflineError::MainnetDisabled);
    }
    let transaction = prepared.transaction();
    let parents = fetch_parents(&transaction, node_url)?;
    let package = OfflinePlainTransferPackage {
        version: VERSION,
        network,
        sender: sender.to_owned(),
        receiver: receiver.to_owned(),
        sender_branch: branch,
        sender_index: index,
        amount_shannons,
        fee_shannons: prepared.fee_shannons,
        transaction,
        parents,
    };
    package.verify()?;
    Ok(package)
}

pub(crate) fn fetch_parents(
    transaction: &JsonTransactionView,
    node_url: &str,
) -> Result<Vec<JsonTransactionView>, OfflineError> {
    let node = CkbRpcClient::new_with_timeout(node_url, Duration::from_secs(15))
        .map_err(|_| OfflineError::ClientConfiguration)?;
    let mut hashes = HashSet::new();
    let mut parents = Vec::new();
    for input in &transaction.inner.inputs {
        let hash = &input.previous_output.tx_hash;
        if hashes.insert(hash.clone()) {
            let response = node
                .get_transaction(hash.clone())
                .map_err(|error| OfflineError::Rpc(Box::new(error)))?
                .ok_or(OfflineError::ParentMismatch)?;
            if response.tx_status.status != Status::Committed {
                return Err(OfflineError::ParentMismatch);
            }
            let Some(parent) = response.transaction else {
                return Err(OfflineError::ParentMismatch);
            };
            let Either::Left(parent) = parent.inner else {
                return Err(OfflineError::ParentMismatch);
            };
            parents.push(parent);
        }
    }
    Ok(parents)
}

impl OfflinePlainTransferPackage {
    /// Recompute the transaction hashes, input cells, outputs, and fee without
    /// any node access. The returned values are suitable for human review.
    pub fn review(&self) -> Result<OfflinePlainReview, OfflineError> {
        Ok(self.verify()?.review)
    }

    fn verify(&self) -> Result<VerifiedPackage, OfflineError> {
        if self.version != VERSION {
            return Err(OfflineError::InvalidPackage);
        }
        if self.network != DescriptorNetwork::Testnet {
            return Err(OfflineError::MainnetDisabled);
        }
        let sender = parse_address(&self.sender)?;
        let receiver = parse_address(&self.receiver)?;
        let sender_lock = Script::from(&sender);
        let receiver_lock = Script::from(&receiver);
        if !is_standard_sighash_lock(&sender_lock)
            || !(is_standard_sighash_lock(&receiver_lock)
                || is_official_post_quantum_lock(&receiver_lock, NetworkType::Testnet))
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        let transaction = checked_view(&self.transaction)?;
        let inputs = transaction.inputs();
        let outputs = transaction.outputs();
        if inputs.is_empty() || inputs.len() > MAX_INPUTS || !(1..=2).contains(&outputs.len()) {
            return Err(OfflineError::UnsafeTransaction);
        }
        if !transaction.header_deps().is_empty() || transaction.version() != 0u32 {
            return Err(OfflineError::UnsafeTransaction);
        }
        let deps = transaction.cell_deps();
        let expected_dep = testnet_sighash_dep_group();
        if deps.len() != 1 || deps.get(0).is_none_or(|dep| dep != expected_dep) {
            return Err(OfflineError::UnsafeTransaction);
        }
        if transaction.outputs_data().len() != outputs.len()
            || transaction
                .outputs_data()
                .into_iter()
                .any(|data| !data.raw_data().is_empty())
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        let first = outputs.get(0).ok_or(OfflineError::UnsafeTransaction)?;
        let first_capacity: u64 = first.capacity().unpack();
        if first.lock() != receiver_lock
            || first.type_().to_opt().is_some()
            || first_capacity != self.amount_shannons
            || first
                .occupied_capacity(Capacity::zero())
                .map_err(|_| OfflineError::UnsafeTransaction)?
                .as_u64()
                > self.amount_shannons
        {
            return Err(OfflineError::AmountMismatch);
        }
        if outputs.len() == 2 {
            let change = outputs.get(1).ok_or(OfflineError::UnsafeTransaction)?;
            if change.lock() != sender_lock || change.type_().to_opt().is_some() {
                return Err(OfflineError::UnsafeTransaction);
            }
        }
        let witnesses = transaction.witnesses();
        if witnesses.len() != inputs.len() {
            return Err(OfflineError::UnsafeTransaction);
        }
        let first_witness = witnesses.get(0).ok_or(OfflineError::UnsafeTransaction)?;
        let witness = WitnessArgs::from_slice(&first_witness.raw_data())
            .map_err(|_| OfflineError::UnsafeTransaction)?;
        if witness.lock().to_opt().is_none_or(|lock| {
            let data = lock.raw_data();
            data.len() != 65 || data.iter().any(|byte| *byte != 0)
        }) || witness.input_type().to_opt().is_some()
            || witness.output_type().to_opt().is_some()
            || witnesses
                .into_iter()
                .skip(1)
                .any(|w| !w.raw_data().is_empty())
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        let mut parents = HashMap::new();
        for parent in &self.parents {
            let view = checked_view(parent)?;
            if parents.insert(parent.hash.clone(), view).is_some() {
                return Err(OfflineError::ParentMismatch);
            }
        }
        let mut referenced = HashSet::new();
        let mut seen_outpoints = HashSet::new();
        let mut provider = OffchainTransactionDependencyProvider::default();
        let mut input_capacity = 0u64;
        for input in inputs {
            let out_point = input.previous_output();
            if !seen_outpoints.insert(out_point.clone()) {
                return Err(OfflineError::UnsafeInput);
            }
            let hash: H256 = out_point.tx_hash().unpack();
            referenced.insert(hash.clone());
            let parent = parents.get(&hash).ok_or(OfflineError::ParentMismatch)?;
            let index: u32 = out_point.index().unpack();
            let output = parent
                .output(index as usize)
                .ok_or(OfflineError::ParentMismatch)?;
            let data = parent
                .outputs_data()
                .get(index as usize)
                .ok_or(OfflineError::ParentMismatch)?
                .raw_data();
            if output.lock() != sender_lock || output.type_().to_opt().is_some() || !data.is_empty()
            {
                return Err(OfflineError::UnsafeInput);
            }
            input_capacity = input_capacity
                .checked_add(output.capacity().unpack())
                .ok_or(OfflineError::AmountMismatch)?;
            provider.cells.insert((hash, index), (output, data));
        }
        if referenced.len() != parents.len() {
            return Err(OfflineError::ParentMismatch);
        }
        let output_capacity = outputs
            .into_iter()
            .try_fold(0u64, |total, output| {
                total.checked_add(output.capacity().unpack())
            })
            .ok_or(OfflineError::AmountMismatch)?;
        let fee = input_capacity
            .checked_sub(output_capacity)
            .ok_or(OfflineError::AmountMismatch)?;
        if fee == 0 || fee > MAX_FEE_SHANNONS || fee != self.fee_shannons {
            return Err(OfflineError::AmountMismatch);
        }
        let review = OfflinePlainReview {
            network: self.network,
            sender: self.sender.clone(),
            receiver: self.receiver.clone(),
            sender_branch: self.sender_branch,
            sender_index: self.sender_index,
            amount_shannons: self.amount_shannons,
            fee_shannons: fee,
            input_count: transaction.inputs().len(),
            output_count: transaction.outputs().len(),
            transaction_hash: self.transaction.hash.clone(),
        };
        Ok(VerifiedPackage {
            transaction,
            provider,
            review,
        })
    }

    pub fn sign_with_mnemonic(
        &self,
        phrase: &str,
    ) -> Result<OfflineSignedPlainTransfer, OfflineError> {
        let verified = self.verify()?;
        let signed = sign_view(
            verified.transaction,
            &verified.provider,
            phrase,
            self.sender_branch,
            self.sender_index,
            NetworkType::Testnet,
            &self.sender,
        )
        .map_err(|error| OfflineError::Signing(Box::new(error)))?;
        Ok(OfflineSignedPlainTransfer {
            version: VERSION,
            unsigned: self.clone(),
            signed_transaction: JsonTransactionView::from(signed),
        })
    }

    pub fn sign_with_master(
        &self,
        master: &[u8; 64],
    ) -> Result<OfflineSignedPlainTransfer, OfflineError> {
        let verified = self.verify()?;
        let signed = sign_view_from_master(
            verified.transaction,
            &verified.provider,
            master,
            self.sender_branch,
            self.sender_index,
            NetworkType::Testnet,
            &self.sender,
        )
        .map_err(|error| OfflineError::Signing(Box::new(error)))?;
        Ok(OfflineSignedPlainTransfer {
            version: VERSION,
            unsigned: self.clone(),
            signed_transaction: JsonTransactionView::from(signed),
        })
    }
}

impl OfflineSignedPlainTransfer {
    pub fn review(&self) -> Result<OfflinePlainReview, OfflineError> {
        if self.version != VERSION {
            return Err(OfflineError::InvalidPackage);
        }
        let review = self.unsigned.review()?;
        let signed = checked_view(&self.signed_transaction)?;
        if signed.hash() != review.transaction_hash.pack()
            || signed.data().raw().as_bytes()
                != checked_view(&self.unsigned.transaction)?
                    .data()
                    .raw()
                    .as_bytes()
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        if signed.witnesses().len() != signed.inputs().len() {
            return Err(OfflineError::UnsafeTransaction);
        }
        Ok(review)
    }
}

/// The testnet secp256k1 sighash dependency group used by plain/token plans.
pub(crate) fn testnet_sighash_dep_group() -> CellDep {
    let dep_hash =
        Byte32::from_slice(&hex::decode(TESTNET_SIGHASH_DEP_TX).expect("fixed testnet dep hash"))
            .expect("fixed testnet dep hash length");
    CellDep::new_builder()
        .out_point(
            OutPoint::new_builder()
                .tx_hash(dep_hash)
                .index(0u32)
                .build(),
        )
        .dep_type(DepType::DepGroup)
        .build()
}

pub(crate) fn parse_address(address: &str) -> Result<Address, OfflineError> {
    let address = Address::from_str(address).map_err(|_| OfflineError::InvalidPackage)?;
    if address.network() != NetworkType::Testnet {
        return Err(OfflineError::MainnetDisabled);
    }
    Ok(address)
}

pub(crate) fn checked_view(json: &JsonTransactionView) -> Result<TransactionView, OfflineError> {
    let packed: ckb_types::packed::Transaction = json.inner.clone().into();
    let view = packed.into_view();
    let hash: H256 = view.hash().unpack();
    if hash != json.hash {
        return Err(OfflineError::HashMismatch);
    }
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NeuronAccount;
    use ckb_types::bytes::Bytes;
    use ckb_types::core::TransactionBuilder;
    use ckb_types::packed::{CellDep, CellInput, CellOutput, OutPoint};

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    fn package() -> OfflinePlainTransferPackage {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let sender = account
            .address(Branch::Receiving, 0, NetworkType::Testnet)
            .unwrap();
        let receiver = account
            .address(Branch::Receiving, 1, NetworkType::Testnet)
            .unwrap();
        let sender_lock = Script::from(&Address::from_str(&sender).unwrap());
        let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
        let parent_output = CellOutput::new_builder()
            .capacity(20_000_000_000u64)
            .lock(sender_lock.clone())
            .build();
        let parent = TransactionBuilder::default()
            .output(parent_output)
            .output_data(Bytes::new().pack())
            .build();
        let dep_hash = Byte32::from_slice(&hex::decode(TESTNET_SIGHASH_DEP_TX).unwrap()).unwrap();
        let dep = CellDep::new_builder()
            .out_point(
                OutPoint::new_builder()
                    .tx_hash(dep_hash)
                    .index(0u32)
                    .build(),
            )
            .dep_type(DepType::DepGroup)
            .build();
        let placeholder = WitnessArgs::new_builder()
            .lock(Some(Bytes::from(vec![0u8; 65])).pack())
            .build();
        let child = TransactionBuilder::default()
            .cell_dep(dep)
            .input(CellInput::new(OutPoint::new(parent.hash(), 0), 0))
            .output(
                CellOutput::new_builder()
                    .capacity(10_000_000_000u64)
                    .lock(receiver_lock)
                    .build(),
            )
            .output(
                CellOutput::new_builder()
                    .capacity(9_999_999_500u64)
                    .lock(sender_lock)
                    .build(),
            )
            .output_data(Bytes::new().pack())
            .output_data(Bytes::new().pack())
            .witness(placeholder.as_bytes().pack())
            .build();
        OfflinePlainTransferPackage {
            version: VERSION,
            network: DescriptorNetwork::Testnet,
            sender,
            receiver,
            sender_branch: Branch::Receiving,
            sender_index: 0,
            amount_shannons: 10_000_000_000,
            fee_shannons: 500,
            transaction: JsonTransactionView::from(child),
            parents: vec![JsonTransactionView::from(parent)],
        }
    }

    #[test]
    fn offline_signing_checks_parent_hash_fee_and_sender() {
        let package = package();
        let review = package.review().unwrap();
        assert_eq!(review.fee_shannons, 500);
        let signed = package.sign_with_mnemonic(PHRASE).unwrap();
        assert_eq!(
            signed.review().unwrap().transaction_hash,
            review.transaction_hash
        );

        let mut tampered = package.clone();
        tampered.parents[0].inner.outputs[0].capacity = 1u64.into();
        assert!(matches!(tampered.review(), Err(OfflineError::HashMismatch)));

        let mut tampered = package.clone();
        tampered.fee_shannons = 501;
        assert!(matches!(
            tampered.review(),
            Err(OfflineError::AmountMismatch)
        ));

        let mut tampered = package;
        tampered.sender_index = 1;
        assert!(matches!(
            tampered.sign_with_mnemonic(PHRASE),
            Err(OfflineError::Signing(_))
        ));
    }
}
