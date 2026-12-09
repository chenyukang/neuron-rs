//! Portable, testnet-only packages for basic sUDT and xUDT transfers.
//!
//! The package carries the unsigned token transaction and every parent
//! transaction of its inputs. A disconnected signer recomputes the
//! transaction hash, the exact token type, the token totals, the output locks,
//! the dependency set, and the fee before signing. Parents authenticate the
//! input cells by hash; submission still has to validate the signed
//! transaction against a synced node because a parent does not prove liveness.

use crate::offline::{
    OfflineError, checked_view, fetch_parents, parse_address, testnet_sighash_dep_group,
};
use crate::signing::{sign_view, sign_view_from_master};
use crate::transfer::is_standard_sighash_lock;
use crate::xudt::{
    basic_sudt_type_from_args, basic_xudt_type_from_args, pinned_sudt_dep, pinned_xudt_dep,
    validate_transfer,
};
use crate::{Branch, DescriptorNetwork, PreparedTransfer};
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::traits::OffchainTransactionDependencyProvider;
use ckb_sdk::types::NetworkType;
use ckb_types::H256;
use ckb_types::core::TransactionView;
use ckb_types::packed::{CellDep, Script, WitnessArgs};
use ckb_types::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const VERSION: u8 = 1;
const MAX_INPUTS: usize = 100;
const MAX_FEE_SHANNONS: u64 = 100_000_000;
const MAX_AMOUNT_DIGITS: usize = 39;

/// Basic token standard carried by a portable package. Only deployments whose
/// code hash is pinned in this crate and whose type args have no extensions
/// are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfflineTokenStandard {
    Sudt,
    Xudt,
}

impl OfflineTokenStandard {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sudt => "sUDT",
            Self::Xudt => "xUDT",
        }
    }

    fn type_script(self, type_args: &str) -> Result<Script, OfflineError> {
        match self {
            Self::Sudt => basic_sudt_type_from_args(type_args, NetworkType::Testnet),
            Self::Xudt => basic_xudt_type_from_args(type_args),
        }
        .map_err(|_| OfflineError::TokenMismatch)
    }

    fn cell_dep(self) -> Result<CellDep, OfflineError> {
        match self {
            Self::Sudt => pinned_sudt_dep(NetworkType::Testnet),
            Self::Xudt => pinned_xudt_dep(NetworkType::Testnet),
        }
        .map_err(|_| OfflineError::TokenMismatch)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineTokenTransferPackage {
    pub version: u8,
    pub network: DescriptorNetwork,
    pub standard: OfflineTokenStandard,
    pub type_args: String,
    pub sender: String,
    pub receiver: String,
    pub sender_branch: Branch,
    pub sender_index: u32,
    /// Decimal token units. Stored as a string so JSON consumers that use
    /// doubles cannot round a `u128` amount.
    pub amount: String,
    pub fee_shannons: u64,
    pub fee_rate: u64,
    pub transaction: JsonTransactionView,
    pub parents: Vec<JsonTransactionView>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OfflineSignedTokenTransfer {
    pub version: u8,
    pub unsigned: OfflineTokenTransferPackage,
    pub signed_transaction: JsonTransactionView,
}

#[derive(Debug, Clone, Serialize)]
pub struct OfflineTokenReview {
    pub network: DescriptorNetwork,
    pub standard: OfflineTokenStandard,
    pub type_args: String,
    pub sender: String,
    pub receiver: String,
    pub sender_branch: Branch,
    pub sender_index: u32,
    pub amount: String,
    pub fee_shannons: u64,
    pub fee_rate: u64,
    pub input_count: usize,
    pub token_input_count: usize,
    pub output_count: usize,
    pub transaction_hash: H256,
}

struct VerifiedTokenPackage {
    transaction: TransactionView,
    provider: OffchainTransactionDependencyProvider,
    review: OfflineTokenReview,
}

/// Export a reviewed online token plan with the full parent transactions, then
/// re-verify the package without any node access before returning it.
#[allow(clippy::too_many_arguments)]
pub fn create_offline_token_package(
    prepared: &PreparedTransfer,
    standard: OfflineTokenStandard,
    network: DescriptorNetwork,
    type_args: &str,
    sender: &str,
    receiver: &str,
    branch: Branch,
    index: u32,
    amount: u128,
    fee_rate: u64,
    node_url: &str,
) -> Result<OfflineTokenTransferPackage, OfflineError> {
    if network != DescriptorNetwork::Testnet {
        return Err(OfflineError::MainnetDisabled);
    }
    if amount == 0 || fee_rate == 0 {
        return Err(OfflineError::TokenMismatch);
    }
    let parents = fetch_parents(&prepared.transaction(), node_url)?;
    let package = OfflineTokenTransferPackage {
        version: VERSION,
        network,
        standard,
        type_args: type_args.trim_start_matches("0x").to_ascii_lowercase(),
        sender: sender.to_owned(),
        receiver: receiver.to_owned(),
        sender_branch: branch,
        sender_index: index,
        amount: amount.to_string(),
        fee_shannons: prepared.fee_shannons,
        fee_rate,
        transaction: prepared.transaction(),
        parents,
    };
    package.verify()?;
    Ok(package)
}

/// Parse a token amount from a package or prompt. Only unsigned decimal
/// digits without leading zeros are accepted so a manifest cannot carry a
/// value that a JSON consumer would round or reinterpret.
pub fn parse_token_amount(amount: &str) -> Result<u128, OfflineError> {
    if amount.is_empty()
        || amount.len() > MAX_AMOUNT_DIGITS
        || !amount.bytes().all(|byte| byte.is_ascii_digit())
        || (amount.len() > 1 && amount.starts_with('0'))
    {
        return Err(OfflineError::TokenMismatch);
    }
    amount
        .parse::<u128>()
        .map_err(|_| OfflineError::TokenMismatch)
}

impl OfflineTokenTransferPackage {
    /// Recompute the transaction hash, token totals, outputs, and fee without
    /// node access. The returned values are suitable for human review.
    pub fn review(&self) -> Result<OfflineTokenReview, OfflineError> {
        Ok(self.verify()?.review)
    }

    fn verify(&self) -> Result<VerifiedTokenPackage, OfflineError> {
        if self.version != VERSION {
            return Err(OfflineError::InvalidPackage);
        }
        if self.network != DescriptorNetwork::Testnet {
            return Err(OfflineError::MainnetDisabled);
        }
        let amount = parse_token_amount(&self.amount)?;
        let sender = parse_address(&self.sender)?;
        let receiver = parse_address(&self.receiver)?;
        let sender_lock = Script::from(&sender);
        let receiver_lock = Script::from(&receiver);
        if !is_standard_sighash_lock(&sender_lock) || !is_standard_sighash_lock(&receiver_lock) {
            return Err(OfflineError::UnsafeTransaction);
        }
        let type_script = self.standard.type_script(&self.type_args)?;
        let token_dep = self.standard.cell_dep()?;
        let transaction = checked_view(&self.transaction)?;
        let inputs = transaction.inputs();
        let outputs = transaction.outputs();
        if inputs.is_empty()
            || inputs.len() > MAX_INPUTS
            || outputs.is_empty()
            || outputs.len() > 3
            || transaction.version() != 0u32
            || !transaction.header_deps().is_empty()
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        let deps = transaction.cell_deps();
        let sighash_dep = testnet_sighash_dep_group();
        if deps.len() != 2
            || !deps.clone().into_iter().any(|dep| dep == token_dep)
            || !deps.into_iter().any(|dep| dep == sighash_dep)
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        let witnesses = transaction.witnesses();
        if witnesses.len() != inputs.len()
            || witnesses.get(0).is_none_or(|witness| {
                let Ok(args) = WitnessArgs::from_slice(&witness.raw_data()) else {
                    return true;
                };
                args.lock().to_opt().is_none_or(|lock| {
                    let data = lock.raw_data();
                    data.len() != 65 || data.iter().any(|byte| *byte != 0)
                }) || args.input_type().to_opt().is_some()
                    || args.output_type().to_opt().is_some()
            })
            || witnesses.into_iter().skip(1).any(|witness| {
                if witness.raw_data().is_empty() {
                    return false;
                }
                let Ok(args) = WitnessArgs::from_slice(&witness.raw_data()) else {
                    return true;
                };
                args.lock().to_opt().is_none_or(|lock| {
                    let data = lock.raw_data();
                    data.len() != 65 || data.iter().any(|byte| *byte != 0)
                }) || args.input_type().to_opt().is_some()
                    || args.output_type().to_opt().is_some()
            })
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        let mut parents = HashMap::new();
        for parent in &self.parents {
            let view = checked_view(parent)?;
            if parents.insert(parent.hash.clone(), view).is_some() {
                return Err(OfflineError::ParentMismatch);
            }
        }
        let mut referenced = HashSet::new();
        let mut seen_outpoints = HashSet::new();
        let mut provider = OffchainTransactionDependencyProvider::default();
        let mut token_points = Vec::new();
        let mut token_total = 0u128;
        for input in inputs {
            let out_point = input.previous_output();
            if !seen_outpoints.insert(out_point.clone()) {
                return Err(OfflineError::UnsafeInput);
            }
            let hash: H256 = out_point.tx_hash().unpack();
            referenced.insert(hash.clone());
            let parent = parents.get(&hash).ok_or(OfflineError::ParentMismatch)?;
            let index: u32 = out_point.index().unpack();
            let output = parent
                .output(index as usize)
                .ok_or(OfflineError::ParentMismatch)?;
            let data = parent
                .outputs_data()
                .get(index as usize)
                .ok_or(OfflineError::ParentMismatch)?
                .raw_data();
            if output.type_().to_opt().as_ref() == Some(&type_script) {
                if data.len() != 16 {
                    return Err(OfflineError::TokenMismatch);
                }
                let value =
                    u128::from_le_bytes(data.as_ref().try_into().expect("16 checked bytes"));
                token_total = token_total
                    .checked_add(value)
                    .ok_or(OfflineError::AmountMismatch)?;
                token_points.push(out_point.clone());
            }
            provider.cells.insert((hash, index), (output, data));
        }
        if referenced.len() != parents.len() {
            return Err(OfflineError::ParentMismatch);
        }
        validate_transfer(
            &transaction,
            &sender_lock,
            &receiver_lock,
            &type_script,
            &token_points,
            token_total,
            amount,
            &token_dep,
            &provider,
            self.fee_rate,
        )
        .map_err(|_| OfflineError::UnsafeTransaction)?;
        let mut input_capacity = 0u64;
        for (output, _) in provider.cells.values() {
            input_capacity = input_capacity
                .checked_add(output.capacity().unpack())
                .ok_or(OfflineError::AmountMismatch)?;
        }
        let output_capacity = outputs
            .into_iter()
            .try_fold(0u64, |total, output| {
                total.checked_add(output.capacity().unpack())
            })
            .ok_or(OfflineError::AmountMismatch)?;
        let fee = input_capacity
            .checked_sub(output_capacity)
            .ok_or(OfflineError::AmountMismatch)?;
        if fee == 0 || fee > MAX_FEE_SHANNONS || fee != self.fee_shannons {
            return Err(OfflineError::AmountMismatch);
        }
        let review = OfflineTokenReview {
            network: self.network,
            standard: self.standard,
            type_args: self.type_args.clone(),
            sender: self.sender.clone(),
            receiver: self.receiver.clone(),
            sender_branch: self.sender_branch,
            sender_index: self.sender_index,
            amount: amount.to_string(),
            fee_shannons: fee,
            fee_rate: self.fee_rate,
            input_count: transaction.inputs().len(),
            token_input_count: token_points.len(),
            output_count: transaction.outputs().len(),
            transaction_hash: self.transaction.hash.clone(),
        };
        Ok(VerifiedTokenPackage {
            transaction,
            provider,
            review,
        })
    }

    pub fn sign_with_mnemonic(
        &self,
        phrase: &str,
    ) -> Result<OfflineSignedTokenTransfer, OfflineError> {
        let verified = self.verify()?;
        let signed = sign_view(
            verified.transaction,
            &verified.provider,
            phrase,
            self.sender_branch,
            self.sender_index,
            NetworkType::Testnet,
            &self.sender,
        )
        .map_err(|error| OfflineError::Signing(Box::new(error)))?;
        Ok(OfflineSignedTokenTransfer {
            version: VERSION,
            unsigned: self.clone(),
            signed_transaction: JsonTransactionView::from(signed),
        })
    }

    pub fn sign_with_master(
        &self,
        master: &[u8; 64],
    ) -> Result<OfflineSignedTokenTransfer, OfflineError> {
        let verified = self.verify()?;
        let signed = sign_view_from_master(
            verified.transaction,
            &verified.provider,
            master,
            self.sender_branch,
            self.sender_index,
            NetworkType::Testnet,
            &self.sender,
        )
        .map_err(|error| OfflineError::Signing(Box::new(error)))?;
        Ok(OfflineSignedTokenTransfer {
            version: VERSION,
            unsigned: self.clone(),
            signed_transaction: JsonTransactionView::from(signed),
        })
    }
}

impl OfflineSignedTokenTransfer {
    pub fn review(&self) -> Result<OfflineTokenReview, OfflineError> {
        if self.version != VERSION {
            return Err(OfflineError::InvalidPackage);
        }
        let review = self.unsigned.review()?;
        let signed = checked_view(&self.signed_transaction)?;
        if signed.hash() != review.transaction_hash.pack()
            || signed.data().raw().as_bytes()
                != checked_view(&self.unsigned.transaction)?
                    .data()
                    .raw()
                    .as_bytes()
        {
            return Err(OfflineError::UnsafeTransaction);
        }
        if signed.witnesses().len() != signed.inputs().len() {
            return Err(OfflineError::UnsafeTransaction);
        }
        Ok(review)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NeuronAccount;
    use crate::xudt::{basic_sudt_type, basic_xudt_type};
    use ckb_sdk::types::Address;
    use ckb_types::bytes::Bytes;
    use ckb_types::core::{DepType, TransactionBuilder};
    use ckb_types::packed::{CellInput, CellOutput, OutPoint};
    use std::str::FromStr;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    const TOKEN_INPUT: u128 = 100;
    const SENT: u128 = 40;

    fn locks() -> (Script, Script) {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let sender = Address::from_str(
            &account
                .address(Branch::Receiving, 0, NetworkType::Testnet)
                .unwrap(),
        )
        .unwrap();
        let receiver = Address::from_str(
            &account
                .address(Branch::Receiving, 1, NetworkType::Testnet)
                .unwrap(),
        )
        .unwrap();
        (Script::from(&sender), Script::from(&receiver))
    }

    fn package_with(standard: OfflineTokenStandard) -> OfflineTokenTransferPackage {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let sender_address = account
            .address(Branch::Receiving, 0, NetworkType::Testnet)
            .unwrap();
        let receiver_address = account
            .address(Branch::Receiving, 1, NetworkType::Testnet)
            .unwrap();
        let (sender_lock, receiver_lock) = locks();
        let (type_script, type_args) = match standard {
            OfflineTokenStandard::Sudt => {
                let script = basic_sudt_type(&sender_lock, NetworkType::Testnet).unwrap();
                let args = hex::encode(script.args().raw_data());
                (script, args)
            }
            OfflineTokenStandard::Xudt => {
                let script = basic_xudt_type(&sender_lock);
                let args = hex::encode(script.args().raw_data());
                (script, args)
            }
        };
        let token_output = CellOutput::new_builder()
            .capacity(20_000_000_000u64)
            .lock(sender_lock.clone())
            .type_(Some(type_script.clone()).pack())
            .build();
        let token_parent = TransactionBuilder::default()
            .output(token_output)
            .output_data(Bytes::copy_from_slice(&TOKEN_INPUT.to_le_bytes()).pack())
            .build();
        let plain_output = CellOutput::new_builder()
            .capacity(30_000_000_000u64)
            .lock(sender_lock.clone())
            .build();
        let plain_parent = TransactionBuilder::default()
            .output(plain_output)
            .output_data(Bytes::new().pack())
            .build();
        let placeholder = WitnessArgs::new_builder()
            .lock(Some(Bytes::from(vec![0u8; 65])).pack())
            .build();
        let receiver_token = CellOutput::new_builder()
            .capacity(16_100_000_000u64)
            .lock(receiver_lock)
            .type_(Some(type_script.clone()).pack())
            .build();
        let change_token = CellOutput::new_builder()
            .capacity(16_100_000_000u64)
            .lock(sender_lock.clone())
            .type_(Some(type_script).pack())
            .build();
        let plain_change = CellOutput::new_builder()
            .capacity(17_799_980_000u64)
            .lock(sender_lock)
            .build();
        let child = TransactionBuilder::default()
            .cell_dep(standard.cell_dep().unwrap())
            .cell_dep(testnet_sighash_dep_group())
            .input(CellInput::new(OutPoint::new(token_parent.hash(), 0), 0))
            .input(CellInput::new(OutPoint::new(plain_parent.hash(), 0), 0))
            .output(receiver_token)
            .output(change_token)
            .output(plain_change)
            .output_data(Bytes::copy_from_slice(&SENT.to_le_bytes()).pack())
            .output_data(Bytes::copy_from_slice(&(TOKEN_INPUT - SENT).to_le_bytes()).pack())
            .output_data(Bytes::new().pack())
            .witness(placeholder.as_bytes().pack())
            .witness(Bytes::new().pack())
            .build();
        OfflineTokenTransferPackage {
            version: VERSION,
            network: DescriptorNetwork::Testnet,
            standard,
            type_args,
            sender: sender_address,
            receiver: receiver_address,
            sender_branch: Branch::Receiving,
            sender_index: 0,
            amount: SENT.to_string(),
            fee_shannons: 20_000,
            fee_rate: 1_000,
            transaction: JsonTransactionView::from(child),
            parents: vec![
                JsonTransactionView::from(token_parent),
                JsonTransactionView::from(plain_parent),
            ],
        }
    }

    #[test]
    fn sudt_package_recomputes_totals_and_signs_offline() {
        let package = package_with(OfflineTokenStandard::Sudt);
        let review = package.review().unwrap();
        assert_eq!(review.standard, OfflineTokenStandard::Sudt);
        assert_eq!(review.amount, "40");
        assert_eq!(review.fee_shannons, 20_000);
        assert_eq!(review.token_input_count, 1);
        assert_eq!(review.input_count, 2);
        assert_eq!(review.output_count, 3);
        let signed = package.sign_with_mnemonic(PHRASE).unwrap();
        assert_eq!(
            signed.review().unwrap().transaction_hash,
            review.transaction_hash
        );
        let signed_view = checked_view(&signed.signed_transaction).unwrap();
        for witness in signed_view.witnesses() {
            let bytes = witness.raw_data();
            if bytes.is_empty() {
                continue;
            }
            let args = WitnessArgs::from_slice(&bytes).unwrap();
            assert_eq!(args.lock().to_opt().unwrap().raw_data().len(), 65);
        }
    }

    #[test]
    fn xudt_package_accepts_only_basic_extension_free_types() {
        let package = package_with(OfflineTokenStandard::Xudt);
        assert!(package.review().is_ok());

        let mut tampered = package.clone();
        tampered.type_args = hex::encode([1u8; 36]);
        assert!(matches!(
            tampered.review(),
            Err(OfflineError::UnsafeTransaction | OfflineError::TokenMismatch)
        ));

        let mut extended = package_with(OfflineTokenStandard::Xudt);
        let mut args = hex::decode(&extended.type_args).unwrap();
        args[32] = 1;
        extended.type_args = hex::encode(args);
        assert!(matches!(
            extended.review(),
            Err(OfflineError::TokenMismatch)
        ));
    }

    #[test]
    fn tampering_with_amount_fee_or_parent_fails_closed() {
        let package = package_with(OfflineTokenStandard::Sudt);

        let mut tampered = package.clone();
        tampered.amount = (SENT + 1).to_string();
        assert!(tampered.review().is_err());

        // A token amount above the sum of the token inputs must fail instead of
        // underflowing inside the shared transfer validator.
        let mut tampered = package.clone();
        tampered.amount = (TOKEN_INPUT + 1).to_string();
        assert!(matches!(
            tampered.review(),
            Err(OfflineError::UnsafeTransaction)
        ));

        let mut tampered = package.clone();
        tampered.amount = "040".into();
        assert!(matches!(
            tampered.review(),
            Err(OfflineError::TokenMismatch)
        ));

        let mut tampered = package.clone();
        tampered.fee_shannons = 20_001;
        assert!(matches!(
            tampered.review(),
            Err(OfflineError::AmountMismatch)
        ));

        let mut tampered = package.clone();
        tampered.fee_rate = 100_000;
        assert!(tampered.review().is_err());

        let mut tampered = package.clone();
        tampered.parents[1].inner.outputs[0].capacity = 1u64.into();
        assert!(matches!(tampered.review(), Err(OfflineError::HashMismatch)));

        let mut tampered = package.clone();
        tampered.sender_index = 1;
        assert!(matches!(
            tampered.sign_with_mnemonic(PHRASE),
            Err(OfflineError::Signing(_))
        ));

        let mut tampered = package;
        tampered.network = DescriptorNetwork::Mainnet;
        assert!(matches!(
            tampered.review(),
            Err(OfflineError::MainnetDisabled)
        ));
    }

    #[test]
    fn token_package_rejects_a_plain_only_plan() {
        let package = package_with(OfflineTokenStandard::Sudt);
        let mut tampered = package.clone();
        tampered.standard = OfflineTokenStandard::Xudt;
        tampered.type_args = hex::encode([2u8; 36]);
        assert!(tampered.review().is_err());
    }

    #[test]
    fn sighash_dep_group_matches_the_offline_plain_package_pin() {
        let dep = testnet_sighash_dep_group();
        assert_eq!(dep.dep_type(), DepType::DepGroup.into());
        let index: u32 = dep.out_point().index().unpack();
        assert_eq!(index, 0);
        let hash: H256 = dep.out_point().tx_hash().unpack();
        assert_eq!(
            format!("{hash:#x}").trim_start_matches("0x"),
            crate::offline::TESTNET_SIGHASH_DEP_TX
        );
    }
}
