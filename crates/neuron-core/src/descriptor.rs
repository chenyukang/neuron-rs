//! Versioned, public account identities. Descriptors never contain secrets.

use bitcoin::bip32::{ChildNumber, Xpub};
use blake2b_ref::Blake2bBuilder;
use ckb_sdk::types::{Address, AddressPayload, NetworkType};
use ckb_types::bytes::Bytes;
use ckb_types::core::ScriptHashType;
use ckb_types::packed::Byte32;
use ckb_types::prelude::Entity;
use secp256k1::PublicKey;
use serde::{Deserialize, Serialize};
use std::str::FromStr;
use thiserror::Error;

use crate::{Branch, MultisigError, MultisigPolicy, NeuronAccount};

const VERSION: u8 = 1;
pub(crate) const MAINNET_PQ_CODE_HASH: &str =
    "302d35982f865ebcbedb9a9360e40530ed32adb8e10b42fbbe70d8312ff7cedf";
pub(crate) const TESTNET_PQ_CODE_HASH: &str =
    "147ecbb5c5127d982ee1362d2c2bb4267803da2eb006d150e88af6caaa0a7eaf";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DescriptorNetwork {
    Mainnet,
    Testnet,
}

impl From<DescriptorNetwork> for NetworkType {
    fn from(value: DescriptorNetwork) -> Self {
        match value {
            DescriptorNetwork::Mainnet => NetworkType::Mainnet,
            DescriptorNetwork::Testnet => NetworkType::Testnet,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryRequirement {
    NeuronMnemonicOrMasterKey,
    SeparatePostQuantumSecretKey,
    MultisigSignerKeysAndPolicy,
    LedgerDeviceOrRecoveryPhrase,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AccountDescriptor {
    version: u8,
    network: DescriptorNetwork,
    account: AccountIdentity,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum AccountIdentity {
    NeuronSecp256k1 {
        account_xpub: String,
    },
    SphincsPlusSingle {
        parameter_id: u8,
        public_key: String,
    },
    Secp256k1Multisig {
        policy: MultisigPolicy,
    },
    LedgerSecp256k1Single {
        wallet_id: String,
        public_key: String,
    },
}

#[derive(Debug, Error)]
pub enum DescriptorError {
    #[error("Unsupported account descriptor version")]
    UnsupportedVersion,
    #[error("Invalid Neuron account public key")]
    InvalidNeuronAccountKey,
    #[error("Invalid post-quantum parameter ID; expected 48 through 59")]
    InvalidParameterId,
    #[error("Invalid post-quantum public key length or hexadecimal encoding")]
    InvalidPostQuantumPublicKey,
    #[error("Post-quantum accounts have no Neuron HD address branches")]
    NoHdBranch,
    #[error("Account is not post-quantum")]
    NotPostQuantum,
    #[error("Multisig policy is invalid: {0}")]
    Multisig(#[from] MultisigError),
    #[error("Multisig accounts have one address and no HD branches")]
    NoMultisigHdBranch,
    #[error("Account is not multisig")]
    NotMultisig,
    #[error("Ledger public key or wallet ID is invalid")]
    InvalidLedgerIdentity,
    #[error("Ledger hardware accounts have one address and no HD branches")]
    NoLedgerHdBranch,
    #[error("Account is not a Ledger hardware account")]
    NotLedger,
    #[error("This post-quantum lock is deployed only on the network it was created for")]
    PostQuantumNetworkBound,
    #[error("Could not derive a public address: {0}")]
    Derivation(#[from] crate::DeriveError),
    #[error("Could not decode account descriptor: {0}")]
    Json(#[from] serde_json::Error),
}

impl AccountDescriptor {
    pub fn neuron(account: &NeuronAccount, network: DescriptorNetwork) -> Self {
        Self {
            version: VERSION,
            network,
            account: AccountIdentity::NeuronSecp256k1 {
                account_xpub: account.account_xpub().to_string(),
            },
        }
    }

    /// Creates a watch-only identity. A separate backed-up SLH-DSA secret key
    /// is required before this address can safely receive funds.
    pub fn sphincs_plus_single(
        network: DescriptorNetwork,
        parameter_id: u8,
        public_key: &[u8],
    ) -> Result<Self, DescriptorError> {
        validate_pq_key(parameter_id, public_key)?;
        Ok(Self {
            version: VERSION,
            network,
            account: AccountIdentity::SphincsPlusSingle {
                parameter_id,
                public_key: hex::encode(public_key),
            },
        })
    }

    pub fn multisig(
        policy: MultisigPolicy,
        network: DescriptorNetwork,
    ) -> Result<Self, DescriptorError> {
        policy.validate()?;
        Ok(Self {
            version: VERSION,
            network,
            account: AccountIdentity::Secp256k1Multisig { policy },
        })
    }

    pub fn ledger_single(
        network: DescriptorNetwork,
        wallet_id: &[u8; 32],
        public_key: &[u8; 33],
    ) -> Result<Self, DescriptorError> {
        validate_ledger_key(public_key)?;
        Ok(Self {
            version: VERSION,
            network,
            account: AccountIdentity::LedgerSecp256k1Single {
                wallet_id: hex::encode(wallet_id),
                public_key: hex::encode(public_key),
            },
        })
    }

    pub fn from_json(json: &str) -> Result<Self, DescriptorError> {
        let descriptor: Self = serde_json::from_str(json)?;
        descriptor.validate()?;
        Ok(descriptor)
    }

    pub fn to_json(&self) -> Result<String, DescriptorError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn network(&self) -> DescriptorNetwork {
        self.network
    }

    pub fn recovery_requirement(&self) -> RecoveryRequirement {
        match self.account {
            AccountIdentity::NeuronSecp256k1 { .. } => {
                RecoveryRequirement::NeuronMnemonicOrMasterKey
            }
            AccountIdentity::SphincsPlusSingle { .. } => {
                RecoveryRequirement::SeparatePostQuantumSecretKey
            }
            AccountIdentity::Secp256k1Multisig { .. } => {
                RecoveryRequirement::MultisigSignerKeysAndPolicy
            }
            AccountIdentity::LedgerSecp256k1Single { .. } => {
                RecoveryRequirement::LedgerDeviceOrRecoveryPhrase
            }
        }
    }

    pub fn neuron_account(&self) -> Result<Option<NeuronAccount>, DescriptorError> {
        self.validate()?;
        match &self.account {
            AccountIdentity::NeuronSecp256k1 { account_xpub } => {
                let public = Xpub::from_str(account_xpub)
                    .map_err(|_| DescriptorError::InvalidNeuronAccountKey)?;
                Ok(Some(NeuronAccount::from_xpub(public)))
            }
            AccountIdentity::SphincsPlusSingle { .. } => Ok(None),
            AccountIdentity::Secp256k1Multisig { .. } => Ok(None),
            AccountIdentity::LedgerSecp256k1Single { .. } => Ok(None),
        }
    }

    /// Whether this account can be used on `network`. Post-quantum locks are
    /// deployed with a different code hash per network, so those accounts stay
    /// bound to the network they were created for. Mnemonic, multisig, and
    /// Ledger accounts share one lock script and only differ in the address
    /// prefix.
    pub fn supports_network(&self, network: NetworkType) -> bool {
        match &self.account {
            AccountIdentity::SphincsPlusSingle { .. } => NetworkType::from(self.network) == network,
            _ => true,
        }
    }

    /// Derive an HD address for any supported network. The descriptor's own
    /// network stays the default it was loaded with.
    pub fn address_on(
        &self,
        network: NetworkType,
        branch: Branch,
        index: u32,
    ) -> Result<String, DescriptorError> {
        self.validate()?;
        match &self.account {
            AccountIdentity::NeuronSecp256k1 { account_xpub } => {
                let public = Xpub::from_str(account_xpub)
                    .map_err(|_| DescriptorError::InvalidNeuronAccountKey)?;
                Ok(NeuronAccount::from_xpub(public).address(branch, index, network)?)
            }
            AccountIdentity::SphincsPlusSingle { .. } => Err(DescriptorError::NoHdBranch),
            AccountIdentity::Secp256k1Multisig { .. } => Err(DescriptorError::NoMultisigHdBranch),
            AccountIdentity::LedgerSecp256k1Single { .. } => Err(DescriptorError::NoLedgerHdBranch),
        }
    }

    /// The account's single watch address for the given network.
    pub fn primary_address_on(&self, network: NetworkType) -> Result<String, DescriptorError> {
        if !self.supports_network(network) {
            return Err(DescriptorError::PostQuantumNetworkBound);
        }
        self.validate()?;
        match &self.account {
            AccountIdentity::NeuronSecp256k1 { .. } => {
                self.address_on(network, Branch::Receiving, 0)
            }
            AccountIdentity::SphincsPlusSingle { .. } => self.post_quantum_address(),
            AccountIdentity::Secp256k1Multisig { policy } => Ok(policy.address(network)?),
            AccountIdentity::LedgerSecp256k1Single { public_key, .. } => {
                let public = PublicKey::from_slice(
                    &hex::decode(public_key).map_err(|_| DescriptorError::InvalidLedgerIdentity)?,
                )
                .map_err(|_| DescriptorError::InvalidLedgerIdentity)?;
                Ok(Address::new(network, AddressPayload::from_pubkey(&public), true).to_string())
            }
        }
    }

    pub fn address(&self, branch: Branch, index: u32) -> Result<String, DescriptorError> {
        self.validate()?;
        match &self.account {
            AccountIdentity::NeuronSecp256k1 { account_xpub } => {
                let public = Xpub::from_str(account_xpub)
                    .map_err(|_| DescriptorError::InvalidNeuronAccountKey)?;
                Ok(NeuronAccount::from_xpub(public).address(branch, index, self.network.into())?)
            }
            AccountIdentity::SphincsPlusSingle { .. } => Err(DescriptorError::NoHdBranch),
            AccountIdentity::Secp256k1Multisig { .. } => Err(DescriptorError::NoMultisigHdBranch),
            AccountIdentity::LedgerSecp256k1Single { .. } => Err(DescriptorError::NoLedgerHdBranch),
        }
    }

    pub fn post_quantum_address(&self) -> Result<String, DescriptorError> {
        self.validate()?;
        let AccountIdentity::SphincsPlusSingle {
            parameter_id,
            public_key,
        } = &self.account
        else {
            return Err(DescriptorError::NotPostQuantum);
        };
        let public_key =
            hex::decode(public_key).map_err(|_| DescriptorError::InvalidPostQuantumPublicKey)?;
        let mut hash = [0u8; 32];
        let mut hasher = Blake2bBuilder::new(32)
            .personal(b"ckb-sphincs+-sct")
            .build();
        hasher.update(&[0x80, 0x01, 0x01, 0x01, parameter_id << 1]);
        hasher.update(&public_key);
        hasher.finalize(&mut hash);
        let (code_hash, hash_type) = match self.network {
            DescriptorNetwork::Mainnet => (MAINNET_PQ_CODE_HASH, ScriptHashType::Type),
            DescriptorNetwork::Testnet => (TESTNET_PQ_CODE_HASH, ScriptHashType::Data1),
        };
        let code_hash = Byte32::from_slice(&hex::decode(code_hash).expect("fixed code hash"))
            .expect("fixed code hash length");
        let payload = AddressPayload::new_full(hash_type, code_hash, Bytes::copy_from_slice(&hash));
        Ok(Address::new(self.network.into(), payload, true).to_string())
    }

    pub fn multisig_address(&self) -> Result<String, DescriptorError> {
        self.validate()?;
        let AccountIdentity::Secp256k1Multisig { policy } = &self.account else {
            return Err(DescriptorError::NotMultisig);
        };
        Ok(policy.address(self.network.into())?)
    }

    pub fn multisig_policy(&self) -> Result<&MultisigPolicy, DescriptorError> {
        self.validate()?;
        let AccountIdentity::Secp256k1Multisig { policy } = &self.account else {
            return Err(DescriptorError::NotMultisig);
        };
        Ok(policy)
    }

    pub fn ledger_address(&self) -> Result<String, DescriptorError> {
        self.validate()?;
        let AccountIdentity::LedgerSecp256k1Single { public_key, .. } = &self.account else {
            return Err(DescriptorError::NotLedger);
        };
        let public = PublicKey::from_slice(
            &hex::decode(public_key).map_err(|_| DescriptorError::InvalidLedgerIdentity)?,
        )
        .map_err(|_| DescriptorError::InvalidLedgerIdentity)?;
        Ok(Address::new(
            self.network.into(),
            AddressPayload::from_pubkey(&public),
            true,
        )
        .to_string())
    }

    pub fn ledger_wallet_id(&self) -> Result<[u8; 32], DescriptorError> {
        self.validate()?;
        let AccountIdentity::LedgerSecp256k1Single { wallet_id, .. } = &self.account else {
            return Err(DescriptorError::NotLedger);
        };
        hex::decode(wallet_id)
            .map_err(|_| DescriptorError::InvalidLedgerIdentity)?
            .try_into()
            .map_err(|_| DescriptorError::InvalidLedgerIdentity)
    }

    pub fn ledger_public_key(&self) -> Result<[u8; 33], DescriptorError> {
        self.validate()?;
        let AccountIdentity::LedgerSecp256k1Single { public_key, .. } = &self.account else {
            return Err(DescriptorError::NotLedger);
        };
        hex::decode(public_key)
            .map_err(|_| DescriptorError::InvalidLedgerIdentity)?
            .try_into()
            .map_err(|_| DescriptorError::InvalidLedgerIdentity)
    }

    fn validate(&self) -> Result<(), DescriptorError> {
        if self.version != VERSION {
            return Err(DescriptorError::UnsupportedVersion);
        }
        match &self.account {
            AccountIdentity::NeuronSecp256k1 { account_xpub } => {
                let key = Xpub::from_str(account_xpub)
                    .map_err(|_| DescriptorError::InvalidNeuronAccountKey)?;
                if key.depth != 3
                    || key.child_number != ChildNumber::from_hardened_idx(0).expect("fixed index")
                {
                    return Err(DescriptorError::InvalidNeuronAccountKey);
                }
            }
            AccountIdentity::SphincsPlusSingle {
                parameter_id,
                public_key,
            } => {
                let bytes = hex::decode(public_key)
                    .map_err(|_| DescriptorError::InvalidPostQuantumPublicKey)?;
                validate_pq_key(*parameter_id, &bytes)?;
            }
            AccountIdentity::Secp256k1Multisig { policy } => policy.validate()?,
            AccountIdentity::LedgerSecp256k1Single {
                wallet_id,
                public_key,
            } => {
                if hex::decode(wallet_id)
                    .map_err(|_| DescriptorError::InvalidLedgerIdentity)?
                    .len()
                    != 32
                {
                    return Err(DescriptorError::InvalidLedgerIdentity);
                }
                validate_ledger_key(
                    &hex::decode(public_key).map_err(|_| DescriptorError::InvalidLedgerIdentity)?,
                )?;
            }
        }
        Ok(())
    }
}

fn validate_ledger_key(bytes: &[u8]) -> Result<(), DescriptorError> {
    if bytes.len() != 33 {
        return Err(DescriptorError::InvalidLedgerIdentity);
    }
    let public =
        PublicKey::from_slice(bytes).map_err(|_| DescriptorError::InvalidLedgerIdentity)?;
    if public.serialize().as_slice() != bytes {
        return Err(DescriptorError::InvalidLedgerIdentity);
    }
    Ok(())
}

fn validate_pq_key(parameter_id: u8, public_key: &[u8]) -> Result<(), DescriptorError> {
    let expected_len = match parameter_id {
        48 | 49 | 54 | 55 => 32,
        50 | 51 | 56 | 57 => 48,
        52 | 53 | 58 | 59 => 64,
        _ => return Err(DescriptorError::InvalidParameterId),
    };
    if public_key.len() != expected_len {
        return Err(DescriptorError::InvalidPostQuantumPublicKey);
    }
    Ok(())
}

#[cfg(test)]
mod network_free_tests {
    use super::*;
    use crate::NeuronAccount;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn one_descriptor_derives_both_networks() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let testnet = descriptor.primary_address_on(NetworkType::Testnet).unwrap();
        let mainnet = descriptor.primary_address_on(NetworkType::Mainnet).unwrap();
        assert!(testnet.starts_with("ckt1"));
        assert!(mainnet.starts_with("ckb1"));
        let testnet_lock: ckb_types::packed::Script = ckb_sdk::types::Address::from_str(&testnet)
            .unwrap()
            .payload()
            .into();
        let mainnet_lock: ckb_types::packed::Script = ckb_sdk::types::Address::from_str(&mainnet)
            .unwrap()
            .payload()
            .into();
        assert_eq!(
            testnet_lock.calc_script_hash(),
            mainnet_lock.calc_script_hash()
        );
        assert!(descriptor.supports_network(NetworkType::Mainnet));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MultisigVersion;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn multisig_descriptor_round_trip_keeps_policy_and_network() {
        let policy = MultisigPolicy::new(
            MultisigVersion::V2,
            1,
            2,
            vec![
                "00112233445566778899aabbccddeeff00112233".into(),
                "112233445566778899aabbccddeeff0011223344".into(),
            ],
        )
        .unwrap();
        let expected = policy.address(NetworkType::Testnet).unwrap();
        let descriptor = AccountDescriptor::multisig(policy, DescriptorNetwork::Testnet).unwrap();
        let json = descriptor.to_json().unwrap();
        let restored = AccountDescriptor::from_json(&json).unwrap();
        assert_eq!(restored.multisig_address().unwrap(), expected);
        assert_eq!(
            restored.recovery_requirement(),
            RecoveryRequirement::MultisigSignerKeysAndPolicy
        );
        assert!(restored.neuron_account().unwrap().is_none());
        assert!(matches!(
            restored.address(Branch::Receiving, 0),
            Err(DescriptorError::NoMultisigHdBranch)
        ));
        let tampered = json.replace("\"threshold\": 2", "\"threshold\": 0");
        assert!(matches!(
            AccountDescriptor::from_json(&tampered),
            Err(DescriptorError::Multisig(_))
        ));
    }

    #[test]
    fn ledger_descriptor_preserves_single_hardware_address() {
        let public: [u8; 33] =
            hex::decode("03d061e9c5891f579fd548cfd22ff29f5c642714cc7e7a9215f0071ef5a5723f69")
                .unwrap()
                .try_into()
                .unwrap();
        let wallet_id = [7u8; 32];
        let descriptor =
            AccountDescriptor::ledger_single(DescriptorNetwork::Testnet, &wallet_id, &public)
                .unwrap();
        let expected = Address::new(
            NetworkType::Testnet,
            AddressPayload::from_pubkey(&PublicKey::from_slice(&public).unwrap()),
            true,
        )
        .to_string();
        let restored = AccountDescriptor::from_json(&descriptor.to_json().unwrap()).unwrap();
        assert_eq!(restored.ledger_address().unwrap(), expected);
        assert_eq!(restored.ledger_wallet_id().unwrap(), wallet_id);
        assert_eq!(restored.ledger_public_key().unwrap(), public);
        assert_eq!(
            restored.recovery_requirement(),
            RecoveryRequirement::LedgerDeviceOrRecoveryPhrase
        );
        assert!(restored.neuron_account().unwrap().is_none());
        assert!(matches!(
            restored.address(Branch::Receiving, 0),
            Err(DescriptorError::NoLedgerHdBranch)
        ));
        let tampered = descriptor
            .to_json()
            .unwrap()
            .replace(&hex::encode(public), &"00".repeat(33));
        assert!(matches!(
            AccountDescriptor::from_json(&tampered),
            Err(DescriptorError::InvalidLedgerIdentity)
        ));
    }

    #[test]
    fn neuron_descriptor_round_trip_and_recovery() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Mainnet);
        let loaded = AccountDescriptor::from_json(&descriptor.to_json().unwrap()).unwrap();
        assert_eq!(
            loaded.recovery_requirement(),
            RecoveryRequirement::NeuronMnemonicOrMasterKey
        );
        assert_eq!(
            loaded.address(Branch::Receiving, 0).unwrap(),
            account
                .address(Branch::Receiving, 0, NetworkType::Mainnet)
                .unwrap()
        );
        assert_eq!(
            loaded
                .neuron_account()
                .unwrap()
                .unwrap()
                .address(Branch::Change, 0, NetworkType::Mainnet)
                .unwrap(),
            account
                .address(Branch::Change, 0, NetworkType::Mainnet)
                .unwrap()
        );
    }

    #[test]
    fn wrong_neuron_path_and_version_are_rejected() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let json = descriptor
            .to_json()
            .unwrap()
            .replace("\"version\": 1", "\"version\": 2");
        assert!(matches!(
            AccountDescriptor::from_json(&json),
            Err(DescriptorError::UnsupportedVersion)
        ));
        let json = descriptor
            .to_json()
            .unwrap()
            .replace(&account.account_xpub().to_string(), "invalid");
        assert!(matches!(
            AccountDescriptor::from_json(&json),
            Err(DescriptorError::InvalidNeuronAccountKey)
        ));
        let json = descriptor.to_json().unwrap().replace(
            "\"kind\": \"neuron_secp256k1\"",
            "\"kind\": \"neuron_secp256k1\", \"secret\": \"unexpected\"",
        );
        assert!(matches!(
            AccountDescriptor::from_json(&json),
            Err(DescriptorError::Json(_))
        ));
    }

    #[test]
    fn post_quantum_descriptor_is_watch_only_and_network_specific() {
        let key = [0u8; 32];
        let mainnet =
            AccountDescriptor::sphincs_plus_single(DescriptorNetwork::Mainnet, 48, &key).unwrap();
        let testnet =
            AccountDescriptor::sphincs_plus_single(DescriptorNetwork::Testnet, 48, &key).unwrap();
        assert_eq!(
            mainnet.recovery_requirement(),
            RecoveryRequirement::SeparatePostQuantumSecretKey
        );
        assert!(mainnet.post_quantum_address().unwrap().starts_with("ckb1"));
        assert!(testnet.post_quantum_address().unwrap().starts_with("ckt1"));
        assert_ne!(
            mainnet.post_quantum_address().unwrap(),
            testnet.post_quantum_address().unwrap()
        );
        let address = Address::from_str(&mainnet.post_quantum_address().unwrap()).unwrap();
        assert_eq!(
            hex::encode(address.payload().args()),
            "79e73a426505d4b592e76b4010c3354c6e503c8dae2c85d0f3dd077a789b8400"
        );
        assert_eq!(address.payload().hash_type(), ScriptHashType::Type);
        let testnet_address = Address::from_str(&testnet.post_quantum_address().unwrap()).unwrap();
        assert_eq!(testnet_address.payload().hash_type(), ScriptHashType::Data1);
        assert!(matches!(
            mainnet.address(Branch::Receiving, 0),
            Err(DescriptorError::NoHdBranch)
        ));
        assert!(AccountDescriptor::from_json(&mainnet.to_json().unwrap()).is_ok());
        assert!(matches!(
            AccountDescriptor::sphincs_plus_single(DescriptorNetwork::Mainnet, 48, &[0; 48]),
            Err(DescriptorError::InvalidPostQuantumPublicKey)
        ));
    }
}
