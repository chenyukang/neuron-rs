//! Public Neuron multisig policies. A policy is needed again to spend funds;
//! an address or its 20-byte script hash alone cannot reconstruct it.

use crate::{
    Branch, IndexerAddressSource, IndexerError, PreparedTransfer, SignedTransfer, TransferError,
};
use blake2b_ref::Blake2bBuilder;
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::constants::MultisigScript;
use ckb_sdk::rpc::CkbRpcClient;
use ckb_sdk::traits::{
    CellCollector, CellDepResolver, DefaultCellCollector, DefaultCellDepResolver,
    DefaultHeaderDepResolver, DefaultTransactionDependencyProvider, HeaderDepResolver,
    SecpCkbRawKeySigner, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::{
    CapacityBalancer, TxBuilder, transfer::CapacityTransferBuilder, unlock_tx,
};
use ckb_sdk::types::{Address, NetworkType, ScriptId};
use ckb_sdk::unlock::{
    MultisigConfig, ScriptUnlocker, SecpMultisigScriptSigner, SecpMultisigUnlocker,
};
use ckb_types::bytes::Bytes;
use ckb_types::core::{BlockView, Capacity, FeeRate, TransactionView};
use ckb_types::packed::{CellOutput, Script, WitnessArgs};
use ckb_types::prelude::*;
use ckb_types::{H160, H256};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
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
    #[error("Receiver must be a standard CKB address on the selected network")]
    InvalidReceiver,
    #[error("Signer must be a standard CKB address on the selected network")]
    InvalidSignerAddress,
    #[error("Transfer amount and fee settings must be greater than zero")]
    InvalidAmountOrFee,
    #[error("The receiver cell needs at least {required} shannons of capacity")]
    BelowOccupiedCapacity { required: u64 },
    #[error("Official multisig dependency is missing or changed")]
    Dependency,
    #[error("CKB genesis block is unavailable")]
    MissingGenesis,
    #[error("Could not configure CKB RPC or indexer clients")]
    ClientConfiguration,
    #[error("Could not build a balanced multisig transaction: {0}")]
    Build(#[from] ckb_sdk::tx_builder::TxBuilderError),
    #[error("Multisig witness placeholder is missing or malformed")]
    Placeholder,
    #[error("Prepared fee {actual} exceeds limit {limit} shannons")]
    FeeTooHigh { actual: u64, limit: u64 },
    #[error("Prepared transaction does not pay the requested fee rate")]
    FeeRate,
    #[error("A signing key is not part of this multisig policy")]
    UnknownSigner,
    #[error("The supplied signing keys do not meet this multisig threshold and required prefix")]
    InsufficientSigners,
    #[error("Multisig signing changed the transaction body")]
    TransactionChanged,
    #[error("Could not unlock multisig transaction: {0}")]
    Unlock(#[from] ckb_sdk::unlock::UnlockError),
    #[error("Could not derive a signing key: {0}")]
    Derive(#[from] crate::SignError),
    #[error(transparent)]
    Transfer(#[from] TransferError),
    #[error(transparent)]
    Chain(#[from] IndexerError),
    #[error("CKB RPC request failed: {0}")]
    Rpc(#[from] ckb_sdk::rpc::RpcError),
}

pub struct MultisigTransferRequest<'a> {
    pub node_url: &'a str,
    pub network: NetworkType,
    pub policy: &'a MultisigPolicy,
    pub receiver: &'a str,
    pub amount_shannons: u64,
    pub fee_rate: u64,
    pub max_fee_shannons: u64,
}

pub enum MultisigSigner<'a> {
    Mnemonic {
        phrase: &'a str,
        branch: Branch,
        index: u32,
    },
    MasterKey {
        master: &'a [u8; 64],
        branch: Branch,
        index: u32,
    },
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

    pub fn from_signer_addresses(
        version: MultisigVersion,
        require_first: u8,
        threshold: u8,
        network: NetworkType,
        addresses: &[String],
    ) -> Result<Self, MultisigError> {
        let signers = addresses
            .iter()
            .map(|value| {
                let address =
                    Address::from_str(value).map_err(|_| MultisigError::InvalidSignerAddress)?;
                if address.network() != network
                    || !crate::transfer::is_standard_sighash_lock(&Script::from(&address))
                {
                    return Err(MultisigError::InvalidSignerAddress);
                }
                Ok(hex::encode(address.payload().args()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Self::new(version, require_first, threshold, signers)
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

/// Build an unsigned, plain-cell multisig transfer. Signing and submission
/// remain separate; callers must retain the policy and every required key.
pub fn prepare_multisig_transfer(
    request: &MultisigTransferRequest<'_>,
) -> Result<PreparedTransfer, MultisigError> {
    if request.amount_shannons == 0 || request.fee_rate == 0 || request.max_fee_shannons == 0 {
        return Err(MultisigError::InvalidAmountOrFee);
    }
    let receiver =
        Address::from_str(request.receiver).map_err(|_| MultisigError::InvalidReceiver)?;
    if receiver.network() != request.network {
        return Err(MultisigError::InvalidReceiver);
    }
    let receiver_lock = Script::from(&receiver);
    if !crate::transfer::is_standard_sighash_lock(&receiver_lock) {
        return Err(MultisigError::InvalidReceiver);
    }
    let sender = request.policy.address(request.network)?;
    let sender_lock =
        Script::from(&Address::from_str(&sender).map_err(|_| MultisigError::ClientConfiguration)?);
    let output = CellOutput::new_builder()
        .capacity(request.amount_shannons)
        .lock(receiver_lock)
        .build();
    let required = output
        .occupied_capacity(Capacity::zero())
        .map_err(|_| MultisigError::InvalidAmountOrFee)?
        .as_u64();
    if request.amount_shannons < required {
        return Err(MultisigError::BelowOccupiedCapacity { required });
    }
    let source = IndexerAddressSource::connect(request.node_url, request.network, 10)?;
    let node = CkbRpcClient::new_with_timeout(request.node_url, std::time::Duration::from_secs(15))
        .map_err(|_| MultisigError::ClientConfiguration)?;
    let genesis = node
        .get_block_by_number(0u64.into())?
        .ok_or(MultisigError::MissingGenesis)?;
    let cell_deps = DefaultCellDepResolver::from_genesis(&BlockView::from(genesis))
        .map_err(|_| MultisigError::Dependency)?;
    let actual = cell_deps
        .get(&request.policy.version.sdk().script_id())
        .ok_or(MultisigError::Dependency)?;
    let (expected_hash, expected_index) = pinned_dep(request.network, request.policy.version)?;
    let actual_index: u32 = actual.0.out_point().index().unpack();
    if actual.0.out_point().tx_hash().as_slice() != expected_hash.as_bytes()
        || actual_index != expected_index
        || actual.0.dep_type() != ckb_types::core::DepType::DepGroup.into()
    {
        return Err(MultisigError::Dependency);
    }
    let mut collector = DefaultCellCollector::new_with_timeout(
        request.node_url,
        std::time::Duration::from_secs(15),
    )
    .map_err(|_| MultisigError::ClientConfiguration)?;
    collector.set_acceptable_indexer_leftbehind(10);
    let header_deps = DefaultHeaderDepResolver::new(request.node_url);
    let tx_deps = DefaultTransactionDependencyProvider::new(request.node_url, 10);
    let (unsigned, fee) = build_multisig_transfer(
        request.policy,
        sender_lock,
        output,
        request.fee_rate,
        &mut collector,
        &cell_deps,
        &header_deps,
        &tx_deps,
    )?;
    if fee > request.max_fee_shannons {
        return Err(MultisigError::FeeTooHigh {
            actual: fee,
            limit: request.max_fee_shannons,
        });
    }
    Ok(PreparedTransfer {
        fee_shannons: fee,
        indexer_tip_before_build: source.initial_indexer_tip(),
        unsigned,
    })
}

pub(crate) fn pinned_dep(
    network: NetworkType,
    version: MultisigVersion,
) -> Result<(H256, u32), MultisigError> {
    let hash = match (network, version) {
        (NetworkType::Mainnet, MultisigVersion::Legacy) => {
            "71a7ba8fc96349fea0ed3a5c47992e3b4084b031a42264a018e0072e8172e46c"
        }
        (NetworkType::Testnet, MultisigVersion::Legacy) => {
            "f8de3bb47d055cdf460d93a2a6e1b05f7432f9777c8c474abf4eec1d4aee5d37"
        }
        (NetworkType::Mainnet, MultisigVersion::V2) => {
            "6888aa39ab30c570c2c30d9d5684d3769bf77265a7973211a3c087fe8efbf738"
        }
        (NetworkType::Testnet, MultisigVersion::V2) => {
            "2eefdeb21f3a3edf697c28a52601b4419806ed60bb427420455cc29a090b26d5"
        }
        _ => return Err(MultisigError::Dependency),
    };
    let index = if version == MultisigVersion::Legacy {
        1
    } else {
        0
    };
    Ok((H256::from_str(hash).expect("fixed hash"), index))
}

#[allow(clippy::too_many_arguments)]
fn build_multisig_transfer(
    policy: &MultisigPolicy,
    sender_lock: Script,
    output: CellOutput,
    fee_rate: u64,
    collector: &mut dyn CellCollector,
    cell_deps: &dyn CellDepResolver,
    header_deps: &dyn HeaderDepResolver,
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<(TransactionView, u64), MultisigError> {
    let config = policy.sdk_config()?;
    let placeholder = config.placeholder_witness();
    let balancer = CapacityBalancer::new_simple(sender_lock.clone(), placeholder.clone(), fee_rate);
    let builder = CapacityTransferBuilder::new(vec![(output.clone(), Bytes::default())]);
    let unsigned = builder.build_balanced(
        collector,
        cell_deps,
        header_deps,
        tx_deps,
        &balancer,
        &HashMap::new(),
    )?;
    let witness = unsigned
        .witnesses()
        .get(0)
        .ok_or(MultisigError::Placeholder)?;
    let witness =
        WitnessArgs::from_slice(&witness.raw_data()).map_err(|_| MultisigError::Placeholder)?;
    if witness.lock().to_opt().map(|lock| lock.raw_data())
        != placeholder.lock().to_opt().map(|lock| lock.raw_data())
    {
        return Err(MultisigError::Placeholder);
    }
    let fee = crate::transfer::validate_plain_transfer(&unsigned, &sender_lock, &output, tx_deps)?;
    let minimum = FeeRate::from_u64(fee_rate)
        .fee(unsigned.data().as_reader().serialized_size_in_block() as u64)
        .as_u64();
    if fee < minimum {
        return Err(MultisigError::FeeRate);
    }
    Ok((unsigned, fee))
}

/// Sign a freshly prepared plan with all required independent signer vaults.
/// The returned transaction must still pass node script validation before send.
pub fn sign_prepared_multisig_transfer(
    prepared: PreparedTransfer,
    policy: &MultisigPolicy,
    signers: &[MultisigSigner<'_>],
    node_url: &str,
) -> Result<SignedTransfer, MultisigError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_multisig_view(prepared.unsigned, policy, signers, &tx_deps)?;
    Ok(SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

fn sign_multisig_view(
    unsigned: TransactionView,
    policy: &MultisigPolicy,
    signers: &[MultisigSigner<'_>],
    tx_deps: &dyn TransactionDependencyProvider,
) -> Result<TransactionView, MultisigError> {
    let config = policy.sdk_config()?;
    let mut keys = Vec::with_capacity(signers.len());
    let mut present = HashSet::new();
    for signer in signers {
        let key = match signer {
            MultisigSigner::Mnemonic {
                phrase,
                branch,
                index,
            } => crate::signing::derive_key(phrase, *branch, *index)?,
            MultisigSigner::MasterKey {
                master,
                branch,
                index,
            } => crate::signing::derive_key_from_master(master, *branch, *index)?,
        };
        let public = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &key);
        let mut hash = [0u8; 32];
        let mut hasher = Blake2bBuilder::new(32)
            .personal(b"ckb-default-hash")
            .build();
        hasher.update(&public.serialize());
        hasher.finalize(&mut hash);
        let signer_id = H160::from_slice(&hash[..20]).expect("fixed signer hash length");
        if !config.contains_address(&signer_id) {
            return Err(MultisigError::UnknownSigner);
        }
        if present.insert(signer_id) {
            keys.push(key);
        }
    }
    if present.len() < usize::from(policy.threshold)
        || !config.sighash_addresses()[..usize::from(policy.require_first)]
            .iter()
            .all(|id| present.contains(id))
    {
        return Err(MultisigError::InsufficientSigners);
    }
    let signer = SecpCkbRawKeySigner::new_with_secret_keys(keys);
    let signer = SecpMultisigScriptSigner::new(Box::new(signer), config);
    let unlocker = SecpMultisigUnlocker::new(signer);
    let mut unlockers: HashMap<ScriptId, Box<dyn ScriptUnlocker>> = HashMap::new();
    unlockers.insert(policy.version.sdk().script_id(), Box::new(unlocker));
    let expected_hash = unsigned.hash();
    let (signed, still_locked) = unlock_tx(unsigned, tx_deps, &unlockers)?;
    if !still_locked.is_empty() {
        return Err(MultisigError::InsufficientSigners);
    }
    if signed.hash() != expected_hash {
        return Err(MultisigError::TransactionChanged);
    }
    Ok(signed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Branch, NeuronAccount};
    use ckb_sdk::test_util::{Context, random_out_point};
    use ckb_types::core::DepType;
    use ckb_types::packed::{CellDep, CellOutput};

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

    #[test]
    fn signer_addresses_must_be_standard_and_on_the_selected_network() {
        let account = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about")
            .unwrap();
        let testnet = account
            .address(Branch::Receiving, 0, NetworkType::Testnet)
            .unwrap();
        let policy = MultisigPolicy::from_signer_addresses(
            MultisigVersion::V2,
            0,
            1,
            NetworkType::Testnet,
            std::slice::from_ref(&testnet),
        )
        .unwrap();
        assert_eq!(policy.signer_blake160s.len(), 1);
        assert!(matches!(
            MultisigPolicy::from_signer_addresses(
                MultisigVersion::V2,
                0,
                1,
                NetworkType::Mainnet,
                &[testnet]
            ),
            Err(MultisigError::InvalidSignerAddress)
        ));
    }

    #[test]
    fn unsigned_multisig_transfer_preserves_policy_sized_witness_and_fee() {
        let policy =
            MultisigPolicy::new(MultisigVersion::V2, 1, 2, vec![A.into(), B.into()]).unwrap();
        let sender = Address::from_str(&policy.address(NetworkType::Testnet).unwrap()).unwrap();
        let sender_lock = Script::from(&sender);
        let receiver = NeuronAccount::from_mnemonic("abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about")
            .unwrap()
            .address(Branch::Receiving, 0, NetworkType::Testnet)
            .unwrap();
        let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
        let output = CellOutput::new_builder()
            .capacity(100 * 100_000_000u64)
            .lock(receiver_lock)
            .build();
        let mut context = Context::default();
        context.add_simple_live_cell(
            random_out_point(),
            sender_lock.clone(),
            Some(200 * 100_000_000),
        );
        let dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
        context.add_cell_dep_map(policy.version.sdk().script_id(), dep);
        let (tx, fee) = build_multisig_transfer(
            &policy,
            sender_lock,
            output,
            1_000,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        assert!(fee > 0);
        let witness = WitnessArgs::from_slice(&tx.witnesses().get(0).unwrap().raw_data()).unwrap();
        let lock = witness.lock().to_opt().unwrap().raw_data();
        let prefix = policy.witness_data().unwrap();
        assert_eq!(&lock[..prefix.len()], prefix);
        assert_eq!(lock.len(), prefix.len() + 65 * 2);
        assert!(lock[prefix.len()..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn two_independent_hd_keys_complete_multisig_signature() {
        const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let signer_ids = [Branch::Receiving, Branch::Change].map(|branch| {
            let address = account.address(branch, 0, NetworkType::Testnet).unwrap();
            hex::encode(Address::from_str(&address).unwrap().payload().args())
        });
        let policy =
            MultisigPolicy::new(MultisigVersion::Legacy, 1, 2, signer_ids.to_vec()).unwrap();
        let sender = Address::from_str(&policy.address(NetworkType::Testnet).unwrap()).unwrap();
        let sender_lock = Script::from(&sender);
        let receiver_lock = Script::from(
            &Address::from_str(
                &account
                    .address(Branch::Receiving, 1, NetworkType::Testnet)
                    .unwrap(),
            )
            .unwrap(),
        );
        let output = CellOutput::new_builder()
            .capacity(100 * 100_000_000u64)
            .lock(receiver_lock)
            .build();
        let mut context = Context::default();
        context.add_simple_live_cell(
            random_out_point(),
            sender_lock.clone(),
            Some(200 * 100_000_000),
        );
        let dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
        context.add_cell_dep_map(policy.version.sdk().script_id(), dep);
        let (unsigned, _) = build_multisig_transfer(
            &policy,
            sender_lock,
            output,
            1_000,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        let first = MultisigSigner::Mnemonic {
            phrase: PHRASE,
            branch: Branch::Receiving,
            index: 0,
        };
        assert!(matches!(
            sign_multisig_view(unsigned.clone(), &policy, &[first], &context),
            Err(MultisigError::InsufficientSigners)
        ));
        let both = [
            MultisigSigner::Mnemonic {
                phrase: PHRASE,
                branch: Branch::Receiving,
                index: 0,
            },
            MultisigSigner::Mnemonic {
                phrase: PHRASE,
                branch: Branch::Change,
                index: 0,
            },
        ];
        let signed = sign_multisig_view(unsigned.clone(), &policy, &both, &context).unwrap();
        assert_eq!(signed.hash(), unsigned.hash());
        let witness =
            WitnessArgs::from_slice(&signed.witnesses().get(0).unwrap().raw_data()).unwrap();
        let lock = witness.lock().to_opt().unwrap().raw_data();
        let prefix = policy.witness_data().unwrap();
        assert_eq!(&lock[..prefix.len()], prefix);
        assert!(
            lock[prefix.len()..]
                .as_chunks::<65>()
                .0
                .iter()
                .all(|signature| signature.iter().any(|byte| *byte != 0))
        );
    }
}
