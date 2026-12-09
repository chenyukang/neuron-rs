use ckb_sdk::constants::{ACP_TYPE_HASH_AGGRON, ACP_TYPE_HASH_LINA};
use ckb_sdk::types::{Address, AddressPayload, NetworkType};
use ckb_types::core::ScriptHashType;
use ckb_types::packed::Script;
use ckb_types::prelude::*;
use std::str::FromStr;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AcpError {
    #[error("A valid mainnet or testnet standard secp256k1 address is required")]
    InvalidOwnerAddress,
}

/// Derive the default 20-byte-args Anyone-Can-Pay address for one standard
/// secp256k1 owner. This is public address derivation, not a spend approval.
pub fn acp_address_for_standard(owner: &str) -> Result<String, AcpError> {
    let owner = Address::from_str(owner).map_err(|_| AcpError::InvalidOwnerAddress)?;
    let network = owner.network();
    let code_hash = match network {
        NetworkType::Mainnet => ACP_TYPE_HASH_LINA,
        NetworkType::Testnet => ACP_TYPE_HASH_AGGRON,
        _ => return Err(AcpError::InvalidOwnerAddress),
    };
    let owner_lock = Script::from(&owner);
    if !crate::transfer::is_standard_sighash_lock(&owner_lock) {
        return Err(AcpError::InvalidOwnerAddress);
    }
    let payload = AddressPayload::new_full(
        ScriptHashType::Type,
        code_hash.pack(),
        owner_lock.args().raw_data(),
    );
    Ok(Address::new(network, payload, true).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AccountDescriptor, DescriptorNetwork, NeuronAccount};

    #[test]
    fn acp_derivation_preserves_owner_args_and_network_pinned_code_hash() {
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
        for (network, expected_hash) in [
            (DescriptorNetwork::Mainnet, ACP_TYPE_HASH_LINA),
            (DescriptorNetwork::Testnet, ACP_TYPE_HASH_AGGRON),
        ] {
            let owner = AccountDescriptor::neuron(&account, network)
                .address(crate::Branch::Receiving, 0)
                .unwrap();
            let acp = acp_address_for_standard(&owner).unwrap();
            let owner = Address::from_str(&owner).unwrap();
            let acp = Address::from_str(&acp).unwrap();
            assert_eq!(acp.network(), owner.network());
            let owner_lock = Script::from(&owner);
            let acp_lock = Script::from(&acp);
            assert_eq!(acp_lock.code_hash(), expected_hash.pack());
            assert_eq!(acp_lock.hash_type(), ScriptHashType::Type.into());
            assert_eq!(acp_lock.args(), owner_lock.args());
        }
    }

    #[test]
    fn acp_owner_must_use_standard_lock() {
        assert!(acp_address_for_standard("invalid").is_err());
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about").unwrap();
        let owner = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet)
            .address(crate::Branch::Receiving, 0)
            .unwrap();
        let acp = acp_address_for_standard(&owner).unwrap();
        assert!(acp_address_for_standard(&acp).is_err());
    }
}
