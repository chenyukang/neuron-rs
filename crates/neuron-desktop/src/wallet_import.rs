use neuron_core::{AccountDescriptor, DescriptorNetwork, NeuronAccount, PostQuantumKey};
use std::path::Path;
use zeroize::Zeroizing;

/// Derive a public account before creating an encrypted vault at an exclusive path.
pub fn import_testnet_mnemonic(
    path: &Path,
    phrase: &str,
    password: &str,
) -> Result<AccountDescriptor, String> {
    let account = NeuronAccount::from_mnemonic(phrase).map_err(|error| error.to_string())?;
    neuron_vault::create(path, phrase, password).map_err(|error| error.to_string())?;
    Ok(AccountDescriptor::neuron(
        &account,
        DescriptorNetwork::Testnet,
    ))
}

/// Restore an independent post-quantum key from an existing offline backup.
pub fn import_testnet_post_quantum_key(
    path: &Path,
    recovery_key: &str,
    password: &str,
) -> Result<AccountDescriptor, String> {
    let mut secret = Zeroizing::new([0u8; 64]);
    hex::decode_to_slice(recovery_key.trim(), &mut secret[..])
        .map_err(|_| "Post-quantum recovery key must be exactly 128 hex characters".to_string())?;
    let key = PostQuantumKey::from_secret_bytes(&secret).map_err(|error| error.to_string())?;
    let descriptor = key
        .descriptor(DescriptorNetwork::Testnet)
        .map_err(|error| error.to_string())?;
    neuron_vault::create_post_quantum_key(path, &secret, password)
        .map_err(|error| error.to_string())?;
    Ok(descriptor)
}

/// Generate an independent key and store it in a new encrypted testnet vault.
pub fn generate_testnet_post_quantum_key(
    path: &Path,
    password: &str,
) -> Result<AccountDescriptor, String> {
    let key = PostQuantumKey::generate().map_err(|error| error.to_string())?;
    let descriptor = key
        .descriptor(DescriptorNetwork::Testnet)
        .map_err(|error| error.to_string())?;
    neuron_vault::create_post_quantum_key(path, &key.secret_bytes(), password)
        .map_err(|error| error.to_string())?;
    Ok(descriptor)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn imports_recoverable_testnet_account_without_replacing_vault() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("wallet.json");
        let descriptor = import_testnet_mnemonic(&path, PHRASE, "long test password").unwrap();
        let recovered = neuron_vault::unlock(&path, "long test password").unwrap();
        let restored = NeuronAccount::from_mnemonic(&recovered).unwrap();
        assert_eq!(
            descriptor
                .address(neuron_core::Branch::Receiving, 0)
                .unwrap(),
            restored
                .address(
                    neuron_core::Branch::Receiving,
                    0,
                    ckb_sdk::types::NetworkType::Testnet
                )
                .unwrap()
        );
        assert!(import_testnet_mnemonic(&path, PHRASE, "long test password").is_err());
    }

    #[test]
    fn rejects_invalid_phrase_before_creating_vault() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("wallet.json");
        assert!(import_testnet_mnemonic(&path, "invalid phrase", "long test password").is_err());
        assert!(!path.exists());
    }

    #[test]
    fn post_quantum_recovery_key_restores_the_same_address() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("post-quantum.json");
        let original = PostQuantumKey::generate().unwrap();
        let expected = original
            .descriptor(DescriptorNetwork::Testnet)
            .unwrap()
            .post_quantum_address()
            .unwrap();
        let recovery_key = Zeroizing::new(hex::encode(&original.secret_bytes()[..]));
        drop(original);
        let descriptor =
            import_testnet_post_quantum_key(&path, &recovery_key, "long test password").unwrap();
        assert_eq!(descriptor.post_quantum_address().unwrap(), expected);
        let restored = neuron_vault::unlock_post_quantum_key(&path, "long test password").unwrap();
        let restored = PostQuantumKey::from_secret_bytes(&restored).unwrap();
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
    fn generated_post_quantum_vault_recovers_without_replacing_existing_file() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("post-quantum.json");
        let descriptor = generate_testnet_post_quantum_key(&path, "long test password").unwrap();
        let secret = neuron_vault::unlock_post_quantum_key(&path, "long test password").unwrap();
        let recovered = PostQuantumKey::from_secret_bytes(&secret).unwrap();
        assert_eq!(
            recovered
                .descriptor(DescriptorNetwork::Testnet)
                .unwrap()
                .to_json()
                .unwrap(),
            descriptor.to_json().unwrap()
        );
        let saved = std::fs::read(&path).unwrap();
        assert!(generate_testnet_post_quantum_key(&path, "long test password").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), saved);
    }
}
