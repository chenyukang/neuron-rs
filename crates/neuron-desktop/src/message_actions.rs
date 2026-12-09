use ckb_sdk::types::NetworkType;
use neuron_core::{
    AccountDescriptor, Branch, DescriptorNetwork, sign_neuron_message,
    sign_neuron_message_from_master, verify_neuron_message,
};
use neuron_vault::{VaultError, unlock, unlock_neuron_master_key};
use std::path::Path;

pub fn verify_message(address: &str, text: &str, signature: &str) -> Result<String, String> {
    match verify_neuron_message(address, text, signature).map_err(|error| error.to_string())? {
        Some(format) => Ok(format!("Valid {format:?} Neuron message signature.")),
        None => Ok("Signature does not match this message and address.".into()),
    }
}

pub fn sign_testnet_message(
    descriptor: &AccountDescriptor,
    vault: &Path,
    password: &str,
    branch: Branch,
    index: u32,
    text: &str,
) -> Result<(String, String), String> {
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Desktop message signing is limited to testnet".into());
    }
    if text.len() > 64 * 1024 {
        return Err("Message exceeds the 64 KiB limit".into());
    }
    let address = descriptor
        .address(branch, index)
        .map_err(|error| error.to_string())?;
    let signature = match unlock(vault, password) {
        Ok(phrase) => {
            sign_neuron_message(&phrase, branch, index, NetworkType::Testnet, &address, text)
        }
        Err(VaultError::InvalidFormat) => {
            let master =
                unlock_neuron_master_key(vault, password).map_err(|error| error.to_string())?;
            sign_neuron_message_from_master(
                &master,
                branch,
                index,
                NetworkType::Testnet,
                &address,
                text,
            )
        }
        Err(error) => return Err(error.to_string()),
    }
    .map_err(|error| error.to_string())?;
    if verify_neuron_message(&address, text, &signature)
        .map_err(|error| error.to_string())?
        .is_none()
    {
        return Err("Generated message signature failed local verification".into());
    }
    Ok((address, signature))
}

#[cfg(test)]
mod tests {
    use super::*;
    use neuron_core::NeuronAccount;

    #[test]
    fn imported_vault_signs_a_verifiable_message() {
        let phrase = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("vault.json");
        neuron_vault::create(&path, phrase, "long test password").unwrap();
        let account = NeuronAccount::from_mnemonic(phrase).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let (address, signature) = sign_testnet_message(
            &descriptor,
            &path,
            "long test password",
            Branch::Receiving,
            0,
            "hello",
        )
        .unwrap();
        assert!(
            verify_message(&address, "hello", &signature)
                .unwrap()
                .starts_with("Valid")
        );
        assert!(
            verify_message(&address, "different", &signature)
                .unwrap()
                .starts_with("Signature does not")
        );
        let multiline = "first line\nsecond line\n";
        let (address, signature) = sign_testnet_message(
            &descriptor,
            &path,
            "long test password",
            Branch::Receiving,
            0,
            multiline,
        )
        .unwrap();
        assert!(
            verify_message(&address, multiline, &signature)
                .unwrap()
                .starts_with("Valid")
        );
        assert!(
            verify_message(&address, "first line\nsecond line", &signature)
                .unwrap()
                .starts_with("Signature does not")
        );
    }
}
