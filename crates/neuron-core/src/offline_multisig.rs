//! Portable testnet multisig CKB transfer packages. Parent transactions prove
//! the contents of referenced cells, but only a synced node can prove liveness.

use crate::multisig::{MultisigPolicy, pinned_dep};
use crate::offline::{OfflineError, checked_view, fetch_parents};
use crate::transfer::is_standard_sighash_lock;
use crate::{Branch, DescriptorNetwork, MultisigError, PreparedTransfer, SignError};
use blake2b_ref::Blake2bBuilder;
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::traits::{SecpCkbRawKeySigner, Signer};
use ckb_sdk::types::{Address, NetworkType, ScriptGroup};
use ckb_sdk::unlock::generate_message;
use ckb_types::H256;
use ckb_types::bytes::Bytes;
use ckb_types::core::{Capacity, DepType, TransactionView};
use ckb_types::packed::{Script, WitnessArgs};
use ckb_types::prelude::*;
use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use thiserror::Error;

const VERSION: u8 = 1;
const MAX_INPUTS: usize = 100;
const MAX_FEE_SHANNONS: u64 = 100_000_000;

#[derive(Debug, Error)]
pub enum OfflineMultisigError {
    #[error("Offline multisig signing is limited to testnet")]
    MainnetDisabled,
    #[error("Invalid or unsupported offline multisig package")]
    InvalidPackage,
    #[error("The package contains an unsafe multisig transaction")]
    UnsafeTransaction,
    #[error("The package contains an unsafe or missing parent input")]
    UnsafeInput,
    #[error("The package's amount or fee does not match its transaction")]
    AmountMismatch,
    #[error("A multisig signature is malformed, out of order, or invalid")]
    InvalidSignature,
    #[error("This signer has already signed the package")]
    AlreadySigned,
    #[error("This signer is not in the multisig policy")]
    UnknownSigner,
    #[error("The policy threshold and required signers are not yet satisfied")]
    Incomplete,
    #[error(transparent)]
    Offline(#[from] OfflineError),
    #[error(transparent)]
    Multisig(#[from] MultisigError),
    #[error(transparent)]
    Derive(#[from] SignError),
    #[error("Could not sign multisig package: {0}")]
    Sign(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineMultisigPackage {
    pub version: u8,
    pub network: DescriptorNetwork,
    pub policy: MultisigPolicy,
    pub sender: String,
    pub receiver: String,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub transaction: JsonTransactionView,
    pub parents: Vec<JsonTransactionView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflineMultisigReview {
    pub network: DescriptorNetwork,
    pub sender: String,
    pub receiver: String,
    pub amount_shannons: u64,
    pub fee_shannons: u64,
    pub transaction_hash: H256,
    pub input_count: usize,
    pub signed_by: Vec<String>,
    pub threshold: u8,
    pub complete: bool,
}

struct Verified {
    tx: TransactionView,
    signatures: Vec<(usize, [u8; 65])>,
    review: OfflineMultisigReview,
}

pub fn create_offline_multisig_package(
    prepared: &PreparedTransfer,
    network: DescriptorNetwork,
    policy: &MultisigPolicy,
    receiver: &str,
    amount_shannons: u64,
    node_url: &str,
) -> Result<OfflineMultisigPackage, OfflineMultisigError> {
    if network != DescriptorNetwork::Testnet {
        return Err(OfflineMultisigError::MainnetDisabled);
    }
    let transaction = prepared.transaction();
    let package = OfflineMultisigPackage {
        version: VERSION,
        network,
        policy: policy.clone(),
        sender: policy.address(NetworkType::Testnet)?,
        receiver: receiver.to_owned(),
        amount_shannons,
        fee_shannons: prepared.fee_shannons,
        parents: fetch_parents(&transaction, node_url)?,
        transaction,
    };
    package.review()?;
    Ok(package)
}

impl OfflineMultisigPackage {
    pub fn review(&self) -> Result<OfflineMultisigReview, OfflineMultisigError> {
        Ok(self.verify()?.review)
    }

    pub fn complete_transaction(&self) -> Result<JsonTransactionView, OfflineMultisigError> {
        let verified = self.verify()?;
        if !verified.review.complete {
            return Err(OfflineMultisigError::Incomplete);
        }
        Ok(self.transaction.clone())
    }

    pub fn sign_with_mnemonic(
        &self,
        phrase: &str,
        branch: Branch,
        index: u32,
    ) -> Result<Self, OfflineMultisigError> {
        let key = crate::signing::derive_key(phrase, branch, index)?;
        self.sign_with_key(key)
    }

    pub fn sign_with_master(
        &self,
        master: &[u8; 64],
        branch: Branch,
        index: u32,
    ) -> Result<Self, OfflineMultisigError> {
        let key = crate::signing::derive_key_from_master(master, branch, index)?;
        self.sign_with_key(key)
    }

    fn sign_with_key(&self, key: secp256k1::SecretKey) -> Result<Self, OfflineMultisigError> {
        let verified = self.verify()?;
        let signer = SecpCkbRawKeySigner::new_with_secret_keys(vec![key]);
        let config = self.policy.sdk_config()?;
        let signer_index = config
            .sighash_addresses()
            .iter()
            .position(|id| signer.match_id(id.as_bytes()))
            .ok_or(OfflineMultisigError::UnknownSigner)?;
        if verified
            .signatures
            .iter()
            .any(|(index, _)| *index == signer_index)
        {
            return Err(OfflineMultisigError::AlreadySigned);
        }
        if verified.signatures.len() >= usize::from(self.policy.threshold) {
            return Err(OfflineMultisigError::Incomplete);
        }
        let (message, _) = signing_message(&verified.tx, &self.policy)?;
        let signature = signer
            .sign(
                config.sighash_addresses()[signer_index].as_bytes(),
                message.as_ref(),
                true,
                &verified.tx,
            )
            .map_err(|error| OfflineMultisigError::Sign(error.to_string()))?;
        let mut bytes = [0u8; 65];
        bytes.copy_from_slice(&signature);
        let mut signatures = verified.signatures;
        signatures.push((signer_index, bytes));
        signatures.sort_by_key(|(index, _)| *index);
        if signatures.len() == usize::from(self.policy.threshold)
            && (0..usize::from(self.policy.require_first))
                .any(|index| !signatures.iter().any(|(signed, _)| *signed == index))
        {
            return Err(OfflineMultisigError::Incomplete);
        }
        let mut lock = self.policy.witness_data()?;
        for (_, signature) in &signatures {
            lock.extend_from_slice(signature);
        }
        lock.resize(
            lock.len() + 65 * (usize::from(self.policy.threshold) - signatures.len()),
            0,
        );
        let mut witnesses: Vec<_> = verified.tx.witnesses().into_iter().collect();
        let first = WitnessArgs::from_slice(&witnesses[0].raw_data())
            .map_err(|_| OfflineMultisigError::UnsafeTransaction)?;
        witnesses[0] = first
            .as_builder()
            .lock(Some(Bytes::from(lock)).pack())
            .build()
            .as_bytes()
            .pack();
        let signed = verified
            .tx
            .as_advanced_builder()
            .set_witnesses(witnesses)
            .build();
        let mut next = self.clone();
        next.transaction = JsonTransactionView::from(signed);
        next.review()?;
        Ok(next)
    }

    fn verify(&self) -> Result<Verified, OfflineMultisigError> {
        if self.version != VERSION {
            return Err(OfflineMultisigError::InvalidPackage);
        }
        if self.network != DescriptorNetwork::Testnet {
            return Err(OfflineMultisigError::MainnetDisabled);
        }
        self.policy.validate()?;
        if self.sender != self.policy.address(NetworkType::Testnet)? {
            return Err(OfflineMultisigError::InvalidPackage);
        }
        let receiver =
            Address::from_str(&self.receiver).map_err(|_| OfflineMultisigError::InvalidPackage)?;
        let receiver_lock = Script::from(&receiver);
        if receiver.network() != NetworkType::Testnet || !is_standard_sighash_lock(&receiver_lock) {
            return Err(OfflineMultisigError::UnsafeTransaction);
        }
        let sender_lock = Script::from(
            &Address::from_str(&self.sender).map_err(|_| OfflineMultisigError::InvalidPackage)?,
        );
        let tx = checked_view(&self.transaction)?;
        let inputs = tx.inputs();
        let outputs = tx.outputs();
        if inputs.is_empty()
            || inputs.len() > MAX_INPUTS
            || !(1..=2).contains(&outputs.len())
            || tx.version() != 0u32
            || !tx.header_deps().is_empty()
            || tx.outputs_data().len() != outputs.len()
            || tx
                .outputs_data()
                .into_iter()
                .any(|data| !data.raw_data().is_empty())
        {
            return Err(OfflineMultisigError::UnsafeTransaction);
        }
        let (dep_hash, dep_index) = pinned_dep(NetworkType::Testnet, self.policy.version)?;
        let deps = tx.cell_deps();
        if deps.len() != 1
            || deps.get(0).is_none_or(|dep| {
                let index: u32 = dep.out_point().index().unpack();
                dep.dep_type() != DepType::DepGroup.into()
                    || dep.out_point().tx_hash().as_slice() != dep_hash.as_bytes()
                    || index != dep_index
            })
        {
            return Err(OfflineMultisigError::UnsafeTransaction);
        }
        let first = outputs
            .get(0)
            .ok_or(OfflineMultisigError::UnsafeTransaction)?;
        let first_capacity: u64 = first.capacity().unpack();
        if self.amount_shannons == 0
            || first.lock() != receiver_lock
            || first.type_().to_opt().is_some()
            || first_capacity != self.amount_shannons
            || first
                .occupied_capacity(Capacity::zero())
                .map_err(|_| OfflineMultisigError::UnsafeTransaction)?
                .as_u64()
                > first_capacity
        {
            return Err(OfflineMultisigError::AmountMismatch);
        }
        if outputs.len() == 2 {
            let change = outputs
                .get(1)
                .ok_or(OfflineMultisigError::UnsafeTransaction)?;
            let change_capacity: u64 = change.capacity().unpack();
            if change.lock() != sender_lock
                || change.type_().to_opt().is_some()
                || change
                    .occupied_capacity(Capacity::zero())
                    .map_err(|_| OfflineMultisigError::UnsafeTransaction)?
                    .as_u64()
                    > change_capacity
            {
                return Err(OfflineMultisigError::UnsafeTransaction);
            }
        }
        let witnesses = tx.witnesses();
        if witnesses.len() != inputs.len()
            || witnesses
                .into_iter()
                .skip(1)
                .any(|w| !w.raw_data().is_empty())
        {
            return Err(OfflineMultisigError::UnsafeTransaction);
        }
        let first_witness = WitnessArgs::from_slice(
            &tx.witnesses()
                .get(0)
                .ok_or(OfflineMultisigError::UnsafeTransaction)?
                .raw_data(),
        )
        .map_err(|_| OfflineMultisigError::UnsafeTransaction)?;
        if first_witness.input_type().to_opt().is_some()
            || first_witness.output_type().to_opt().is_some()
        {
            return Err(OfflineMultisigError::UnsafeTransaction);
        }
        let lock = first_witness
            .lock()
            .to_opt()
            .ok_or(OfflineMultisigError::UnsafeTransaction)?
            .raw_data();
        let config = self.policy.witness_data()?;
        if lock.len() != config.len() + usize::from(self.policy.threshold) * 65
            || !lock.starts_with(&config)
        {
            return Err(OfflineMultisigError::UnsafeTransaction);
        }
        let mut parents = HashMap::new();
        for parent in &self.parents {
            if parents
                .insert(parent.hash.clone(), checked_view(parent)?)
                .is_some()
            {
                return Err(OfflineMultisigError::UnsafeInput);
            }
        }
        let mut referenced = HashSet::new();
        let mut outpoints = HashSet::new();
        let mut input_capacity = 0u64;
        for input in inputs {
            let since: u64 = input.since().unpack();
            if since != 0 {
                return Err(OfflineMultisigError::UnsafeInput);
            }
            let point = input.previous_output();
            if !outpoints.insert(point.clone()) {
                return Err(OfflineMultisigError::UnsafeInput);
            }
            let hash: H256 = point.tx_hash().unpack();
            referenced.insert(hash.clone());
            let parent = parents
                .get(&hash)
                .ok_or(OfflineMultisigError::UnsafeInput)?;
            let index: u32 = point.index().unpack();
            let output = parent
                .output(index as usize)
                .ok_or(OfflineMultisigError::UnsafeInput)?;
            let data = parent
                .outputs_data()
                .get(index as usize)
                .ok_or(OfflineMultisigError::UnsafeInput)?
                .raw_data();
            if output.lock() != sender_lock || output.type_().to_opt().is_some() || !data.is_empty()
            {
                return Err(OfflineMultisigError::UnsafeInput);
            }
            input_capacity = input_capacity
                .checked_add(output.capacity().unpack())
                .ok_or(OfflineMultisigError::AmountMismatch)?;
        }
        if referenced.len() != parents.len() {
            return Err(OfflineMultisigError::UnsafeInput);
        }
        let output_capacity = outputs
            .into_iter()
            .try_fold(0u64, |total, output| {
                total.checked_add(output.capacity().unpack())
            })
            .ok_or(OfflineMultisigError::AmountMismatch)?;
        let fee = input_capacity
            .checked_sub(output_capacity)
            .ok_or(OfflineMultisigError::AmountMismatch)?;
        if fee == 0 || fee > MAX_FEE_SHANNONS || fee != self.fee_shannons {
            return Err(OfflineMultisigError::AmountMismatch);
        }
        let (message, _) = signing_message(&tx, &self.policy)?;
        let digest = secp256k1::Message::from_digest_slice(&message)
            .map_err(|_| OfflineMultisigError::InvalidSignature)?;
        let secp = secp256k1::Secp256k1::new();
        let mut signatures = Vec::new();
        let mut saw_empty = false;
        for chunk in lock[config.len()..].as_chunks::<65>().0 {
            if chunk.iter().all(|byte| *byte == 0) {
                saw_empty = true;
                continue;
            }
            if saw_empty {
                return Err(OfflineMultisigError::InvalidSignature);
            }
            let recid = RecoveryId::try_from(i32::from(chunk[64]))
                .map_err(|_| OfflineMultisigError::InvalidSignature)?;
            let signature = RecoverableSignature::from_compact(&chunk[..64], recid)
                .map_err(|_| OfflineMultisigError::InvalidSignature)?;
            let pubkey = secp
                .recover_ecdsa(&digest, &signature)
                .map_err(|_| OfflineMultisigError::InvalidSignature)?;
            let hash = signer_hash(&pubkey);
            let index = self
                .policy
                .signer_blake160s
                .iter()
                .position(|id| {
                    hex::decode(id.trim_start_matches("0x")).ok().as_deref()
                        == Some(hash.as_slice())
                })
                .ok_or(OfflineMultisigError::InvalidSignature)?;
            if signatures
                .last()
                .is_some_and(|(previous, _)| index <= *previous)
            {
                return Err(OfflineMultisigError::InvalidSignature);
            }
            let mut bytes = [0u8; 65];
            bytes.copy_from_slice(chunk);
            signatures.push((index, bytes));
        }
        let complete = signatures.len() == usize::from(self.policy.threshold)
            && (0..usize::from(self.policy.require_first))
                .all(|index| signatures.iter().any(|(signed, _)| *signed == index));
        let review = OfflineMultisigReview {
            network: self.network,
            sender: self.sender.clone(),
            receiver: self.receiver.clone(),
            amount_shannons: self.amount_shannons,
            fee_shannons: fee,
            transaction_hash: self.transaction.hash.clone(),
            input_count: tx.inputs().len(),
            signed_by: signatures
                .iter()
                .map(|(index, _)| self.policy.signer_blake160s[*index].clone())
                .collect(),
            threshold: self.policy.threshold,
            complete,
        };
        Ok(Verified {
            tx,
            signatures,
            review,
        })
    }
}

fn signing_message(
    tx: &TransactionView,
    policy: &MultisigPolicy,
) -> Result<(Bytes, ScriptGroup), OfflineMultisigError> {
    let sender = policy.address(NetworkType::Testnet)?;
    let lock = Script::from(
        &Address::from_str(&sender).map_err(|_| OfflineMultisigError::InvalidPackage)?,
    );
    let mut group = ScriptGroup::from_lock_script(&lock);
    group.input_indices = (0..tx.inputs().len()).collect();
    let mut zero_lock = policy.witness_data()?;
    zero_lock.resize(zero_lock.len() + usize::from(policy.threshold) * 65, 0);
    let message = generate_message(tx, &group, Bytes::from(zero_lock))
        .map_err(|error| OfflineMultisigError::Sign(error.to_string()))?;
    Ok((message, group))
}

fn signer_hash(key: &secp256k1::PublicKey) -> [u8; 20] {
    let mut hash = [0u8; 32];
    let mut blake = Blake2bBuilder::new(32)
        .personal(b"ckb-default-hash")
        .build();
    blake.update(&key.serialize());
    blake.finalize(&mut hash);
    let mut short = [0u8; 20];
    short.copy_from_slice(&hash[..20]);
    short
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MultisigVersion, NeuronAccount};
    use ckb_types::core::TransactionBuilder;
    use ckb_types::packed::{CellDep, CellInput, CellOutput, OutPoint};

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    fn package(require_first: u8, threshold: u8) -> OfflineMultisigPackage {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let addresses = [0, 1].map(|index| {
            account
                .address(Branch::Receiving, index, NetworkType::Testnet)
                .unwrap()
        });
        let policy = MultisigPolicy::from_signer_addresses(
            MultisigVersion::V2,
            require_first,
            threshold,
            NetworkType::Testnet,
            &addresses,
        )
        .unwrap();
        let sender = policy.address(NetworkType::Testnet).unwrap();
        let receiver = account
            .address(Branch::Receiving, 2, NetworkType::Testnet)
            .unwrap();
        let sender_lock = Script::from(&Address::from_str(&sender).unwrap());
        let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
        let parent = TransactionBuilder::default()
            .output(
                CellOutput::new_builder()
                    .capacity(20_000_000_000u64)
                    .lock(sender_lock.clone())
                    .build(),
            )
            .output_data(Bytes::new().pack())
            .build();
        let (dep_hash, dep_index) = pinned_dep(NetworkType::Testnet, policy.version).unwrap();
        let dep = CellDep::new_builder()
            .out_point(
                OutPoint::new_builder()
                    .tx_hash(dep_hash.pack())
                    .index(dep_index)
                    .build(),
            )
            .dep_type(DepType::DepGroup)
            .build();
        let config = policy.sdk_config().unwrap();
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
            .witness(config.placeholder_witness().as_bytes().pack())
            .build();
        OfflineMultisigPackage {
            version: VERSION,
            network: DescriptorNetwork::Testnet,
            policy,
            sender,
            receiver,
            amount_shannons: 10_000_000_000,
            fee_shannons: 500,
            transaction: JsonTransactionView::from(child),
            parents: vec![JsonTransactionView::from(parent)],
        }
    }

    #[test]
    fn separate_signers_complete_in_reverse_order() {
        let package = package(1, 2);
        assert!(!package.review().unwrap().complete);
        assert!(matches!(
            package.complete_transaction(),
            Err(OfflineMultisigError::Incomplete)
        ));
        let second = package
            .sign_with_mnemonic(PHRASE, Branch::Receiving, 1)
            .unwrap();
        assert_eq!(second.review().unwrap().signed_by.len(), 1);
        assert!(!second.review().unwrap().complete);
        let first = second
            .sign_with_mnemonic(PHRASE, Branch::Receiving, 0)
            .unwrap();
        assert!(first.review().unwrap().complete);
        assert_eq!(
            first.complete_transaction().unwrap().hash,
            package.transaction.hash
        );
        assert!(matches!(
            first.sign_with_mnemonic(PHRASE, Branch::Receiving, 0),
            Err(OfflineMultisigError::AlreadySigned)
        ));
    }

    #[test]
    fn tampered_policy_parent_fee_and_signature_are_rejected() {
        let package = package(0, 2);
        let mut tampered = package.clone();
        tampered.fee_shannons += 1;
        assert!(matches!(
            tampered.review(),
            Err(OfflineMultisigError::AmountMismatch)
        ));
        let mut tampered = package.clone();
        tampered.parents[0].inner.outputs[0].capacity = 1u64.into();
        assert!(matches!(
            tampered.review(),
            Err(OfflineMultisigError::Offline(OfflineError::HashMismatch))
        ));
        let mut tampered = package.clone();
        tampered.policy.require_first = 1;
        assert!(tampered.review().is_err());
        let mut tampered = package
            .sign_with_mnemonic(PHRASE, Branch::Receiving, 0)
            .unwrap();
        let mut witness = WitnessArgs::from_slice(
            &checked_view(&tampered.transaction)
                .unwrap()
                .witnesses()
                .get(0)
                .unwrap()
                .raw_data(),
        )
        .unwrap();
        let mut lock = witness.lock().to_opt().unwrap().raw_data().to_vec();
        let signature_start = lock.len() - 65 * 2;
        lock[signature_start] ^= 1;
        witness = witness
            .as_builder()
            .lock(Some(Bytes::from(lock)).pack())
            .build();
        tampered.transaction.inner.witnesses[0] = witness.as_bytes().pack().into();
        assert!(tampered.review().is_err());
    }

    #[test]
    fn required_signer_cannot_be_bypassed_at_threshold() {
        let package = package(1, 1);
        assert!(matches!(
            package.sign_with_mnemonic(PHRASE, Branch::Receiving, 1),
            Err(OfflineMultisigError::Incomplete)
        ));
        assert!(
            package
                .sign_with_mnemonic(PHRASE, Branch::Receiving, 0)
                .unwrap()
                .review()
                .unwrap()
                .complete
        );
    }
}
