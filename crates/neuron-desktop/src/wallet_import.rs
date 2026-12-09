use neuron_core::{AccountDescriptor, DescriptorNetwork, NeuronAccount};
use std::path::Path;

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
}
