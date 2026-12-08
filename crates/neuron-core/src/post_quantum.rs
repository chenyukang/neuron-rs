//! FIPS 205 single-signer key material for the deployed CKB lock.
//!
//! Transaction message construction and witness signing are in `post_quantum_tx`.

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
    use ckb_sdk::types::Address;
    use ckb_types::bytes::Bytes;
    use ckb_types::core::TransactionBuilder;
    use ckb_types::packed::{CellInput, CellOutput, Script, WitnessArgs};
    use ckb_types::prelude::*;
    use std::str::FromStr;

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

    #[test]
    fn transaction_message_commits_to_input_cells_and_other_witnesses() {
        let lock = Script::default();
        let input_cell = CellOutput::new_builder()
            .capacity(100_000_000u64)
            .lock(lock.clone())
            .build();
        let witness = WitnessArgs::new_builder()
            .input_type(Some(Bytes::from_static(b"input")).pack())
            .build();
        let tx = TransactionBuilder::default()
            .input(CellInput::default())
            .witness(witness.as_bytes().pack())
            .witness(Bytes::from_static(b"extra").pack())
            .build();
        let inputs = [(input_cell, Bytes::from_static(b"data"))];
        let digest = crate::post_quantum_tx::message_all(&tx, &inputs, &lock).unwrap();
        assert_eq!(
            hex::encode(digest),
            "21ae07831806779b771be8a521c5a7b62f9ba962c343b4588f05fcd70e03b7f0"
        );
        let changed = [(inputs[0].0.clone(), Bytes::from_static(b"datb"))];
        assert_ne!(
            crate::post_quantum_tx::message_all(&tx, &changed, &lock).unwrap(),
            digest
        );
    }

    #[test]
    fn transaction_signature_fills_only_the_matching_lock_witness() {
        let key = PostQuantumKey::generate().unwrap();
        let address = key
            .descriptor(DescriptorNetwork::Testnet)
            .unwrap()
            .post_quantum_address()
            .unwrap();
        let lock = Script::from(&Address::from_str(&address).unwrap());
        let input_cell = CellOutput::new_builder()
            .capacity(100_000_000u64)
            .lock(lock.clone())
            .build();
        let tx = TransactionBuilder::default()
            .input(CellInput::default())
            .witness(WitnessArgs::default().as_bytes().pack())
            .build();
        let inputs = [(input_cell, Bytes::new())];
        let digest = crate::post_quantum_tx::message_all(&tx, &inputs, &lock).unwrap();
        let signed = crate::post_quantum_tx::sign_transaction(&tx, &inputs, &lock, &key).unwrap();
        assert_eq!(signed.hash(), tx.hash());
        let witness =
            WitnessArgs::from_slice(&signed.witnesses().get(0).unwrap().raw_data()).unwrap();
        let lock_bytes = witness.lock().to_opt().unwrap().raw_data();
        assert_eq!(&lock_bytes[..5], &[0x80, 0x01, 0x01, 0x01, 0x63]);
        assert_eq!(&lock_bytes[5..37], &key.public_bytes());
        let signature: &[u8; SIGNATURE_BYTES] = lock_bytes[37..].try_into().unwrap();
        assert!(key.verify_message(&digest, signature));
        assert_eq!(
            crate::post_quantum_tx::message_all(&signed, &inputs, &lock).unwrap(),
            digest
        );
        assert!(matches!(
            crate::post_quantum_tx::sign_transaction(&signed, &inputs, &lock, &key),
            Err(crate::PostQuantumTransactionError::ExistingLock)
        ));
        let other_key = PostQuantumKey::generate().unwrap();
        assert!(matches!(
            crate::post_quantum_tx::sign_transaction(&tx, &inputs, &lock, &other_key),
            Err(crate::PostQuantumTransactionError::WrongKey)
        ));
    }
}
