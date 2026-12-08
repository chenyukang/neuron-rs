//! Neuron-compatible personal message signatures for standard secp256k1 locks.

use crate::{Branch, SignError};
use base64::Engine as _;
use blake2b_ref::Blake2bBuilder;
use ckb_sdk::constants::SIGHASH_TYPE_HASH;
use ckb_sdk::types::{Address, AddressPayload, NetworkType};
use ckb_types::core::ScriptHashType;
use ckb_types::packed::Script;
use ckb_types::prelude::*;
use secp256k1::ecdsa::{RecoverableSignature, RecoveryId};
use secp256k1::{Message, Secp256k1};
use std::str::FromStr;
use thiserror::Error;

const MESSAGE_PREFIX: &[u8] = b"Nervos Message:";
const CKB_HASH_PERSONALIZATION: &[u8; 16] = b"ckb-default-hash";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageSignatureFormat {
    Current,
    Legacy,
}

#[derive(Debug, Error)]
pub enum MessageError {
    #[error("Message address is invalid")]
    InvalidAddress,
    #[error("Message signing requires a standard secp256k1 address")]
    UnsupportedLock,
    #[error("The recovery phrase does not control the requested address")]
    WrongSigner,
    #[error("Message signature must be 65 bytes of recoverable ECDSA data")]
    InvalidSignature,
    #[error("Could not derive a message signing key: {0}")]
    Derive(#[from] SignError),
}

/// Sign with Neuron's current recoverable ECDSA message format.
/// The output is `0x` followed by compact r/s and one recovery-id byte.
pub fn sign_neuron_message(
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    address: &str,
    text: &str,
) -> Result<String, MessageError> {
    let key = crate::signing::derive_key(phrase, branch, index)?;
    sign_with_key(key, network, address, text)
}

/// Sign the same Neuron format using an imported master extended key.
pub fn sign_neuron_message_from_master(
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    address: &str,
    text: &str,
) -> Result<String, MessageError> {
    let key = crate::signing::derive_key_from_master(master, branch, index)?;
    sign_with_key(key, network, address, text)
}

fn sign_with_key(
    key: secp256k1::SecretKey,
    network: NetworkType,
    address: &str,
    text: &str,
) -> Result<String, MessageError> {
    let target = parse_standard_address(address)?;
    if target.network() != network {
        return Err(MessageError::InvalidAddress);
    }
    let secp = Secp256k1::new();
    let public = secp256k1::PublicKey::from_secret_key(&secp, &key);
    let derived = Address::new(network, AddressPayload::from_pubkey(&public), true);
    if Script::from(&derived) != Script::from(&target) {
        return Err(MessageError::WrongSigner);
    }
    let message = Message::from_digest(message_hash(text, true));
    let (recovery, compact) = secp
        .sign_ecdsa_recoverable(&message, &key)
        .serialize_compact();
    let mut encoded = [0u8; 65];
    encoded[..64].copy_from_slice(&compact);
    encoded[64] = i32::from(recovery) as u8;
    Ok(format!("0x{}", hex::encode(encoded)))
}

/// Verify a current hex signature or Neuron's older base64 signature.
/// A valid signature for another message or address returns `Ok(None)`.
pub fn verify_neuron_message(
    address: &str,
    text: &str,
    signature: &str,
) -> Result<Option<MessageSignatureFormat>, MessageError> {
    let address = parse_standard_address(address)?;
    let (bytes, format) = if let Some(hex) = signature.strip_prefix("0x") {
        (
            hex::decode(hex).map_err(|_| MessageError::InvalidSignature)?,
            MessageSignatureFormat::Current,
        )
    } else {
        (
            base64::engine::general_purpose::STANDARD
                .decode(signature)
                .map_err(|_| MessageError::InvalidSignature)?,
            MessageSignatureFormat::Legacy,
        )
    };
    let encoded: [u8; 65] = bytes
        .try_into()
        .map_err(|_| MessageError::InvalidSignature)?;
    let recovery =
        RecoveryId::try_from(i32::from(encoded[64])).map_err(|_| MessageError::InvalidSignature)?;
    let signature = RecoverableSignature::from_compact(&encoded[..64], recovery)
        .map_err(|_| MessageError::InvalidSignature)?;
    let digest = message_hash(text, format == MessageSignatureFormat::Current);
    let public = match Secp256k1::new().recover_ecdsa(&Message::from_digest(digest), &signature) {
        Ok(public) => public,
        Err(_) => return Ok(None),
    };
    let payload = AddressPayload::from_pubkey(&public);
    let recovered = Address::new(address.network(), payload, true);
    Ok((Script::from(&address) == Script::from(&recovered)).then_some(format))
}

fn parse_standard_address(value: &str) -> Result<Address, MessageError> {
    let address = Address::from_str(value).map_err(|_| MessageError::InvalidAddress)?;
    let script = Script::from(&address);
    if script.code_hash() != SIGHASH_TYPE_HASH.pack()
        || script.hash_type() != ScriptHashType::Type.into()
        || script.args().raw_data().len() != 20
    {
        return Err(MessageError::UnsupportedLock);
    }
    Ok(address)
}

fn message_hash(text: &str, prefixed: bool) -> [u8; 32] {
    let mut digest = [0u8; 32];
    let mut hasher = Blake2bBuilder::new(32)
        .personal(CKB_HASH_PERSONALIZATION)
        .build();
    if prefixed {
        hasher.update(MESSAGE_PREFIX);
    }
    hasher.update(text.as_bytes());
    hasher.finalize(&mut digest);
    digest
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    const ADDRESS: &str = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft";
    const OTHER_ADDRESS: &str = "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqdc6cuqhv36wqkdhcxma8he7uxjdgrevjqk6nqxy";

    #[test]
    fn current_digest_matches_independent_blake2b_fixture() {
        assert_eq!(
            hex::encode(message_hash("hello", true)),
            "b0b1e8d9bf460ea3d4ad088e50f117b0b43aa414108f92841ce3e11e2ea1366e"
        );
    }

    #[test]
    fn signs_and_verifies_current_message_for_exact_address() {
        let signature = sign_neuron_message(
            PHRASE,
            Branch::Receiving,
            0,
            NetworkType::Mainnet,
            ADDRESS,
            "hello",
        )
        .unwrap();
        assert_eq!(signature.len(), 132);
        let master: [u8; 64] = hex::decode("1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e")
            .unwrap().try_into().unwrap();
        assert_eq!(
            signature,
            sign_neuron_message_from_master(
                &master,
                Branch::Receiving,
                0,
                NetworkType::Mainnet,
                ADDRESS,
                "hello"
            )
            .unwrap()
        );
        // Produced independently by @ckb-lumos/lumos 0.23.0 from the
        // public BIP-39 fixture phrase and Neuron's message hash routine.
        assert_eq!(
            signature,
            "0xacf94c22dbed591747baecc105b13d4ac81b40eed36201fc95034227c7c92e2d79d37d943c53bfebabba94713fab76f22b810752368d95d47b5294b41d6849ce00"
        );
        assert_eq!(
            verify_neuron_message(ADDRESS, "hello", &signature).unwrap(),
            Some(MessageSignatureFormat::Current)
        );
        assert_eq!(
            verify_neuron_message(ADDRESS, "other", &signature).unwrap(),
            None
        );
        assert_eq!(
            verify_neuron_message(OTHER_ADDRESS, "hello", &signature).unwrap(),
            None
        );
        assert!(matches!(
            sign_neuron_message(
                PHRASE,
                Branch::Receiving,
                0,
                NetworkType::Mainnet,
                OTHER_ADDRESS,
                "hello"
            ),
            Err(MessageError::WrongSigner)
        ));
    }

    #[test]
    fn verifies_legacy_base64_signature_with_unprefixed_digest() {
        let key = crate::signing::derive_key(PHRASE, Branch::Receiving, 0).unwrap();
        let signature = Secp256k1::new()
            .sign_ecdsa_recoverable(&Message::from_digest(message_hash("legacy", false)), &key);
        let (recovery, compact) = signature.serialize_compact();
        let mut bytes = compact.to_vec();
        bytes.push(i32::from(recovery) as u8);
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        assert_eq!(
            verify_neuron_message(ADDRESS, "legacy", &encoded).unwrap(),
            Some(MessageSignatureFormat::Legacy)
        );
    }
}
