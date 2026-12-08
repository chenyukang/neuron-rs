//! CKB_TX_MESSAGE_ALL for the deployed SLH-DSA lock.
//!
//! This follows the lock's `ckb-fips205-utils` message generator. Resolved
//! input cells must correspond, in order, to the transaction inputs.

use crate::{
    DescriptorNetwork, PostQuantumKey, PreparedTransfer, SignedTransfer,
    post_quantum::PostQuantumError,
};
use blake2b_ref::Blake2bBuilder;
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::traits::{DefaultTransactionDependencyProvider, TransactionDependencyProvider};
use ckb_sdk::types::Address;
use ckb_types::bytes::Bytes;
use ckb_types::core::TransactionView;
use ckb_types::packed::{CellOutput, Script, WitnessArgs};
use ckb_types::prelude::*;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PostQuantumTransactionError {
    #[error("Resolved input cells do not match the transaction input count")]
    InputCount,
    #[error("No transaction inputs use the requested post-quantum lock")]
    UnknownScriptGroup,
    #[error("The first script-group witness is missing or is not WitnessArgs")]
    InvalidFirstWitness,
    #[error("A cell or witness is too large for CKB_TX_MESSAGE_ALL")]
    LengthOverflow,
    #[error("The post-quantum key does not control the selected script lock")]
    WrongKey,
    #[error("The first script-group witness already contains a lock value")]
    ExistingLock,
    #[error("Could not sign the post-quantum transaction: {0}")]
    Signing(#[from] PostQuantumError),
    #[error("Could not resolve a post-quantum transaction input: {0}")]
    InputLookup(String),
}

/// Sign a reviewed plan using the separate post-quantum key vault. This does
/// not submit the transaction or prove that a CKB node accepts the script.
pub fn sign_prepared_post_quantum_transfer(
    prepared: PreparedTransfer,
    key: &PostQuantumKey,
    sender_address: &str,
    node_url: &str,
) -> Result<SignedTransfer, PostQuantumTransactionError> {
    let address =
        Address::from_str(sender_address).map_err(|_| PostQuantumTransactionError::WrongKey)?;
    let lock = Script::from(&address);
    let provider = DefaultTransactionDependencyProvider::new(node_url, 10);
    sign_prepared_with_provider(prepared, key, &lock, &provider)
}

pub(crate) fn sign_prepared_with_provider(
    prepared: PreparedTransfer,
    key: &PostQuantumKey,
    lock: &Script,
    provider: &dyn TransactionDependencyProvider,
) -> Result<SignedTransfer, PostQuantumTransactionError> {
    let mut inputs = Vec::with_capacity(prepared.unsigned.inputs().len());
    for input in prepared.unsigned.inputs() {
        let outpoint = input.previous_output();
        let output = provider
            .get_cell(&outpoint)
            .map_err(|error| PostQuantumTransactionError::InputLookup(error.to_string()))?;
        let data = provider
            .get_cell_data(&outpoint)
            .map_err(|error| PostQuantumTransactionError::InputLookup(error.to_string()))?;
        inputs.push((output, data));
    }
    let signed = sign_transaction(&prepared.unsigned, &inputs, lock, key)?;
    Ok(SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

pub fn sign_transaction(
    tx: &TransactionView,
    inputs: &[(CellOutput, Bytes)],
    group_lock: &Script,
    key: &PostQuantumKey,
) -> Result<TransactionView, PostQuantumTransactionError> {
    let controlled = [DescriptorNetwork::Mainnet, DescriptorNetwork::Testnet]
        .into_iter()
        .any(|network| {
            key.descriptor(network)
                .and_then(|descriptor| descriptor.post_quantum_address().map_err(Into::into))
                .ok()
                .and_then(|address| Address::from_str(&address).ok())
                .is_some_and(|address| Script::from(&address) == *group_lock)
        });
    if !controlled {
        return Err(PostQuantumTransactionError::WrongKey);
    }
    if tx.inputs().len() != inputs.len() {
        return Err(PostQuantumTransactionError::InputCount);
    }
    let index = inputs
        .iter()
        .position(|(output, _)| output.lock() == *group_lock)
        .ok_or(PostQuantumTransactionError::UnknownScriptGroup)?;
    let witness_bytes = tx
        .witnesses()
        .get(index)
        .ok_or(PostQuantumTransactionError::InvalidFirstWitness)?
        .raw_data();
    let witness = WitnessArgs::from_slice(&witness_bytes)
        .map_err(|_| PostQuantumTransactionError::InvalidFirstWitness)?;
    if witness.lock().to_opt().is_some() {
        return Err(PostQuantumTransactionError::ExistingLock);
    }
    let digest = message_all(tx, inputs, group_lock)?;
    let signature = key.sign_message(&digest)?;
    let mut lock_data = Vec::with_capacity(5 + key.public_bytes().len() + signature.len());
    lock_data.extend_from_slice(&[0x80, 0x01, 0x01, 0x01, 0x63]);
    lock_data.extend_from_slice(&key.public_bytes());
    lock_data.extend_from_slice(signature.as_ref());
    let signed_witness = witness
        .as_builder()
        .lock(Some(Bytes::from(lock_data)).pack())
        .build();
    let mut witnesses: Vec<_> = tx.witnesses().into_iter().collect();
    witnesses[index] = signed_witness.as_bytes().pack();
    Ok(tx
        .clone()
        .as_advanced_builder()
        .set_witnesses(witnesses)
        .build())
}

pub fn message_all(
    tx: &TransactionView,
    inputs: &[(CellOutput, Bytes)],
    group_lock: &Script,
) -> Result<[u8; 32], PostQuantumTransactionError> {
    if tx.inputs().len() != inputs.len() {
        return Err(PostQuantumTransactionError::InputCount);
    }
    let group: Vec<usize> = inputs
        .iter()
        .enumerate()
        .filter_map(|(i, (output, _))| (output.lock() == *group_lock).then_some(i))
        .collect();
    let Some(&first_index) = group.first() else {
        return Err(PostQuantumTransactionError::UnknownScriptGroup);
    };
    let first_bytes = tx
        .witnesses()
        .get(first_index)
        .ok_or(PostQuantumTransactionError::InvalidFirstWitness)?
        .raw_data();
    let first = WitnessArgs::from_slice(&first_bytes)
        .map_err(|_| PostQuantumTransactionError::InvalidFirstWitness)?;

    let mut hash = Blake2bBuilder::new(32)
        .personal(b"ckb-sphincs+-msg")
        .build();
    hash.update(tx.hash().as_slice());
    for (output, data) in inputs {
        hash.update(output.as_slice());
        hash_len_and_data(&mut hash, data)?;
    }
    hash_len_and_data(&mut hash, first.input_type().as_slice())?;
    hash_len_and_data(&mut hash, first.output_type().as_slice())?;
    for i in group.into_iter().skip(1) {
        if let Some(witness) = tx.witnesses().get(i) {
            hash_len_and_data(&mut hash, &witness.raw_data())?;
        }
    }
    for witness in tx.witnesses().into_iter().skip(tx.inputs().len()) {
        hash_len_and_data(&mut hash, &witness.raw_data())?;
    }
    let mut digest = [0u8; 32];
    hash.finalize(&mut digest);
    Ok(digest)
}

fn hash_len_and_data(
    hash: &mut blake2b_ref::Blake2b,
    data: &[u8],
) -> Result<(), PostQuantumTransactionError> {
    let length =
        u32::try_from(data.len()).map_err(|_| PostQuantumTransactionError::LengthOverflow)?;
    hash.update(&length.to_le_bytes());
    hash.update(data);
    Ok(())
}
