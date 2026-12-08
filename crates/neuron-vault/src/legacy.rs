//! Read-only decoding of Neuron's Lumos v3 keystore. Importing a master key
//! does not recreate a mnemonic and requires a separate backup decision.

use aes::Aes128;
use ctr::cipher::{KeyIvInit, StreamCipher};
use scrypt::{Params, scrypt};
use serde::Deserialize;
use sha3::{Digest, Keccak256};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use subtle::ConstantTimeEq;
use thiserror::Error;
use zeroize::Zeroizing;

const MAX_KEYSTORE_BYTES: u64 = 16 * 1024;
const MAX_PASSWORD_BYTES: usize = 1024 * 1024;

#[derive(Debug, Error)]
pub enum LegacyKeystoreError {
    #[error("Legacy keystore file operation failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("Legacy keystore is too large")]
    FileTooLarge,
    #[error("Unsupported or malformed Neuron keystore")]
    InvalidFormat,
    #[error("CKB CLI keystores do not contain a Neuron extended master key")]
    CkbCliKey,
    #[error("Legacy keystore password is too long")]
    PasswordTooLong,
    #[error("Incorrect legacy keystore password or damaged file")]
    AuthenticationFailed,
    #[error("Could not derive the legacy keystore key")]
    KeyDerivation,
}

#[derive(Deserialize)]
struct Envelope {
    version: u32,
    crypto: Crypto,
    origin: Option<String>,
}

#[derive(Deserialize)]
struct Crypto {
    ciphertext: String,
    cipherparams: CipherParams,
    cipher: String,
    kdf: String,
    kdfparams: KdfParams,
    mac: String,
}

#[derive(Deserialize)]
struct CipherParams {
    iv: String,
}

#[derive(Deserialize)]
struct KdfParams {
    dklen: u32,
    salt: String,
    n: u32,
    r: u32,
    p: u32,
}

/// Decrypt exactly the 32-byte BIP-32 master private key and 32-byte chain code.
/// Scrypt parameters are bounded before allocation to avoid hostile JSON
/// exhausting memory or CPU. The caller must keep the returned bytes private.
pub fn read_legacy_master_key(
    path: &Path,
    password: &str,
) -> Result<Zeroizing<[u8; 64]>, LegacyKeystoreError> {
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(LegacyKeystoreError::PasswordTooLong);
    }
    let mut file = File::open(path)?;
    if file.metadata()?.len() > MAX_KEYSTORE_BYTES {
        return Err(LegacyKeystoreError::FileTooLarge);
    }
    let mut encoded = Vec::new();
    file.by_ref()
        .take(MAX_KEYSTORE_BYTES + 1)
        .read_to_end(&mut encoded)?;
    if encoded.len() as u64 > MAX_KEYSTORE_BYTES {
        return Err(LegacyKeystoreError::FileTooLarge);
    }
    decode_legacy_master_key(&encoded, password)
}

fn decode_legacy_master_key(
    encoded: &[u8],
    password: &str,
) -> Result<Zeroizing<[u8; 64]>, LegacyKeystoreError> {
    let envelope: Envelope =
        serde_json::from_slice(encoded).map_err(|_| LegacyKeystoreError::InvalidFormat)?;
    if envelope.origin.as_deref() == Some("ckb-cli") {
        return Err(LegacyKeystoreError::CkbCliKey);
    }
    let crypto = envelope.crypto;
    let params = crypto.kdfparams;
    if envelope.version != 3
        || crypto.cipher != "aes-128-ctr"
        || crypto.kdf != "scrypt"
        || params.dklen != 32
        || !params.n.is_power_of_two()
        || !(1_024..=262_144).contains(&params.n)
        || !(1..=8).contains(&params.r)
        || !(1..=2).contains(&params.p)
        || params.n as u64 * params.r as u64 > 2_097_152
    {
        return Err(LegacyKeystoreError::InvalidFormat);
    }
    let salt: [u8; 32] = decode_fixed(&params.salt)?;
    let iv: [u8; 16] = decode_fixed(&crypto.cipherparams.iv)?;
    let expected_mac: [u8; 32] = decode_fixed(&crypto.mac)?;
    let mut ciphertext: [u8; 64] = decode_fixed(&crypto.ciphertext)?;
    let scrypt_params = Params::new(params.n.trailing_zeros() as u8, params.r, params.p, 32)
        .map_err(|_| LegacyKeystoreError::InvalidFormat)?;
    let mut derived = Zeroizing::new([0u8; 32]);
    scrypt(password.as_bytes(), &salt, &scrypt_params, &mut derived[..])
        .map_err(|_| LegacyKeystoreError::KeyDerivation)?;
    let mut mac = Keccak256::new();
    mac.update(&derived[16..]);
    mac.update(ciphertext);
    let actual_mac = mac.finalize();
    if !bool::from(expected_mac.ct_eq(actual_mac.as_slice())) {
        return Err(LegacyKeystoreError::AuthenticationFailed);
    }
    let mut cipher = ctr::Ctr128BE::<Aes128>::new((&derived[..16]).into(), (&iv).into());
    cipher.apply_keystream(&mut ciphertext);
    Ok(Zeroizing::new(ciphertext))
}

fn decode_fixed<const N: usize>(text: &str) -> Result<[u8; N], LegacyKeystoreError> {
    let bytes = hex::decode(text).map_err(|_| LegacyKeystoreError::InvalidFormat)?;
    bytes
        .try_into()
        .map_err(|_| LegacyKeystoreError::InvalidFormat)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &[u8] = include_bytes!("../tests/fixtures/legacy-lumos-0.23.json");

    #[test]
    fn decrypts_lumos_keystore_from_public_mnemonic_fixture() {
        let master = decode_legacy_master_key(FIXTURE, "fixture-password").unwrap();
        assert_eq!(master.len(), 64);
        assert_eq!(
            hex::encode(&master[..]),
            "1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e"
        );
        assert!(matches!(
            decode_legacy_master_key(FIXTURE, "wrong-password"),
            Err(LegacyKeystoreError::AuthenticationFailed)
        ));
    }

    #[test]
    fn rejects_hostile_scrypt_parameters_before_derivation() {
        let mut fixture: serde_json::Value = serde_json::from_slice(FIXTURE).unwrap();
        fixture["crypto"]["kdfparams"]["n"] = serde_json::json!(1_073_741_824);
        assert!(matches!(
            decode_legacy_master_key(&serde_json::to_vec(&fixture).unwrap(), "fixture-password"),
            Err(LegacyKeystoreError::InvalidFormat)
        ));
        fixture["origin"] = serde_json::json!("ckb-cli");
        assert!(matches!(
            decode_legacy_master_key(&serde_json::to_vec(&fixture).unwrap(), "fixture-password"),
            Err(LegacyKeystoreError::CkbCliKey)
        ));
    }
}
