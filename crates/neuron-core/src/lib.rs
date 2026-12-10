//! Neuron-compatible account discovery primitives.
//!
//! This crate does not persist or log a mnemonic or private key. It only
//! derives public addresses; secure storage and signing are separate work.

use bip39::{Language, Mnemonic};
use bitcoin::Network as BitcoinNetwork;
use bitcoin::bip32::{ChainCode, ChildNumber, DerivationPath, Fingerprint, Xpriv, Xpub};
use bitcoin::secp256k1::Secp256k1;
use ckb_sdk::types::{Address, AddressPayload, NetworkType};
use std::str::FromStr;
use thiserror::Error;
use zeroize::Zeroizing;

mod account_dao;
mod account_history;
mod account_inventory;
mod acp;
mod acp_token_tx;
mod acp_tx;
mod cheque;
mod cheque_tx;
mod dao;
mod descriptor;
mod discovery;
mod fee;
mod indexer;
mod light;
mod message;
mod multisig;
mod offline;
mod offline_multisig;
mod offline_post_quantum;
mod offline_token;
mod post_quantum;
mod post_quantum_tx;
mod signing;
mod status;
mod sync;
mod transfer;
mod xudt;

pub use account_dao::{
    AccountDaoError, AccountDaoPosition, AccountDaoPositions, merge_account_dao,
};
pub use account_history::{AccountHistory, AccountHistoryError, merge_account_history};
pub use account_inventory::{
    AccountInventoryError, AccountInventorySummary, merge_account_inventories,
};
pub use acp::{AcpError, acp_address_for_standard};
pub use acp_token_tx::{
    AcpSudtDepositError, AcpSudtDepositRequest, AcpSudtWithdrawError, AcpSudtWithdrawRequest,
    prepare_acp_sudt_deposit, prepare_acp_sudt_withdrawal, prepare_acp_xudt_deposit,
    prepare_acp_xudt_withdrawal,
};
pub use acp_tx::{
    prepare_acp_deposit, prepare_acp_withdrawal, sign_prepared_acp_deposit,
    sign_prepared_acp_deposit_from_master, sign_prepared_acp_withdrawal,
    sign_prepared_acp_withdrawal_from_master,
};
pub use cheque::{ChequeError, cheque_address};
pub use cheque_tx::{
    ChequeClaimError, ChequeClaimRequest, ChequeWithdrawError, ChequeWithdrawRequest,
    prepare_basic_sudt_cheque_claim, prepare_basic_sudt_cheque_withdrawal,
};
pub use dao::{
    DaoClaimError, DaoClaimRequest, DaoDepositError, DaoDepositRequest, DaoPrepareError,
    DaoPrepareRequest, PreparedDaoClaim, PreparedDaoDeposit, PreparedDaoWithdrawal,
    SignedDaoDeposit, prepare_dao_claim, prepare_dao_deposit, prepare_dao_withdrawal,
    sign_prepared_dao_claim, sign_prepared_dao_claim_from_master, sign_prepared_dao_deposit,
    sign_prepared_dao_deposit_from_master, sign_prepared_dao_withdrawal,
    sign_prepared_dao_withdrawal_from_master,
};
pub use descriptor::{AccountDescriptor, DescriptorError, DescriptorNetwork, RecoveryRequirement};
pub use discovery::{
    AddressActivity, AddressActivitySource, BranchScan, DiscoveryError, DiscoveryOptions,
    DiscoveryReport, UsedAddress, discover_account,
};
pub use fee::{FeeQuote, FeeQuoteError, fee_quote};
pub use indexer::{
    AddressBalance, AddressHistory, AddressHistoryDetail, AddressHistoryDetails,
    AddressHistoryEntry, AddressInventory, CapacityDirection, CellKind, CellSummary, DaoPhase,
    DaoPosition, DaoPositions, IndexerAddressSource, IndexerError, TokenBalance, TokenKind,
};
pub use light::{LightClientAddressSource, LightClientError};
pub use message::{
    MessageError, MessageSignatureFormat, sign_neuron_message, sign_neuron_message_from_master,
    verify_neuron_message,
};
pub use multisig::{
    MultisigError, MultisigPolicy, MultisigSigner, MultisigTransferRequest, MultisigVersion,
    prepare_multisig_transfer, sign_prepared_multisig_transfer,
};
pub use offline::{
    OfflineError, OfflinePlainReview, OfflinePlainTransferPackage, OfflineSignedPlainTransfer,
    create_offline_plain_package,
};
pub use offline_multisig::{
    OfflineMultisigError, OfflineMultisigPackage, OfflineMultisigReview,
    create_offline_multisig_package,
};
pub use offline_post_quantum::{
    OfflinePostQuantumError, OfflinePostQuantumPackage, OfflinePostQuantumReview,
    create_offline_post_quantum_package,
};
pub use offline_token::{
    OfflineSignedTokenTransfer, OfflineTokenReview, OfflineTokenStandard,
    OfflineTokenTransferPackage, create_offline_token_package, parse_token_amount,
};
pub use post_quantum::{
    PARAMETER_ID as PQ_PARAMETER_ID, PUBLIC_KEY_BYTES as PQ_PUBLIC_KEY_BYTES, PostQuantumError,
    PostQuantumKey, SECRET_KEY_BYTES as PQ_SECRET_KEY_BYTES, SIGNATURE_BYTES as PQ_SIGNATURE_BYTES,
};
pub use post_quantum_tx::{
    PostQuantumTransactionError, message_all as post_quantum_message_all,
    sign_prepared_post_quantum_transfer, sign_transaction as sign_post_quantum_transaction,
};
pub use signing::{
    SignError, SignedTransfer, sign_prepared_cheque_claim, sign_prepared_cheque_claim_from_master,
    sign_prepared_cheque_withdrawal, sign_prepared_cheque_withdrawal_from_master,
    sign_prepared_transfer, sign_prepared_transfer_from_master,
};
pub use status::{
    TransactionStatusError, TransactionStatusReport, TransactionStatusSource, transaction_status,
};
pub use sync::{SyncError, SyncProgress, node_sync_progress, sync_percent};
pub use transfer::{
    PreparedTransfer, SendAllRequest, TransferError, TransferRequest,
    prepare_acp_creation_selected, prepare_multisig_funding, prepare_post_quantum_transfer,
    prepare_post_quantum_transfer_excluding, prepare_send_all, prepare_send_all_excluding,
    prepare_send_all_selected, prepare_transfer, prepare_transfer_excluding,
    prepare_transfer_selected,
};
pub use xudt::{
    XudtError, XudtIssueRequest, XudtTransferRequest, basic_sudt_type, basic_sudt_type_from_args,
    basic_xudt_type, basic_xudt_type_from_args, prepare_basic_sudt_acp_create,
    prepare_basic_sudt_cheque_issue, prepare_basic_sudt_issue, prepare_basic_sudt_transfer,
    prepare_basic_xudt_acp_create, prepare_basic_xudt_issue, prepare_basic_xudt_transfer,
};

pub const NEURON_ACCOUNT_PATH: &str = "m/44'/309'/0'";

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Branch {
    Receiving,
    Change,
}

impl Branch {
    pub(crate) fn path_component(self) -> u32 {
        match self {
            Self::Receiving => 0,
            Self::Change => 1,
        }
    }
}

#[derive(Debug, Error)]
pub enum DeriveError {
    #[error("Invalid English BIP-39 mnemonic")]
    InvalidMnemonic(#[from] bip39::Error),
    #[error("Could not derive a CKB account key: {0}")]
    Bip32(#[from] bitcoin::bip32::Error),
    #[error("Could not decode a derived public key: {0}")]
    PublicKey(#[from] secp256k1::Error),
    #[error("Legacy master private key is invalid")]
    InvalidMasterKey,
}

/// Public account key for Neuron's fixed account-0 derivation path.
///
/// Constructing this from a mnemonic uses private key material temporarily.
/// The returned value contains only a public key and chain code.
pub struct NeuronAccount {
    public: Xpub,
}

/// Best-effort erasure for BIP-32 intermediate private keys. BIP-32 derivation
/// may create compiler-managed copies; this does not replace a security audit.
pub(crate) struct SensitiveXpriv(pub(crate) Xpriv);

impl Drop for SensitiveXpriv {
    fn drop(&mut self) {
        self.0.private_key.non_secure_erase();
        self.0.chain_code = ChainCode::from([0u8; 32]);
    }
}

impl NeuronAccount {
    pub fn from_mnemonic(phrase: &str) -> Result<Self, DeriveError> {
        let mnemonic = Mnemonic::parse_in(Language::English, phrase)?;
        let seed = Zeroizing::new(mnemonic.to_seed(""));
        let secp = Secp256k1::new();
        let master = SensitiveXpriv(Xpriv::new_master(BitcoinNetwork::Bitcoin, &seed[..])?);
        Self::from_master_xpriv(&master.0, &secp)
    }

    /// Recover the same public account from a Neuron/Lumos master extended key.
    /// A master key is not a BIP-39 mnemonic and cannot recreate one.
    pub fn from_master_key(master: &[u8; 64]) -> Result<Self, DeriveError> {
        let master = master_xpriv(master)?;
        Self::from_master_xpriv(&master.0, &Secp256k1::new())
    }

    fn from_master_xpriv(
        master: &Xpriv,
        secp: &Secp256k1<bitcoin::secp256k1::All>,
    ) -> Result<Self, DeriveError> {
        let account_path = DerivationPath::from_str(NEURON_ACCOUNT_PATH)?;
        let account = SensitiveXpriv(master.derive_priv(secp, &account_path)?);
        Ok(Self {
            public: Xpub::from_priv(secp, &account.0),
        })
    }

    pub fn account_xpub(&self) -> Xpub {
        self.public
    }

    pub(crate) fn from_xpub(public: Xpub) -> Self {
        Self { public }
    }

    pub fn address(
        &self,
        branch: Branch,
        index: u32,
        network: NetworkType,
    ) -> Result<String, DeriveError> {
        let secp = Secp256k1::new();
        let path = DerivationPath::from_str(&format!("{}/{}", branch.path_component(), index))?;
        let public = self.public.derive_pub(&secp, &path)?.public_key;
        let ckb_public = secp256k1::PublicKey::from_slice(&public.serialize())?;
        let payload = AddressPayload::from_pubkey(&ckb_public);
        Ok(Address::new(network, payload, true).to_string())
    }
}

pub(crate) fn master_xpriv(master: &[u8; 64]) -> Result<SensitiveXpriv, DeriveError> {
    let private_key = bitcoin::secp256k1::SecretKey::from_slice(&master[..32])
        .map_err(|_| DeriveError::InvalidMasterKey)?;
    let chain_code: [u8; 32] = master[32..]
        .try_into()
        .expect("fixed-size master chain code");
    Ok(SensitiveXpriv(Xpriv {
        network: BitcoinNetwork::Bitcoin.into(),
        depth: 0,
        parent_fingerprint: Fingerprint::default(),
        child_number: ChildNumber::Normal { index: 0 },
        private_key,
        chain_code: ChainCode::from(chain_code),
    }))
}

/// Derive the address Neuron generates for an English BIP-39 mnemonic.
///
/// Neuron passes an empty BIP-39 passphrase to Lumos and uses account 0.
/// The `index` is deliberately explicit: recovery must scan both branches
/// with a documented gap policy instead of assuming index 0 holds all funds.
pub fn derive_neuron_address(
    phrase: &str,
    branch: Branch,
    index: u32,
    network: NetworkType,
) -> Result<String, DeriveError> {
    NeuronAccount::from_mnemonic(phrase)?.address(branch, index, network)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Generated independently with @ckb-lumos/lumos 0.23.0, the version used
    // by the Neuron source baseline. This is a public BIP-39 test phrase.
    const TEST_PHRASE: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn receiving_address_matches_neuron_lumos() {
        let address =
            derive_neuron_address(TEST_PHRASE, Branch::Receiving, 0, NetworkType::Mainnet).unwrap();
        assert_eq!(
            address,
            "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqgedakp7g0hm0cdlq298xuyqpvl4ja0cfqhp5jft"
        );
    }

    #[test]
    fn change_address_matches_neuron_lumos() {
        let address =
            derive_neuron_address(TEST_PHRASE, Branch::Change, 0, NetworkType::Mainnet).unwrap();
        assert_eq!(
            address,
            "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqdc6cuqhv36wqkdhcxma8he7uxjdgrevjqk6nqxy"
        );
    }

    #[test]
    fn invalid_mnemonic_is_rejected() {
        assert!(matches!(
            derive_neuron_address("not a mnemonic", Branch::Receiving, 0, NetworkType::Mainnet),
            Err(DeriveError::InvalidMnemonic(_))
        ));
    }

    #[test]
    fn testnet_receiving_index_one_matches_neuron_lumos() {
        let address =
            derive_neuron_address(TEST_PHRASE, Branch::Receiving, 1, NetworkType::Testnet).unwrap();
        assert_eq!(
            address,
            "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqfqrpw26nleemn5xkyx9jpxpvxh73770dszlwgms"
        );
    }

    #[test]
    fn public_account_derives_multiple_addresses_without_the_mnemonic() {
        let account = NeuronAccount::from_mnemonic(TEST_PHRASE).unwrap();
        assert_eq!(
            account
                .address(Branch::Change, 0, NetworkType::Mainnet)
                .unwrap(),
            "ckb1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqdc6cuqhv36wqkdhcxma8he7uxjdgrevjqk6nqxy"
        );
        assert_eq!(
            account
                .address(Branch::Receiving, 1, NetworkType::Testnet)
                .unwrap(),
            "ckt1qzda0cr08m85hc8jlnfp3zer7xulejywt49kt2rr0vthywaa50xwsqfqrpw26nleemn5xkyx9jpxpvxh73770dszlwgms"
        );
    }

    #[test]
    fn legacy_lumos_master_key_recovers_the_same_account() {
        let bytes: [u8; 64] = hex::decode("1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e")
            .unwrap().try_into().unwrap();
        let imported = NeuronAccount::from_master_key(&bytes).unwrap();
        let mnemonic = NeuronAccount::from_mnemonic(TEST_PHRASE).unwrap();
        assert_eq!(imported.account_xpub(), mnemonic.account_xpub());
        assert_eq!(
            imported
                .address(Branch::Receiving, 0, NetworkType::Mainnet)
                .unwrap(),
            mnemonic
                .address(Branch::Receiving, 0, NetworkType::Mainnet)
                .unwrap()
        );
    }

    #[test]
    fn imported_master_vault_restores_neuron_address() {
        let bytes: [u8; 64] = hex::decode("1837c1be8e2995ec11cda2b066151be2cfb48adf9e47b151d46adab3a21cdf677923408dadd3c7b56eed15567707ae5e5dca089de972e07f3b860450e2a3b70e")
            .unwrap().try_into().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("imported.json");
        neuron_vault::create_neuron_master_key(&path, &bytes, "fixture password 123").unwrap();
        let restored =
            neuron_vault::unlock_neuron_master_key(&path, "fixture password 123").unwrap();
        let account = NeuronAccount::from_master_key(&restored).unwrap();
        assert_eq!(
            account
                .address(Branch::Receiving, 0, NetworkType::Mainnet)
                .unwrap(),
            derive_neuron_address(TEST_PHRASE, Branch::Receiving, 0, NetworkType::Mainnet).unwrap()
        );
    }
}
