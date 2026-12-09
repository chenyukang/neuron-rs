//! Public Neuron multisig policies. A policy is needed again to spend funds;
//! an address or its 20-byte script hash alone cannot reconstruct it.

use ckb_sdk::constants::MultisigScript;
use ckb_sdk::types::NetworkType;
use ckb_sdk::unlock::MultisigConfig;
use ckb_types::H160;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use thiserror::Error;

const LEGACY_HASH: &str = "5c5069eb0857efc65e1bca0c07df34c31663b3622fd3876c876320fc9634e2a8";
const V2_HASH: &str = "36c971b8d41fbd94aabca77dc75e826729ac98447b46f91e00796155dddb0d29";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MultisigVersion {
    Legacy,
    V2,
}

impl MultisigVersion {
    fn sdk(self) -> MultisigScript {
        match self {
            Self::Legacy => MultisigScript::Legacy,
            Self::V2 => MultisigScript::V2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MultisigPolicy {
    pub version: MultisigVersion,
    pub require_first: u8,
    pub threshold: u8,
    /// Ordered, compressed secp256k1 public key hashes as lowercase hex.
    pub signer_blake160s: Vec<String>,
}

#[derive(Debug, Error)]
pub enum MultisigError {
    #[error("Invalid Neuron multisig configuration JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Unsupported multisig lock code hash")]
    UnsupportedLock,
    #[error("Multisig needs 1 to 255 distinct 20-byte signer hashes")]
    InvalidSigners,
    #[error("Multisig requires 1 <= threshold <= signers and require_first <= threshold")]
    InvalidThreshold,
    #[error("Could not build multisig policy: {0}")]
    Sdk(String),
}

#[derive(Deserialize)]
struct NeuronConfig {
    r: u8,
    m: u8,
    n: u8,
    #[serde(rename = "blake160s")]
    signers: Vec<String>,
    #[serde(rename = "lockCodeHash")]
    lock_code_hash: String,
}

impl MultisigPolicy {
    pub fn new(
        version: MultisigVersion,
        require_first: u8,
        threshold: u8,
        signer_blake160s: Vec<String>,
    ) -> Result<Self, MultisigError> {
        let policy = Self {
            version,
            require_first,
            threshold,
            signer_blake160s,
        };
        policy.validate()?;
        Ok(policy)
    }

    /// Accepts Neuron's exported `MultisigConfigModel.toJson()` shape.
    pub fn from_neuron_json(json: &str) -> Result<Self, MultisigError> {
        let legacy: NeuronConfig = serde_json::from_str(json)?;
        if usize::from(legacy.n) != legacy.signers.len() {
            return Err(MultisigError::InvalidSigners);
        }
        let code_hash = legacy.lock_code_hash.trim_start_matches("0x");
        let version = if code_hash.eq_ignore_ascii_case(LEGACY_HASH) {
            MultisigVersion::Legacy
        } else if code_hash.eq_ignore_ascii_case(V2_HASH) {
            MultisigVersion::V2
        } else {
            return Err(MultisigError::UnsupportedLock);
        };
        Self::new(version, legacy.r, legacy.m, legacy.signers)
    }

    pub fn validate(&self) -> Result<(), MultisigError> {
        let count = self.signer_blake160s.len();
        if count == 0 || count > u8::MAX as usize {
            return Err(MultisigError::InvalidSigners);
        }
        if self.threshold == 0
            || usize::from(self.threshold) > count
            || self.require_first > self.threshold
        {
            return Err(MultisigError::InvalidThreshold);
        }
        let mut unique = HashSet::new();
        for signer in &self.signer_blake160s {
            let bytes = hex::decode(signer.trim_start_matches("0x"))
                .map_err(|_| MultisigError::InvalidSigners)?;
            if bytes.len() != 20 || !unique.insert(bytes) {
                return Err(MultisigError::InvalidSigners);
            }
        }
        Ok(())
    }

    pub fn sdk_config(&self) -> Result<MultisigConfig, MultisigError> {
        self.validate()?;
        let signers = self
            .signer_blake160s
            .iter()
            .map(|signer| {
                let bytes = hex::decode(signer.trim_start_matches("0x"))
                    .map_err(|_| MultisigError::InvalidSigners)?;
                H160::from_slice(&bytes).map_err(|_| MultisigError::InvalidSigners)
            })
            .collect::<Result<Vec<_>, _>>()?;
        MultisigConfig::new_with(
            self.version.sdk(),
            signers,
            self.require_first,
            self.threshold,
        )
        .map_err(|error| MultisigError::Sdk(error.to_string()))
    }

    pub fn witness_data(&self) -> Result<Vec<u8>, MultisigError> {
        Ok(self.sdk_config()?.to_witness_data())
    }

    pub fn address(&self, network: NetworkType) -> Result<String, MultisigError> {
        Ok(self
            .sdk_config()?
            .to_address(network, self.version.sdk(), None)
            .to_string())
    }

    pub fn script_hash160(&self) -> Result<String, MultisigError> {
        Ok(format!("0x{}", hex::encode(self.sdk_config()?.hash160())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "0x00112233445566778899aabbccddeeff00112233";
    const B: &str = "0x112233445566778899aabbccddeeff0011223344";

    #[test]
    fn neuron_legacy_config_matches_sdk_serialization() {
        let json = format!(
            r#"{{"walletId":"ignored","r":1,"m":2,"n":2,"blake160s":["{A}","{B}"],"lockCodeHash":"0x{LEGACY_HASH}","alias":"Team"}}"#
        );
        let policy = MultisigPolicy::from_neuron_json(&json).unwrap();
        assert_eq!(policy.version, MultisigVersion::Legacy);
        let witness = policy.witness_data().unwrap();
        assert_eq!(&witness[..4], &[0, 1, 2, 2]);
        assert_eq!(&witness[4..24], hex::decode(&A[2..]).unwrap());
        assert_eq!(
            policy.address(NetworkType::Testnet).unwrap(),
            policy
                .sdk_config()
                .unwrap()
                .to_address(NetworkType::Testnet, MultisigScript::Legacy, None)
                .to_string()
        );
    }

    #[test]
    fn invalid_or_unsupported_policy_cannot_create_receiving_address() {
        assert!(matches!(
            MultisigPolicy::new(MultisigVersion::V2, 0, 2, vec![A.into(), A.into()]),
            Err(MultisigError::InvalidSigners)
        ));
        assert!(matches!(
            MultisigPolicy::new(MultisigVersion::V2, 2, 1, vec![A.into(), B.into()]),
            Err(MultisigError::InvalidThreshold)
        ));
        let json = format!(r#"{{"r":0,"m":1,"n":1,"blake160s":["{A}"],"lockCodeHash":"0x00"}}"#);
        assert!(matches!(
            MultisigPolicy::from_neuron_json(&json),
            Err(MultisigError::UnsupportedLock)
        ));
    }
}
