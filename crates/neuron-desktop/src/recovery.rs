use neuron_core::{AccountDescriptor, NeuronAccount, PostQuantumKey, RecoveryRequirement};
use neuron_vault::{VaultError, unlock, unlock_neuron_master_key, unlock_post_quantum_key};
use std::path::Path;

/// Check that a separately supplied vault and password recover the selected public identity.
pub fn verify_recovery(
    backup_path: &Path,
    password: &str,
    expected: &AccountDescriptor,
) -> Result<(), String> {
    let recovered = match expected.recovery_requirement() {
        RecoveryRequirement::NeuronMnemonicOrMasterKey => {
            let account = match unlock(backup_path, password) {
                Ok(phrase) => NeuronAccount::from_mnemonic(&phrase),
                Err(VaultError::InvalidFormat) => {
                    let master = unlock_neuron_master_key(backup_path, password)
                        .map_err(|error| error.to_string())?;
                    NeuronAccount::from_master_key(&master)
                }
                Err(error) => return Err(error.to_string()),
            }
            .map_err(|error| error.to_string())?;
            AccountDescriptor::neuron(&account, expected.network())
        }
        RecoveryRequirement::SeparatePostQuantumSecretKey => {
            let secret = unlock_post_quantum_key(backup_path, password)
                .map_err(|error| error.to_string())?;
            PostQuantumKey::from_secret_bytes(&secret)
                .map_err(|error| error.to_string())?
                .descriptor(expected.network())
                .map_err(|error| error.to_string())?
        }
        RecoveryRequirement::MultisigSignerKeysAndPolicy => {
            return Err(
                "Verify each multisig signer backup and keep the complete public policy separately"
                    .into(),
            );
        }
        RecoveryRequirement::LedgerDeviceOrRecoveryPhrase => {
            return Err("Ledger recovery must be checked on the hardware device using its backed-up recovery phrase".into());
        }
    };
    if recovered.to_json().map_err(|error| error.to_string())?
        != expected.to_json().map_err(|error| error.to_string())?
    {
        return Err("Backup opens but belongs to a different account".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuron_core::DescriptorNetwork;

    #[test]
    fn copied_vault_recovers_after_original_is_removed() {
        let phrase = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let temp = tempfile::tempdir().unwrap();
        let original = temp.path().join("original.json");
        neuron_vault::create(&original, phrase, "long test password").unwrap();
        let account = NeuronAccount::from_mnemonic(phrase).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let backup_dir = temp.path().join("backup");
        std::fs::create_dir(&backup_dir).unwrap();
        let backup = backup_dir.join("wallet.json");
        std::fs::copy(&original, &backup).unwrap();
        std::fs::remove_file(&original).unwrap();
        verify_recovery(&backup, "long test password", &descriptor).unwrap();
        assert!(verify_recovery(&backup, "wrong password", &descriptor).is_err());
        let other = NeuronAccount::from_mnemonic(
            "legal winner thank year wave sausage worth useful legal winner thank yellow",
        )
        .unwrap();
        let other_descriptor = AccountDescriptor::neuron(&other, DescriptorNetwork::Testnet);
        assert!(
            verify_recovery(&backup, "long test password", &other_descriptor)
                .unwrap_err()
                .contains("different account")
        );
    }

    #[test]
    fn post_quantum_backup_restores_selected_identity() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("pq-backup.json");
        let key = PostQuantumKey::generate().unwrap();
        let descriptor = key.descriptor(DescriptorNetwork::Testnet).unwrap();
        neuron_vault::create_post_quantum_key(&path, &key.secret_bytes(), "long test password")
            .unwrap();
        drop(key);
        verify_recovery(&path, "long test password", &descriptor).unwrap();
    }
}
