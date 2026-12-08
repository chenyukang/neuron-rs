//! FIPS 205 single-signer key material for the deployed CKB lock.
//!
//! Transaction message construction and witness signing are separate work.

use crate::{AccountDescriptor, DescriptorError, DescriptorNetwork};
use fips205::slh_dsa_sha2_128s::{self, PrivateKey, PublicKey};
use fips205::traits::{SerDes, Signer, Verifier};
use thiserror::Error;
use zeroize::Zeroizing;

pub const PARAMETER_ID: u8 = 49;
pub const SECRET_KEY_BYTES: usize = slh_dsa_sha2_128s::SK_LEN;
pub const PUBLIC_KEY_BYTES: usize = slh_dsa_sha2_128s::PK_LEN;
pub const SIGNATURE_BYTES: usize = slh_dsa_sha2_128s::SIG_LEN;

#[derive(Debug, Error)]
pub enum PostQuantumError {
    #[error("Could not generate a post-quantum key from the operating system RNG")]
    KeyGeneration,
    #[error("Post-quantum secret key is malformed or corrupted")]
    InvalidSecretKey,
    #[error("Could not sign with the post-quantum key")]
    Signing,
    #[error("Could not construct the post-quantum account descriptor: {0}")]
    Descriptor(#[from] DescriptorError),
}

/// A 128-bit security-level SLH-DSA-SHA2-128s key. The dependency erases the
/// private key on drop; callers must still handle exported backup bytes safely.
pub struct PostQuantumKey {
    private: PrivateKey,
    public: PublicKey,
}

impl PostQuantumKey {
    pub fn generate() -> Result<Self, PostQuantumError> {
        let (public, private) =
            slh_dsa_sha2_128s::try_keygen().map_err(|_| PostQuantumError::KeyGeneration)?;
        Ok(Self { private, public })
    }

    pub fn from_secret_bytes(bytes: &[u8; SECRET_KEY_BYTES]) -> Result<Self, PostQuantumError> {
        // fips205 recomputes the public root and rejects a corrupted secret.
        let private =
            PrivateKey::try_from_bytes(bytes).map_err(|_| PostQuantumError::InvalidSecretKey)?;
        let public_bytes: [u8; PUBLIC_KEY_BYTES] = bytes[SECRET_KEY_BYTES / 2..]
            .try_into()
            .map_err(|_| PostQuantumError::InvalidSecretKey)?;
        let public = PublicKey::try_from_bytes(&public_bytes)
            .map_err(|_| PostQuantumError::InvalidSecretKey)?;
        Ok(Self { private, public })
    }

    pub fn secret_bytes(&self) -> Zeroizing<[u8; SECRET_KEY_BYTES]> {
        Zeroizing::new(self.private.clone().into_bytes())
    }

    pub fn public_bytes(&self) -> [u8; PUBLIC_KEY_BYTES] {
        self.public.clone().into_bytes()
    }

    pub fn descriptor(
        &self,
        network: DescriptorNetwork,
    ) -> Result<AccountDescriptor, PostQuantumError> {
        Ok(AccountDescriptor::sphincs_plus_single(
            network,
            PARAMETER_ID,
            &self.public_bytes(),
        )?)
    }

    /// Signs a 32-byte message using randomized FIPS 205 signing. For CKB,
    /// callers must first calculate the lock's CKB_TX_MESSAGE_ALL digest.
    pub fn sign_message(
        &self,
        message: &[u8; 32],
    ) -> Result<Box<[u8; SIGNATURE_BYTES]>, PostQuantumError> {
        let signature = self
            .private
            .try_sign(message, &[], true)
            .map_err(|_| PostQuantumError::Signing)?;
        Ok(Box::new(signature))
    }

    pub fn verify_message(&self, message: &[u8; 32], signature: &[u8; SIGNATURE_BYTES]) -> bool {
        self.public.verify(message, signature, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_and_restores_separate_post_quantum_key() {
        let key = PostQuantumKey::generate().unwrap();
        let backup = key.secret_bytes();
        let restored = PostQuantumKey::from_secret_bytes(&backup).unwrap();
        assert_eq!(key.public_bytes(), restored.public_bytes());
        assert_eq!(
            key.descriptor(DescriptorNetwork::Testnet)
                .unwrap()
                .post_quantum_address()
                .unwrap(),
            restored
                .descriptor(DescriptorNetwork::Testnet)
                .unwrap()
                .post_quantum_address()
                .unwrap()
        );
    }

    #[test]
    fn signs_and_verifies_message_without_neuron_mnemonic() {
        let key = PostQuantumKey::generate().unwrap();
        let message = [42u8; 32];
        let signature = key.sign_message(&message).unwrap();
        assert!(key.verify_message(&message, &signature));
        assert!(!key.verify_message(&[43u8; 32], &signature));
    }

    #[test]
    fn encrypted_backup_restores_the_same_lock_address() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pq-vault.json");
        let key = PostQuantumKey::generate().unwrap();
        let expected = key
            .descriptor(DescriptorNetwork::Testnet)
            .unwrap()
            .post_quantum_address()
            .unwrap();
        neuron_vault::create_post_quantum_key(&path, &key.secret_bytes(), "strong password")
            .unwrap();
        drop(key);
        let secret = neuron_vault::unlock_post_quantum_key(&path, "strong password").unwrap();
        let restored = PostQuantumKey::from_secret_bytes(&secret).unwrap();
        assert_eq!(
            restored
                .descriptor(DescriptorNetwork::Testnet)
                .unwrap()
                .post_quantum_address()
                .unwrap(),
            expected
        );
    }
}
