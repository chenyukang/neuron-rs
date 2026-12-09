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

/// Generate a new Neuron-compatible phrase without placing it in desktop UI state.
pub fn generate_testnet_mnemonic(path: &Path, password: &str) -> Result<AccountDescriptor, String> {
    let phrase = neuron_vault::generate_phrase().map_err(|error| error.to_string())?;
    import_testnet_mnemonic(path, &phrase, password)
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

/// Read a Neuron/Lumos keystore and create a separate encrypted master-key vault.
pub fn import_testnet_legacy_keystore(
    source: &Path,
    destination: &Path,
    source_password: &str,
    new_password: &str,
) -> Result<AccountDescriptor, String> {
    let master = neuron_vault::read_legacy_master_key(source, source_password)
        .map_err(|error| error.to_string())?;
    let account = NeuronAccount::from_master_key(&master).map_err(|error| error.to_string())?;
    let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
    neuron_vault::create_neuron_master_key(destination, &master, new_password)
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
    fn generated_mnemonic_vault_recovers_same_public_account() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("generated.json");
        let descriptor = generate_testnet_mnemonic(&path, "long test password").unwrap();
        let phrase = neuron_vault::unlock(&path, "long test password").unwrap();
        assert_eq!(phrase.split_whitespace().count(), 24);
        let recovered = NeuronAccount::from_mnemonic(&phrase).unwrap();
        assert_eq!(
            descriptor.to_json().unwrap(),
            AccountDescriptor::neuron(&recovered, DescriptorNetwork::Testnet)
                .to_json()
                .unwrap()
        );
        let before = std::fs::read(&path).unwrap();
        assert!(generate_testnet_mnemonic(&path, "long test password").is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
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

    #[test]
    fn legacy_keystore_import_recovers_same_identity_without_touching_source() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("legacy.json");
        let source_bytes =
            include_bytes!("../../neuron-vault/tests/fixtures/legacy-lumos-0.23.json");
        std::fs::write(&source, source_bytes).unwrap();
        let destination = temp.path().join("new-vault.json");
        let descriptor = import_testnet_legacy_keystore(
            &source,
            &destination,
            "fixture-password",
            "long test password",
        )
        .unwrap();
        let master =
            neuron_vault::unlock_neuron_master_key(&destination, "long test password").unwrap();
        let recovered = NeuronAccount::from_master_key(&master).unwrap();
        assert_eq!(
            descriptor.to_json().unwrap(),
            AccountDescriptor::neuron(&recovered, DescriptorNetwork::Testnet)
                .to_json()
                .unwrap()
        );
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
        assert!(
            import_testnet_legacy_keystore(
                &source,
                &destination,
                "fixture-password",
                "long test password"
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&source).unwrap(), source_bytes);
    }
}
