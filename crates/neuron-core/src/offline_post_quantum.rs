//! Portable testnet SLH-DSA CKB transfer packages. Parent transaction hashes
//! authenticate referenced cell contents but do not prove canonicality or liveness.

use crate::offline::{OfflineError, checked_view, fetch_parents};
use crate::post_quantum_tx::{PostQuantumTransactionError, message_all, sign_transaction};
use crate::transfer::{
    TESTNET_PQ_DEP_TX, is_official_post_quantum_lock, is_standard_sighash_lock,
    validate_plain_transfer,
};
use crate::{
    AccountDescriptor, DescriptorNetwork, PQ_PARAMETER_ID, PQ_PUBLIC_KEY_BYTES, PQ_SIGNATURE_BYTES,
    PostQuantumKey, PreparedTransfer,
};
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::traits::OffchainTransactionDependencyProvider;
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::H256;
use ckb_types::bytes::Bytes;
use ckb_types::core::{Capacity, DepType, TransactionView};
use ckb_types::packed::{CellOutput, Script, WitnessArgs};
use ckb_types::prelude::*;
use fips205::slh_dsa_sha2_128s::PublicKey;
use fips205::traits::{SerDes, Verifier};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use thiserror::Error;

const VERSION: u8 = 1;
const MAX_INPUTS: usize = 100;
const MAX_FEE_SHANNONS: u64 = 100_000_000;
const WITNESS_PREFIX: [u8; 5] = [0x80, 0x01, 0x01, 0x01, 0x63];

#[derive(Debug, Error)]
pub enum OfflinePostQuantumError {
    #[error("Offline post-quantum signing is limited to testnet")]
    MainnetDisabled,
    #[error("Invalid or unsupported post-quantum package")]
    InvalidPackage,
    #[error("The package contains an unexpected transaction, output, dependency, or witness")]
    UnsafeTransaction,
    #[error("The package contains a missing, duplicate, or unsafe parent input")]
    UnsafeInput,
    #[error("The package's amount or fee does not match its transaction")]
    AmountMismatch,
    #[error("The post-quantum witness has an invalid public key or signature")]
    InvalidSignature,
    #[error("The package is already signed")]
    AlreadySigned,
    #[error("The package has not been signed")]
    Unsigned,
    #[error(transparent)]
    Offline(#[from] OfflineError),
    #[error(transparent)]
    Sign(#[from] PostQuantumTransactionError),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflinePostQuantumPackage {
    pub version: u8,
    pub network: DescriptorNetwork,
    pub sender: String,
    pub receiver: String,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub transaction: JsonTransactionView,
    pub parents: Vec<JsonTransactionView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflinePostQuantumReview {
    pub network: DescriptorNetwork,
    pub sender: String,
    pub receiver: String,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub transaction_hash: H256,
    pub input_count: usize,
    pub signed: bool,
}

struct Verified {
    tx: TransactionView,
    inputs: Vec<(CellOutput, Bytes)>,
    lock: Script,
    review: OfflinePostQuantumReview,
}

pub fn create_offline_post_quantum_package(
    prepared: &PreparedTransfer,
    network: DescriptorNetwork,
    sender: &str,
    receiver: &str,
    amount_shannons: u64,
    node_url: &str,
) -> Result<OfflinePostQuantumPackage, OfflinePostQuantumError> {
    if network != DescriptorNetwork::Testnet {
        return Err(OfflinePostQuantumError::MainnetDisabled);
    }
    let transaction = prepared.transaction();
    let package = OfflinePostQuantumPackage {
        version: VERSION,
        network,
        sender: sender.to_owned(),
        receiver: receiver.to_owned(),
        amount_shannons,
        fee_shannons: prepared.fee_shannons,
        parents: fetch_parents(&transaction, node_url)?,
        transaction,
    };
    package.review()?;
    Ok(package)
}

impl OfflinePostQuantumPackage {
    pub fn review(&self) -> Result<OfflinePostQuantumReview, OfflinePostQuantumError> {
        Ok(self.verify()?.review)
    }

    pub fn sign(&self, key: &PostQuantumKey) -> Result<Self, OfflinePostQuantumError> {
        let verified = self.verify()?;
        if verified.review.signed {
            return Err(OfflinePostQuantumError::AlreadySigned);
        }
        let signed = sign_transaction(&verified.tx, &verified.inputs, &verified.lock, key)?;
        let mut next = self.clone();
        next.transaction = JsonTransactionView::from(signed);
        if !next.review()?.signed {
            return Err(OfflinePostQuantumError::InvalidSignature);
        }
        Ok(next)
    }

    pub fn signed_transaction(&self) -> Result<JsonTransactionView, OfflinePostQuantumError> {
        if !self.review()?.signed {
            return Err(OfflinePostQuantumError::Unsigned);
        }
        Ok(self.transaction.clone())
    }

    fn verify(&self) -> Result<Verified, OfflinePostQuantumError> {
        if self.version != VERSION {
            return Err(OfflinePostQuantumError::InvalidPackage);
        }
        if self.network != DescriptorNetwork::Testnet {
            return Err(OfflinePostQuantumError::MainnetDisabled);
        }
        let sender =
            Address::from_str(&self.sender).map_err(|_| OfflinePostQuantumError::InvalidPackage)?;
        let receiver = Address::from_str(&self.receiver)
            .map_err(|_| OfflinePostQuantumError::InvalidPackage)?;
        let sender_lock = Script::from(&sender);
        let receiver_lock = Script::from(&receiver);
        if sender.network() != NetworkType::Testnet
            || receiver.network() != NetworkType::Testnet
            || !is_official_post_quantum_lock(&sender_lock, NetworkType::Testnet)
            || !is_standard_sighash_lock(&receiver_lock)
        {
            return Err(OfflinePostQuantumError::UnsafeTransaction);
        }
        let tx = checked_view(&self.transaction)?;
        if tx.inputs().is_empty()
            || tx.inputs().len() > MAX_INPUTS
            || !(1..=2).contains(&tx.outputs().len())
            || tx.version() != 0u32
            || !tx.header_deps().is_empty()
            || tx.outputs_data().len() != tx.outputs().len()
            || tx.witnesses().len() != tx.inputs().len()
            || tx
                .witnesses()
                .into_iter()
                .skip(1)
                .any(|w| !w.raw_data().is_empty())
        {
            return Err(OfflinePostQuantumError::UnsafeTransaction);
        }
        let expected_dep = H256::from_str(TESTNET_PQ_DEP_TX).expect("fixed dep hash");
        let deps = tx.cell_deps();
        if deps.len() != 1
            || deps.get(0).is_none_or(|dep| {
                let index: u32 = dep.out_point().index().unpack();
                dep.dep_type() != DepType::Code.into()
                    || dep.out_point().tx_hash().as_slice() != expected_dep.as_bytes()
                    || index != 0
            })
        {
            return Err(OfflinePostQuantumError::UnsafeTransaction);
        }
        let requested_output = CellOutput::new_builder()
            .capacity(self.amount_shannons)
            .lock(receiver_lock)
            .build();
        if self.amount_shannons == 0
            || requested_output
                .occupied_capacity(Capacity::zero())
                .map_err(|_| OfflinePostQuantumError::UnsafeTransaction)?
                .as_u64()
                > self.amount_shannons
        {
            return Err(OfflinePostQuantumError::AmountMismatch);
        }
        if tx.outputs().len() == 2 {
            let change = tx
                .output(1)
                .ok_or(OfflinePostQuantumError::UnsafeTransaction)?;
            let change_capacity: u64 = change.capacity().unpack();
            if change
                .occupied_capacity(Capacity::zero())
                .map_err(|_| OfflinePostQuantumError::UnsafeTransaction)?
                .as_u64()
                > change_capacity
            {
                return Err(OfflinePostQuantumError::UnsafeTransaction);
            }
        }
        let mut parents = HashMap::new();
        for parent in &self.parents {
            if parents
                .insert(parent.hash.clone(), checked_view(parent)?)
                .is_some()
            {
                return Err(OfflinePostQuantumError::UnsafeInput);
            }
        }
        let mut referenced = HashSet::new();
        let mut seen = HashSet::new();
        let mut inputs = Vec::with_capacity(tx.inputs().len());
        let mut provider = OffchainTransactionDependencyProvider::default();
        for input in tx.inputs() {
            let point = input.previous_output();
            if !seen.insert(point.clone()) {
                return Err(OfflinePostQuantumError::UnsafeInput);
            }
            let hash: H256 = point.tx_hash().unpack();
            referenced.insert(hash.clone());
            let parent = parents
                .get(&hash)
                .ok_or(OfflinePostQuantumError::UnsafeInput)?;
            let index: u32 = point.index().unpack();
            let output = parent
                .output(index as usize)
                .ok_or(OfflinePostQuantumError::UnsafeInput)?;
            let data = parent
                .outputs_data()
                .get(index as usize)
                .ok_or(OfflinePostQuantumError::UnsafeInput)?
                .raw_data();
            provider
                .cells
                .insert((hash, index), (output.clone(), data.clone()));
            inputs.push((output, data));
        }
        if referenced.len() != parents.len() {
            return Err(OfflinePostQuantumError::UnsafeInput);
        }
        let fee = validate_plain_transfer(&tx, &sender_lock, &requested_output, &provider)
            .map_err(|_| OfflinePostQuantumError::UnsafeTransaction)?;
        if fee == 0 || fee > MAX_FEE_SHANNONS || fee != self.fee_shannons {
            return Err(OfflinePostQuantumError::AmountMismatch);
        }
        let first = WitnessArgs::from_slice(
            &tx.witnesses()
                .get(0)
                .ok_or(OfflinePostQuantumError::UnsafeTransaction)?
                .raw_data(),
        )
        .map_err(|_| OfflinePostQuantumError::UnsafeTransaction)?;
        if first.input_type().to_opt().is_some() || first.output_type().to_opt().is_some() {
            return Err(OfflinePostQuantumError::UnsafeTransaction);
        }
        let signed = if let Some(lock) = first.lock().to_opt() {
            let bytes = lock.raw_data();
            if bytes.len() != WITNESS_PREFIX.len() + PQ_PUBLIC_KEY_BYTES + PQ_SIGNATURE_BYTES
                || !bytes.starts_with(&WITNESS_PREFIX)
            {
                return Err(OfflinePostQuantumError::InvalidSignature);
            }
            let public: [u8; PQ_PUBLIC_KEY_BYTES] = bytes[5..5 + PQ_PUBLIC_KEY_BYTES]
                .try_into()
                .map_err(|_| OfflinePostQuantumError::InvalidSignature)?;
            let descriptor = AccountDescriptor::sphincs_plus_single(
                DescriptorNetwork::Testnet,
                PQ_PARAMETER_ID,
                &public,
            )
            .map_err(|_| OfflinePostQuantumError::InvalidSignature)?;
            if descriptor
                .post_quantum_address()
                .map_err(|_| OfflinePostQuantumError::InvalidSignature)?
                != self.sender
            {
                return Err(OfflinePostQuantumError::InvalidSignature);
            }
            let public_key = PublicKey::try_from_bytes(&public)
                .map_err(|_| OfflinePostQuantumError::InvalidSignature)?;
            let signature: &[u8; PQ_SIGNATURE_BYTES] = bytes[5 + PQ_PUBLIC_KEY_BYTES..]
                .try_into()
                .map_err(|_| OfflinePostQuantumError::InvalidSignature)?;
            let message = message_all(&tx, &inputs, &sender_lock)?;
            if !public_key.verify(&message, signature, &[]) {
                return Err(OfflinePostQuantumError::InvalidSignature);
            }
            true
        } else {
            false
        };
        let review = OfflinePostQuantumReview {
            network: self.network,
            sender: self.sender.clone(),
            receiver: self.receiver.clone(),
            amount_shannons: self.amount_shannons,
            fee_shannons: fee,
            transaction_hash: self.transaction.hash.clone(),
            input_count: tx.inputs().len(),
            signed,
        };
        Ok(Verified {
            tx,
            inputs,
            lock: sender_lock,
            review,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Branch, NeuronAccount};
    use ckb_types::core::TransactionBuilder;
    use ckb_types::packed::{CellDep, CellInput, OutPoint};

    fn package(key: &PostQuantumKey) -> OfflinePostQuantumPackage {
        let sender = key
            .descriptor(DescriptorNetwork::Testnet)
            .unwrap()
            .post_quantum_address()
            .unwrap();
        let receiver = NeuronAccount::from_mnemonic(
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
        ).unwrap().address(Branch::Receiving, 0, NetworkType::Testnet).unwrap();
        let sender_lock = Script::from(&Address::from_str(&sender).unwrap());
        let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
        let parent = TransactionBuilder::default()
            .output(
                CellOutput::new_builder()
                    .capacity(30_000_000_000u64)
                    .lock(sender_lock.clone())
                    .build(),
            )
            .output_data(Bytes::new().pack())
            .build();
        let dep_hash = H256::from_str(TESTNET_PQ_DEP_TX).unwrap();
        let dep = CellDep::new_builder()
            .out_point(
                OutPoint::new_builder()
                    .tx_hash(dep_hash.pack())
                    .index(0u32)
                    .build(),
            )
            .dep_type(DepType::Code)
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
                    .capacity(19_999_991_000u64)
                    .lock(sender_lock)
                    .build(),
            )
            .output_data(Bytes::new().pack())
            .output_data(Bytes::new().pack())
            .witness(WitnessArgs::default().as_bytes().pack())
            .build();
        OfflinePostQuantumPackage {
            version: VERSION,
            network: DescriptorNetwork::Testnet,
            sender,
            receiver,
            amount_shannons: 10_000_000_000,
            fee_shannons: 9_000,
            transaction: JsonTransactionView::from(child),
            parents: vec![JsonTransactionView::from(parent)],
        }
    }

    #[test]
    fn offline_post_quantum_signing_authenticates_parents_and_signature() {
        let key = PostQuantumKey::generate().unwrap();
        let package = package(&key);
        assert!(!package.review().unwrap().signed);
        assert!(matches!(
            package.signed_transaction(),
            Err(OfflinePostQuantumError::Unsigned)
        ));
        let signed = package.sign(&key).unwrap();
        assert!(signed.review().unwrap().signed);
        assert_eq!(
            signed.signed_transaction().unwrap().hash,
            package.transaction.hash
        );

        let mut tampered = package.clone();
        tampered.parents[0].inner.outputs[0].capacity = 1u64.into();
        assert!(matches!(
            tampered.review(),
            Err(OfflinePostQuantumError::Offline(OfflineError::HashMismatch))
        ));
        let mut tampered = package.clone();
        tampered.fee_shannons += 1;
        assert!(matches!(
            tampered.review(),
            Err(OfflinePostQuantumError::AmountMismatch)
        ));
        let mut tampered = signed;
        let tx = checked_view(&tampered.transaction).unwrap();
        let first = WitnessArgs::from_slice(&tx.witnesses().get(0).unwrap().raw_data()).unwrap();
        let mut lock = first.lock().to_opt().unwrap().raw_data().to_vec();
        let last = lock.len() - 1;
        lock[last] ^= 1;
        let witness = first
            .as_builder()
            .lock(Some(Bytes::from(lock)).pack())
            .build();
        tampered.transaction.inner.witnesses[0] = witness.as_bytes().pack().into();
        assert!(matches!(
            tampered.review(),
            Err(OfflinePostQuantumError::InvalidSignature)
        ));
    }
}
