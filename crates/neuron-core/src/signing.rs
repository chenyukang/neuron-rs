use crate::{Branch, DeriveError, PreparedTransfer, SensitiveXpriv};
use bip39::{Language, Mnemonic};
use bitcoin::Network as BitcoinNetwork;
use bitcoin::bip32::{DerivationPath, Xpriv};
use bitcoin::secp256k1::Secp256k1;
use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::constants::{ACP_TYPE_HASH_AGGRON, ACP_TYPE_HASH_LINA, SIGHASH_TYPE_HASH};
use ckb_sdk::traits::{
    DefaultTransactionDependencyProvider, SecpCkbRawKeySigner, TransactionDependencyProvider,
};
use ckb_sdk::tx_builder::unlock_tx;
use ckb_sdk::types::{Address, AddressPayload, NetworkType, ScriptId};
use ckb_sdk::unlock::{
    AcpUnlocker, ChequeAction, ChequeUnlocker, ScriptUnlocker, SecpSighashUnlocker,
};
use ckb_types::core::TransactionView;
use std::collections::HashMap;
use std::str::FromStr;
use thiserror::Error;
use zeroize::Zeroizing;

pub struct SignedTransfer {
    pub transaction: JsonTransactionView,
    pub fee_shannons: u64,
}

#[derive(Debug, Error)]
pub enum SignError {
    #[error(transparent)]
    Derive(#[from] DeriveError),
    #[error("Could not convert the derived signing key")]
    SecretKey,
    #[error("The recovery phrase does not control the requested sender address")]
    WrongSender,
    #[error("Could not sign the transaction: {0}")]
    Unlock(#[from] ckb_sdk::unlock::UnlockError),
    #[error("The transaction contains lock groups that this key cannot sign")]
    StillLocked,
    #[error("Signing unexpectedly changed the transaction inputs or outputs")]
    TransactionChanged,
}

/// Sign an already reviewed plan, without broadcasting it.
pub fn sign_prepared_transfer(
    prepared: PreparedTransfer,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_view(
        prepared.unsigned,
        &tx_deps,
        phrase,
        branch,
        index,
        network,
        expected_sender,
    )?;
    Ok(SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

/// Sign a reviewed transfer using an imported Neuron master extended key.
pub fn sign_prepared_transfer_from_master(
    prepared: PreparedTransfer,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
    node_url: &str,
) -> Result<SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let key = derive_key_from_master(master, branch, index)?;
    let signed = sign_view_with_key(prepared.unsigned, &tx_deps, key, network, expected_sender)?;
    Ok(SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

pub fn sign_prepared_cheque_claim(
    prepared: PreparedTransfer,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    receiver: &str,
    node_url: &str,
) -> Result<SignedTransfer, SignError> {
    let key = derive_key(phrase, branch, index)?;
    sign_cheque_with_key(
        prepared,
        key,
        network,
        receiver,
        node_url,
        AcpSigning::ChequeClaim,
    )
}

pub fn sign_prepared_cheque_claim_from_master(
    prepared: PreparedTransfer,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    receiver: &str,
    node_url: &str,
) -> Result<SignedTransfer, SignError> {
    let key = derive_key_from_master(master, branch, index)?;
    sign_cheque_with_key(
        prepared,
        key,
        network,
        receiver,
        node_url,
        AcpSigning::ChequeClaim,
    )
}

pub fn sign_prepared_cheque_withdrawal(
    prepared: PreparedTransfer,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    sender: &str,
    node_url: &str,
) -> Result<SignedTransfer, SignError> {
    let key = derive_key(phrase, branch, index)?;
    sign_cheque_with_key(
        prepared,
        key,
        network,
        sender,
        node_url,
        AcpSigning::ChequeWithdraw,
    )
}

pub fn sign_prepared_cheque_withdrawal_from_master(
    prepared: PreparedTransfer,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    sender: &str,
    node_url: &str,
) -> Result<SignedTransfer, SignError> {
    let key = derive_key_from_master(master, branch, index)?;
    sign_cheque_with_key(
        prepared,
        key,
        network,
        sender,
        node_url,
        AcpSigning::ChequeWithdraw,
    )
}

fn sign_cheque_with_key(
    prepared: PreparedTransfer,
    key: secp256k1::SecretKey,
    network: NetworkType,
    signer_address: &str,
    node_url: &str,
    mode: AcpSigning,
) -> Result<SignedTransfer, SignError> {
    let tx_deps = DefaultTransactionDependencyProvider::new(node_url, 10);
    let signed = sign_view_with_key_mode(
        prepared.unsigned,
        &tx_deps,
        key,
        network,
        signer_address,
        mode,
    )?;
    Ok(SignedTransfer {
        transaction: JsonTransactionView::from(signed),
        fee_shannons: prepared.fee_shannons,
    })
}

pub(crate) fn sign_view(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    let key = derive_key(phrase, branch, index)?;
    sign_view_with_key(unsigned, tx_deps, key, network, expected_sender)
}

pub(crate) fn sign_view_from_master(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    let key = derive_key_from_master(master, branch, index)?;
    sign_view_with_key(unsigned, tx_deps, key, network, expected_sender)
}

fn sign_view_with_key(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    key: secp256k1::SecretKey,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    sign_view_with_key_mode(
        unsigned,
        tx_deps,
        key,
        network,
        expected_sender,
        AcpSigning::None,
    )
}

#[derive(Clone, Copy)]
enum AcpSigning {
    None,
    Deposit,
    Owner,
    ChequeClaim,
    ChequeWithdraw,
}

pub(crate) fn sign_acp_view(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    let key = derive_key(phrase, branch, index)?;
    sign_view_with_key_mode(
        unsigned,
        tx_deps,
        key,
        network,
        expected_sender,
        AcpSigning::Deposit,
    )
}

pub(crate) fn sign_acp_view_from_master(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    let key = derive_key_from_master(master, branch, index)?;
    sign_view_with_key_mode(
        unsigned,
        tx_deps,
        key,
        network,
        expected_sender,
        AcpSigning::Deposit,
    )
}

pub(crate) fn sign_acp_owner_view(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    let key = derive_key(phrase, branch, index)?;
    sign_view_with_key_mode(
        unsigned,
        tx_deps,
        key,
        network,
        expected_sender,
        AcpSigning::Owner,
    )
}

pub(crate) fn sign_acp_owner_view_from_master(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    master: &[u8; 64],
    branch: Branch,
    index: u32,
    network: NetworkType,
    expected_sender: &str,
) -> Result<TransactionView, SignError> {
    let key = derive_key_from_master(master, branch, index)?;
    sign_view_with_key_mode(
        unsigned,
        tx_deps,
        key,
        network,
        expected_sender,
        AcpSigning::Owner,
    )
}

fn sign_view_with_key_mode(
    unsigned: TransactionView,
    tx_deps: &dyn TransactionDependencyProvider,
    key: secp256k1::SecretKey,
    network: NetworkType,
    expected_sender: &str,
    acp_signing: AcpSigning,
) -> Result<TransactionView, SignError> {
    let public = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &key);
    let address = Address::new(network, AddressPayload::from_pubkey(&public), true).to_string();
    if address != expected_sender {
        return Err(SignError::WrongSender);
    }
    let acp_key = if matches!(acp_signing, AcpSigning::Owner) {
        Some(key)
    } else {
        None
    };
    let signer = SecpCkbRawKeySigner::new_with_secret_keys(vec![key]);
    let unlocker = SecpSighashUnlocker::from(Box::new(signer) as Box<_>);
    let mut unlockers: HashMap<ScriptId, Box<dyn ScriptUnlocker>> = HashMap::new();
    unlockers.insert(ScriptId::new_type(SIGHASH_TYPE_HASH), Box::new(unlocker));
    if matches!(
        acp_signing,
        AcpSigning::Deposit | AcpSigning::Owner | AcpSigning::ChequeClaim
    ) {
        let acp_hash = match network {
            NetworkType::Mainnet => ACP_TYPE_HASH_LINA,
            NetworkType::Testnet => ACP_TYPE_HASH_AGGRON,
            _ => return Err(SignError::WrongSender),
        };
        let acp_signer = acp_key.map_or_else(SecpCkbRawKeySigner::default, |key| {
            SecpCkbRawKeySigner::new_with_secret_keys(vec![key])
        });
        unlockers.insert(
            ScriptId::new_type(acp_hash),
            Box::new(AcpUnlocker::from(Box::new(acp_signer) as Box<_>)),
        );
    }
    if matches!(
        acp_signing,
        AcpSigning::ChequeClaim | AcpSigning::ChequeWithdraw
    ) {
        let code_hash = match network {
            NetworkType::Mainnet => crate::cheque::MAINNET_CHEQUE_CODE_HASH,
            NetworkType::Testnet => crate::cheque::TESTNET_CHEQUE_CODE_HASH,
            _ => return Err(SignError::WrongSender),
        };
        let code_hash = ckb_types::H256::from_str(code_hash).expect("fixed cheque hash");
        let action = if matches!(acp_signing, AcpSigning::ChequeClaim) {
            ChequeAction::Claim
        } else {
            ChequeAction::Withdraw
        };
        unlockers.insert(
            ScriptId::new_type(code_hash),
            Box::new(ChequeUnlocker::from((
                Box::new(SecpCkbRawKeySigner::new_with_secret_keys(vec![key])) as Box<_>,
                action,
            ))),
        );
    }
    let expected_hash = unsigned.hash();
    let (signed, still_locked) = unlock_tx(unsigned, tx_deps, &unlockers)?;
    if !still_locked.is_empty() {
        return Err(SignError::StillLocked);
    }
    if signed.hash() != expected_hash {
        return Err(SignError::TransactionChanged);
    }
    Ok(signed)
}

pub(crate) fn derive_key_from_master(
    master: &[u8; 64],
    branch: Branch,
    index: u32,
) -> Result<secp256k1::SecretKey, SignError> {
    let root = crate::master_xpriv(master)?;
    let path = DerivationPath::from_str(&format!(
        "m/44'/309'/0'/{}/{}",
        branch.path_component(),
        index
    ))
    .map_err(DeriveError::Bip32)?;
    let child = SensitiveXpriv(
        root.0
            .derive_priv(&Secp256k1::new(), &path)
            .map_err(DeriveError::Bip32)?,
    );
    secp256k1::SecretKey::from_slice(&child.0.private_key.secret_bytes())
        .map_err(|_| SignError::SecretKey)
}

pub(crate) fn derive_key(
    phrase: &str,
    branch: Branch,
    index: u32,
) -> Result<secp256k1::SecretKey, SignError> {
    let mnemonic =
        Mnemonic::parse_in(Language::English, phrase).map_err(DeriveError::InvalidMnemonic)?;
    let seed = Zeroizing::new(mnemonic.to_seed(""));
    let secp = Secp256k1::new();
    let master = SensitiveXpriv(
        Xpriv::new_master(BitcoinNetwork::Bitcoin, &seed[..]).map_err(DeriveError::Bip32)?,
    );
    let path = DerivationPath::from_str(&format!(
        "m/44'/309'/0'/{}/{}",
        branch.path_component(),
        index
    ))
    .map_err(DeriveError::Bip32)?;
    let child = SensitiveXpriv(
        master
            .0
            .derive_priv(&secp, &path)
            .map_err(DeriveError::Bip32)?,
    );
    secp256k1::SecretKey::from_slice(&child.0.private_key.secret_bytes())
        .map_err(|_| SignError::SecretKey)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NeuronAccount;
    use ckb_sdk::test_util::{Context, random_out_point};
    use ckb_types::bytes::Bytes;
    use ckb_types::core::DepType;
    use ckb_types::packed::{CellDep, CellOutput, Script};
    use ckb_types::prelude::*;

    const PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn child_signing_key_matches_neuron_receive_and_change_addresses() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        for branch in [Branch::Receiving, Branch::Change] {
            let key = derive_key(PHRASE, branch, 1).unwrap();
            let public = secp256k1::PublicKey::from_secret_key(&secp256k1::Secp256k1::new(), &key);
            let address = Address::new(
                NetworkType::Testnet,
                AddressPayload::from_pubkey(&public),
                true,
            );
            assert_eq!(
                address.to_string(),
                account.address(branch, 1, NetworkType::Testnet).unwrap()
            );
        }
    }

    #[test]
    fn signs_only_the_matching_sender_lock() {
        let account = NeuronAccount::from_mnemonic(PHRASE).unwrap();
        let sender = account
            .address(Branch::Receiving, 0, NetworkType::Mainnet)
            .unwrap();
        let receiver = account
            .address(Branch::Change, 0, NetworkType::Mainnet)
            .unwrap();
        let sender_lock = Script::from(&Address::from_str(&sender).unwrap());
        let receiver_lock = Script::from(&Address::from_str(&receiver).unwrap());
        let mut context = Context::default();
        let input = random_out_point();
        context.add_simple_live_cell(input.clone(), sender_lock.clone(), Some(200 * 100_000_000));
        let dep = CellDep::new_builder()
            .out_point(random_out_point())
            .dep_type(DepType::Code)
            .build();
        context.add_cell_dep(dep.clone(), CellOutput::default(), Bytes::default(), None);
        context.add_cell_dep_map(ScriptId::new_type(SIGHASH_TYPE_HASH), dep);
        let output = CellOutput::new_builder()
            .capacity(100 * 100_000_000u64)
            .lock(receiver_lock)
            .build();
        let unsigned = crate::transfer::build_balanced_transfer(
            sender_lock,
            output,
            1_000,
            &mut context.to_live_cells_context(),
            &context,
            &context,
            &context,
        )
        .unwrap();
        let master: [u8; 64] = hex::decode("1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e")
            .unwrap().try_into().unwrap();
        let imported_signed = sign_view_with_key(
            unsigned.clone(),
            &context,
            derive_key_from_master(&master, Branch::Receiving, 0).unwrap(),
            NetworkType::Mainnet,
            &sender,
        )
        .unwrap();
        let signed = sign_view(
            unsigned.clone(),
            &context,
            PHRASE,
            Branch::Receiving,
            0,
            NetworkType::Mainnet,
            &sender,
        )
        .unwrap();
        assert_eq!(unsigned.hash(), signed.hash());
        assert_eq!(
            imported_signed.witnesses().as_slice(),
            signed.witnesses().as_slice()
        );
        assert_ne!(
            unsigned.witnesses().as_slice(),
            signed.witnesses().as_slice()
        );
        context.verify_tx_fee(&signed, 1_000).unwrap();
        assert!(matches!(
            sign_view(
                unsigned,
                &context,
                PHRASE,
                Branch::Receiving,
                0,
                NetworkType::Mainnet,
                &receiver,
            ),
            Err(SignError::WrongSender)
        ));
    }

    #[test]
    fn imported_master_key_matches_mnemonic_signing_key() {
        let master: [u8; 64] = hex::decode("1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e")
            .unwrap().try_into().unwrap();
        for branch in [Branch::Receiving, Branch::Change] {
            for index in [0, 1] {
                assert_eq!(
                    derive_key_from_master(&master, branch, index).unwrap(),
                    derive_key(PHRASE, branch, index).unwrap(),
                );
            }
        }
    }
}
