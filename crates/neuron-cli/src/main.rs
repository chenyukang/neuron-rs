use ckb_jsonrpc_types::TransactionView as JsonTransactionView;
use ckb_sdk::types::{Address, NetworkType};
use ckb_types::H256;
use ckb_types::core::EpochNumberWithFraction;
use ckb_types::packed::{Byte32, OutPoint};
use ckb_types::prelude::*;
use clap::{Args, Parser, Subcommand, ValueEnum};
use neuron_core::{
    AccountDescriptor, AcpSudtDepositRequest, AcpSudtWithdrawRequest, AddressActivitySource,
    Branch, ChequeClaimRequest, ChequeWithdrawRequest, DaoClaimRequest, DaoDepositRequest,
    DaoPrepareRequest, DescriptorNetwork, DiscoveryOptions, DiscoveryReport, IndexerAddressSource,
    LightClientAddressSource, MessageSignatureFormat, MultisigPolicy, MultisigSigner,
    MultisigTransferRequest, MultisigVersion, NeuronAccount, OfflineMultisigPackage,
    OfflinePlainTransferPackage, OfflinePostQuantumPackage, OfflineSignedPlainTransfer,
    OfflineSignedTokenTransfer, OfflineTokenStandard, OfflineTokenTransferPackage, PostQuantumKey,
    RecoveryRequirement, SendAllRequest, TransferRequest, XudtIssueRequest, XudtTransferRequest,
    acp_address_for_standard, cheque_address, create_offline_multisig_package,
    create_offline_plain_package, create_offline_post_quantum_package,
    create_offline_token_package, discover_account, fee_quote, merge_account_dao,
    merge_account_history, merge_account_inventories, parse_token_amount,
    prepare_acp_creation_selected, prepare_acp_deposit, prepare_acp_sudt_deposit,
    prepare_acp_sudt_withdrawal, prepare_acp_withdrawal, prepare_acp_xudt_deposit,
    prepare_acp_xudt_withdrawal, prepare_basic_sudt_acp_create, prepare_basic_sudt_cheque_claim,
    prepare_basic_sudt_cheque_issue, prepare_basic_sudt_cheque_withdrawal,
    prepare_basic_sudt_issue, prepare_basic_sudt_transfer, prepare_basic_xudt_acp_create,
    prepare_basic_xudt_issue, prepare_basic_xudt_transfer, prepare_dao_claim, prepare_dao_deposit,
    prepare_dao_withdrawal, prepare_multisig_funding, prepare_multisig_transfer,
    prepare_post_quantum_transfer_excluding, prepare_send_all_selected, prepare_transfer_selected,
    sign_neuron_message, sign_neuron_message_from_master, sign_prepared_acp_deposit,
    sign_prepared_acp_deposit_from_master, sign_prepared_acp_withdrawal,
    sign_prepared_acp_withdrawal_from_master, sign_prepared_cheque_claim,
    sign_prepared_cheque_claim_from_master, sign_prepared_cheque_withdrawal,
    sign_prepared_cheque_withdrawal_from_master, sign_prepared_dao_claim,
    sign_prepared_dao_claim_from_master, sign_prepared_dao_deposit,
    sign_prepared_dao_deposit_from_master, sign_prepared_dao_withdrawal,
    sign_prepared_dao_withdrawal_from_master, sign_prepared_multisig_transfer,
    sign_prepared_post_quantum_transfer, sign_prepared_transfer,
    sign_prepared_transfer_from_master, transaction_status, verify_neuron_message,
};
use neuron_vault::{
    VaultError, create, create_neuron_master_key, create_post_quantum_key, generate_phrase,
    read_legacy_master_key, unlock, unlock_neuron_master_key, unlock_post_quantum_key,
};
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use zeroize::Zeroizing;

#[cfg(feature = "ledger-hid")]
use neuron_core::prepare_transfer_excluding;
use neuron_journal::{CellProtection, Journal, Submission};
#[cfg(feature = "ledger-hid")]
use neuron_ledger::{ACCOUNT_PATH, LedgerClient, LedgerTransferPackage, hid::HidTransport};

#[derive(Parser)]
#[command(about = "Neuron Rust development tools")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Label and protect live cells from wallet transaction submission.
    Cell {
        #[command(subcommand)]
        command: CellCommand,
    },
    #[cfg(feature = "ledger-hid")]
    /// Query the Nervos app on a connected Ledger device.
    Ledger {
        #[command(subcommand)]
        command: LedgerCommand,
    },
    /// Read public metadata from a legacy Neuron profile.
    Inspect { path: PathBuf },
    /// Derive a watch-only account from a Neuron/Lumos keystore.
    LegacyKeystoreDescriptor {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Convert a public Neuron multisig configuration to a watch-only descriptor.
    MultisigDescriptor {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Create a public multisig descriptor from standard signer addresses.
    MultisigNew {
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long, value_enum, default_value_t = MultisigVersionArg::V2)]
        version: MultisigVersionArg,
        #[arg(long, default_value_t = 0)]
        require_first: u8,
        #[arg(long)]
        threshold: u8,
        #[arg(long, required = true)]
        signer_address: Vec<String>,
    },
    /// Plan an unsigned plain-CKB spend from a public multisig descriptor.
    MultisigPlan(MultisigTransferArgs),
    /// Review and sign a testnet multisig transfer without broadcasting.
    MultisigSign(MultisigSignArgs),
    /// Review, sign, validate and submit a testnet multisig transfer.
    MultisigSend(MultisigSignArgs),
    /// Verify a Neuron personal message signature against an address.
    MessageVerify {
        #[arg(long)]
        address: String,
        #[arg(long)]
        signature: String,
        #[arg(long)]
        message_file: Option<PathBuf>,
    },
    /// Check whether a transaction is pending, committed, rejected, or unknown.
    TransactionStatus {
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long)]
        tx_hash: String,
    },
    /// List locally submitted hashes and their last checked chain status.
    TransactionJournal,
    /// Read the configured node's sync progress.
    NodeSync {
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Read the selected node's minimum and recent median fee rates.
    FeeQuote {
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Build a portable unsigned plain-CKB package using a public descriptor.
    OfflinePlan(OfflinePlanArgs),
    /// Validate and summarize a portable unsigned or signed package offline.
    OfflineInspect {
        path: PathBuf,
        #[arg(long)]
        signed: bool,
    },
    /// Verify and sign a portable package without network access.
    OfflineSign {
        vault: PathBuf,
        package: PathBuf,
        output: PathBuf,
    },
    /// Validate and submit an offline-signed package on testnet.
    OfflineSubmit {
        signed: PathBuf,
        #[arg(long)]
        node_url: String,
    },
    /// Build a portable unsigned multisig package using a public descriptor.
    OfflineMultisigPlan(OfflineMultisigPlanArgs),
    /// Review a portable multisig package without network access.
    OfflineMultisigInspect { package: PathBuf },
    /// Review and add one signature without network access.
    OfflineMultisigSign {
        package: PathBuf,
        output: PathBuf,
        #[arg(long, help = "VAULT_PATH:receiving|change:INDEX")]
        signer: String,
    },
    /// Validate and submit a complete multisig package on testnet.
    OfflineMultisigSubmit {
        package: PathBuf,
        #[arg(long)]
        node_url: String,
    },
    /// Build a portable unsigned post-quantum package from a public descriptor.
    OfflinePqPlan(OfflinePqPlanArgs),
    /// Review a portable post-quantum package without network access.
    OfflinePqInspect { package: PathBuf },
    /// Review and sign a post-quantum package without network access.
    OfflinePqSign {
        vault: PathBuf,
        package: PathBuf,
        output: PathBuf,
    },
    /// Validate and submit an offline-signed post-quantum package on testnet.
    OfflinePqSubmit {
        package: PathBuf,
        #[arg(long)]
        node_url: String,
    },
    /// Build a portable unsigned basic sUDT or xUDT package using a public descriptor.
    OfflineTokenPlan(OfflineTokenPlanArgs),
    /// Review a portable token package offline.
    OfflineTokenInspect {
        path: PathBuf,
        #[arg(long)]
        signed: bool,
    },
    /// Verify and sign a portable token package without network access.
    OfflineTokenSign {
        vault: PathBuf,
        package: PathBuf,
        output: PathBuf,
    },
    /// Validate and submit an offline-signed token package on testnet.
    OfflineTokenSubmit {
        signed: PathBuf,
        #[arg(long)]
        node_url: String,
    },
    /// Manage an encrypted recovery phrase vault.
    Wallet {
        #[command(subcommand)]
        command: WalletCommand,
    },
    /// Derive a watch-only address from a public account descriptor.
    DescriptorAddress {
        path: PathBuf,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 0)]
        index: u32,
    },
    /// Derive the Anyone-Can-Pay address for a standard public descriptor address.
    DescriptorAcpAddress {
        path: PathBuf,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 0)]
        index: u32,
    },
    /// Read live cells at an Anyone-Can-Pay address derived from a public descriptor.
    DescriptorAcpInventory {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 0)]
        index: u32,
        #[arg(long, default_value_t = 10_000)]
        max_cells: u32,
    },
    /// Derive an ordered Cheque address from two standard public addresses.
    ChequeAddress {
        #[arg(long)]
        sender: String,
        #[arg(long)]
        receiver: String,
    },
    /// Read live cells at an ordered Cheque lock from a synced full-node indexer.
    ChequeInventory {
        #[arg(long)]
        sender: String,
        #[arg(long)]
        receiver: String,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 10_000)]
        max_cells: u32,
    },
    /// Scan a public account descriptor through a synced full-node indexer.
    DescriptorScan {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 1_000)]
        max_addresses_per_branch: u32,
    },
    /// Read committed transactions matching one descriptor address.
    DescriptorHistory {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 0)]
        index: u32,
        #[arg(long, default_value_t = 1_000)]
        max_entries: u32,
        #[arg(
            long,
            help = "Resolve nominal CKB capacity deltas, capped at 100 entries"
        )]
        details: bool,
    },
    /// Merge committed history across all used addresses in a complete account scan.
    DescriptorAccountHistory {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 1_000)]
        max_addresses_per_branch: u32,
        #[arg(long, default_value_t = 100)]
        max_entries: u32,
    },
    /// Merge live DAO positions across all used addresses in a complete account scan.
    DescriptorAccountDao {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 1_000)]
        max_addresses_per_branch: u32,
        #[arg(long, default_value_t = 100)]
        max_positions: u32,
    },
    /// List live DAO cells for one public descriptor address.
    DescriptorDao {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 0)]
        index: u32,
        #[arg(long, default_value_t = 1_000)]
        max_cells: u32,
    },
    /// List capacity and recognized tokens for one public descriptor address.
    DescriptorInventory {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 0)]
        index: u32,
        #[arg(long, default_value_t = 10_000)]
        max_cells: u32,
    },
    /// Scan both HD branches and list balances across discovered addresses.
    DescriptorAccountInventory {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 1_000)]
        max_addresses_per_branch: u32,
        #[arg(long, default_value_t = 1_000)]
        max_cells_per_address: u32,
    },
    /// Work with a locally running CKB light client.
    Light {
        #[command(subcommand)]
        command: LightCommand,
    },
    /// Discover Neuron addresses through a synced CKB full node and indexer.
    Discover {
        #[arg(long, help = "CKB full-node JSON-RPC URL with the built-in indexer")]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 1_000)]
        max_addresses_per_branch: u32,
    },
}

#[derive(Subcommand)]
enum CellCommand {
    /// List one descriptor address's live cells with local protection flags.
    List(CellListArgs),
    /// Protect a live cell owned by one descriptor address.
    Protect {
        #[command(flatten)]
        account: CellListArgs,
        #[arg(long)]
        tx_hash: String,
        #[arg(long)]
        output_index: u32,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Explicitly remove a local cell protection flag.
    Unprotect {
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long)]
        tx_hash: String,
        #[arg(long)]
        output_index: u32,
    },
}

#[derive(Args)]
struct CellListArgs {
    descriptor: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    branch: BranchArg,
    #[arg(long, default_value_t = 0)]
    index: u32,
    #[arg(long, default_value_t = 10_000)]
    max_cells: u32,
}

#[cfg(feature = "ledger-hid")]
#[derive(Subcommand)]
enum LedgerCommand {
    /// Count connected Ledger USB HID devices.
    Devices,
    /// Read the CKB app version and wallet identifier.
    Info,
    /// Derive the public CKB address at Neuron's Ledger account path.
    Address {
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Export a public single-address Ledger descriptor.
    Descriptor {
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Sign a Neuron personal message after terminal and device confirmation.
    MessageSign {
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long)]
        message_file: Option<PathBuf>,
    },
    /// Build a testnet plain CKB package for a public Ledger descriptor.
    Plan(LedgerPlanArgs),
    /// Verify a Ledger package without a connected device.
    Inspect { package: PathBuf },
    /// Review and sign a package on a connected Ledger device.
    Sign { package: PathBuf, output: PathBuf },
    /// Validate and submit a Ledger-signed package on testnet.
    Submit {
        package: PathBuf,
        #[arg(long)]
        node_url: String,
    },
}

#[cfg(feature = "ledger-hid")]
#[derive(Args)]
struct LedgerPlanArgs {
    descriptor: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long)]
    receiver: String,
    #[arg(long)]
    amount_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long)]
    output: PathBuf,
}

#[derive(Subcommand)]
enum LightCommand {
    /// Register one address from genesis for light-client filtering.
    Register {
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long)]
        address: String,
    },
    /// Register both HD branches of a public Neuron account from genesis.
    RegisterAccount {
        descriptor: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 20)]
        addresses_per_branch: u32,
    },
    /// Discover a previously registered, fully indexed Neuron account.
    DiscoverAccount {
        descriptor: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, default_value_t = 20)]
        gap_limit: u32,
        #[arg(long, default_value_t = 20)]
        max_addresses_per_branch: u32,
    },
    /// Read activity only after the address is registered and fully indexed.
    Activity {
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long)]
        address: String,
    },
}

#[derive(Subcommand)]
enum WalletCommand {
    /// Generate a new 24-word phrase and encrypt it in a new vault file.
    New { path: PathBuf },
    /// Import an existing English BIP-39 phrase into a new vault file.
    Import { path: PathBuf },
    /// Reveal an encrypted mnemonic vault's phrase in an interactive terminal.
    PhraseExport { path: PathBuf },
    /// Import a Neuron/Lumos keystore into a new encrypted master-key vault.
    KeystoreImport {
        source: PathBuf,
        destination: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Sign a personal message with a derived Neuron address.
    MessageSign {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long, default_value_t = 0)]
        index: u32,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long)]
        message_file: Option<PathBuf>,
    },
    /// Generate a separate post-quantum key in a new encrypted vault.
    PqNew {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Import a separately backed-up post-quantum key from a masked prompt.
    PqImport {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Print the public descriptor of an encrypted post-quantum key.
    PqDescriptor {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Reveal the raw post-quantum recovery key on a terminal.
    PqExport { path: PathBuf },
    /// Print a versioned, public watch-only descriptor for a vault account.
    Descriptor {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
    },
    /// Derive a receiving address from an existing vault.
    Receive {
        path: PathBuf,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long, default_value_t = 0)]
        index: u32,
    },
    /// Classify live capacity at one receiving address.
    Balance {
        path: PathBuf,
        #[arg(long)]
        node_url: String,
        #[arg(long, value_enum)]
        network: Network,
        #[arg(long, default_value_t = 0)]
        index: u32,
        #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
        branch: BranchArg,
        #[arg(long, default_value_t = 10_000)]
        max_cells: u32,
    },
    /// Prepare an unsigned single-address plain CKB transfer; never broadcasts.
    Plan(TransferArgs),
    /// Review and sign a plain CKB transfer; never broadcasts.
    Sign(TransferArgs),
    /// Review, sign, and submit a plain CKB transfer on testnet only.
    Send(TransferArgs),
    /// Prepare the owner's first plain Anyone-Can-Pay cell.
    AcpCreatePlan(TransferArgs),
    /// Review and sign the owner's first plain Anyone-Can-Pay cell.
    AcpCreateSign(TransferArgs),
    /// Create the owner's first plain Anyone-Can-Pay cell on testnet.
    AcpCreateSend(TransferArgs),
    /// Prepare a plain CKB payment into an existing Anyone-Can-Pay cell.
    AcpDepositPlan(TransferArgs),
    /// Review and sign an Anyone-Can-Pay deposit without broadcasting.
    AcpDepositSign(TransferArgs),
    /// Deposit plain CKB into an existing Anyone-Can-Pay cell on testnet.
    AcpDepositSend(TransferArgs),
    /// Prepare closing the owner's one plain Anyone-Can-Pay cell.
    AcpWithdrawPlan(TransferArgs),
    /// Review and sign closing the owner's plain Anyone-Can-Pay cell.
    AcpWithdrawSign(TransferArgs),
    /// Close the owner's plain Anyone-Can-Pay cell on testnet.
    AcpWithdrawSend(TransferArgs),
    /// Prepare an unsigned post-quantum CKB transfer; never broadcasts.
    PqPlan(PqTransferArgs),
    /// Review and sign a post-quantum transfer on testnet; never broadcasts.
    PqSign(PqTransferArgs),
    /// Review, sign, and submit a post-quantum transfer on testnet only.
    PqSend(PqTransferArgs),
    /// Prepare an unsigned DAO deposit for one derived address.
    DaoDepositPlan(DaoDepositArgs),
    /// Review and sign a DAO deposit on testnet; never submits.
    DaoDepositSign(DaoDepositArgs),
    /// Review, sign, and submit a DAO deposit on testnet only.
    DaoDepositSend(DaoDepositArgs),
    /// Prepare a DAO deposit cell for withdrawal; phase one, never broadcasts.
    DaoPreparePlan(DaoPrepareArgs),
    /// Review and sign DAO withdrawal phase one on testnet; never broadcasts.
    DaoPrepareSign(DaoPrepareArgs),
    /// Review, sign, and submit DAO withdrawal phase one on testnet only.
    DaoPrepareSend(DaoPrepareArgs),
    /// Plan a DAO withdrawal claim and report maturity; never broadcasts.
    DaoClaimPlan(DaoClaimArgs),
    /// Review and sign a matured DAO claim on testnet; never broadcasts.
    DaoClaimSign(DaoClaimArgs),
    /// Review, sign, and submit a matured DAO claim on testnet only.
    DaoClaimSend(DaoClaimArgs),
    /// Plan issuance of a basic xUDT with no extensions.
    XudtIssuePlan(TokenIssueArgs),
    /// Review and sign basic xUDT issuance; never submits.
    XudtIssueSign(TokenIssueArgs),
    /// Review, sign, and submit basic xUDT issuance on testnet.
    XudtIssueSend(TokenIssueArgs),
    /// Plan the first basic xUDT ACP cell for a standard recipient.
    AcpXudtCreatePlan(TokenTransferArgs),
    /// Review and sign creation of a basic xUDT ACP cell.
    AcpXudtCreateSign(TokenTransferArgs),
    /// Create a basic xUDT ACP cell on testnet.
    AcpXudtCreateSend(TokenTransferArgs),
    /// Plan a basic xUDT transfer between standard locks.
    XudtTransferPlan(TokenTransferArgs),
    /// Review and sign a basic xUDT transfer; never submits.
    XudtTransferSign(TokenTransferArgs),
    /// Review, sign, and submit a basic xUDT transfer on testnet.
    XudtTransferSend(TokenTransferArgs),
    /// Plan issuance of a basic sUDT.
    SudtIssuePlan(TokenIssueArgs),
    /// Review and sign basic sUDT issuance; never submits.
    SudtIssueSign(TokenIssueArgs),
    /// Review, sign, and submit basic sUDT issuance on testnet.
    SudtIssueSend(TokenIssueArgs),
    /// Plan the first sUDT ACP cell for a standard recipient.
    AcpSudtCreatePlan(TokenTransferArgs),
    /// Review and sign creation of an sUDT ACP cell.
    AcpSudtCreateSign(TokenTransferArgs),
    /// Create an sUDT ACP cell on testnet.
    AcpSudtCreateSend(TokenTransferArgs),
    /// Plan a basic sUDT transfer between standard locks.
    SudtTransferPlan(TokenTransferArgs),
    /// Review and sign a basic sUDT transfer; never submits.
    SudtTransferSign(TokenTransferArgs),
    /// Review, sign, and submit a basic sUDT transfer on testnet.
    SudtTransferSend(TokenTransferArgs),
    /// Plan an sUDT Cheque for one standard recipient.
    ChequeIssuePlan(TokenTransferArgs),
    /// Review and sign an sUDT Cheque without broadcasting.
    ChequeIssueSign(TokenTransferArgs),
    /// Issue an sUDT Cheque on testnet.
    ChequeIssueSend(TokenTransferArgs),
    /// Plan a recipient claim into an existing standard sUDT cell.
    ChequeClaimPlan(ChequeClaimArgs),
    /// Review and sign an sUDT Cheque claim without broadcasting.
    ChequeClaimSign(ChequeClaimArgs),
    /// Claim an sUDT Cheque on testnet.
    ChequeClaimSend(ChequeClaimArgs),
    /// Plan sender withdrawal after the Cheque's six-epoch delay.
    ChequeWithdrawPlan(ChequeWithdrawArgs),
    /// Review and sign a mature Cheque sender withdrawal.
    ChequeWithdrawSign(ChequeWithdrawArgs),
    /// Withdraw a mature sUDT Cheque on testnet.
    ChequeWithdrawSend(ChequeWithdrawArgs),
    /// Plan an sUDT deposit into an existing ACP token cell.
    AcpSudtDepositPlan(TokenTransferArgs),
    /// Review and sign an ACP sUDT deposit without broadcasting.
    AcpSudtDepositSign(TokenTransferArgs),
    /// Deposit sUDT units into an existing ACP token cell on testnet.
    AcpSudtDepositSend(TokenTransferArgs),
    /// Plan owner withdrawal of one typed ACP sUDT cell.
    AcpSudtWithdrawPlan(AcpSudtWithdrawArgs),
    /// Review and sign typed ACP owner withdrawal without broadcasting.
    AcpSudtWithdrawSign(AcpSudtWithdrawArgs),
    /// Withdraw one typed ACP sUDT cell on testnet.
    AcpSudtWithdrawSend(AcpSudtWithdrawArgs),
    /// Plan an xUDT deposit into an existing ACP token cell.
    AcpXudtDepositPlan(TokenTransferArgs),
    /// Review and sign an ACP xUDT deposit without broadcasting.
    AcpXudtDepositSign(TokenTransferArgs),
    /// Deposit basic xUDT units into an existing ACP token cell on testnet.
    AcpXudtDepositSend(TokenTransferArgs),
    /// Plan owner withdrawal of one typed ACP xUDT cell.
    AcpXudtWithdrawPlan(AcpSudtWithdrawArgs),
    /// Review and sign typed ACP xUDT owner withdrawal without broadcasting.
    AcpXudtWithdrawSign(AcpSudtWithdrawArgs),
    /// Withdraw one typed ACP xUDT cell on testnet.
    AcpXudtWithdrawSend(AcpSudtWithdrawArgs),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TransferAction {
    Plan,
    Sign,
    Send,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlainTransferKind {
    Ordinary,
    AcpCreation,
    AcpDeposit,
    AcpWithdrawal,
}

#[derive(Clone, Copy)]
enum TokenStandard {
    Sudt,
    Xudt,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TokenReceiverMode {
    Standard,
    Cheque,
    Acp,
}

#[derive(Clone, Copy, ValueEnum)]
enum MultisigVersionArg {
    Legacy,
    V2,
}

impl From<MultisigVersionArg> for MultisigVersion {
    fn from(value: MultisigVersionArg) -> Self {
        match value {
            MultisigVersionArg::Legacy => Self::Legacy,
            MultisigVersionArg::V2 => Self::V2,
        }
    }
}

impl TokenStandard {
    fn label(self) -> &'static str {
        match self {
            Self::Sudt => "sUDT",
            Self::Xudt => "xUDT",
        }
    }

    fn action(self, operation: &str) -> String {
        format!("{}_{}", self.label().to_ascii_lowercase(), operation)
    }
}

enum NeuronSecret {
    Mnemonic(Zeroizing<String>),
    Master(Zeroizing<[u8; 64]>),
}

#[derive(Args, Clone)]
struct MultisigTransferArgs {
    descriptor: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long)]
    receiver: String,
    #[arg(long)]
    amount_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000)]
    max_fee_shannons: u64,
}

#[derive(Args)]
struct MultisigSignArgs {
    #[command(flatten)]
    transfer: MultisigTransferArgs,
    #[arg(
        long,
        required = true,
        help = "Repeat VAULT_PATH:receiving|change:INDEX for each signer"
    )]
    signer: Vec<String>,
}

#[derive(Args)]
struct OfflineMultisigPlanArgs {
    #[command(flatten)]
    transfer: MultisigTransferArgs,
    #[arg(long)]
    output: PathBuf,
}

#[derive(Args)]
struct OfflinePqPlanArgs {
    descriptor: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long)]
    receiver: String,
    #[arg(long)]
    amount_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long)]
    output: PathBuf,
}

impl NeuronSecret {
    fn account(&self) -> Result<NeuronAccount, String> {
        match self {
            Self::Mnemonic(phrase) => NeuronAccount::from_mnemonic(phrase),
            Self::Master(master) => NeuronAccount::from_master_key(master),
        }
        .map_err(|error| error.to_string())
    }
}

#[derive(Args)]
struct TransferArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    receiver: String,
    #[arg(
        long,
        help = "Require a matching public multisig policy when funding its address"
    )]
    multisig_descriptor: Option<PathBuf>,
    #[arg(long, required_unless_present = "all", conflicts_with = "all")]
    amount_shannons: Option<u64>,
    #[arg(long, help = "Send every mature plain CKB cell under this one address")]
    all: bool,
    #[arg(long = "cell", value_name = "TX_HASH:INDEX")]
    selected_cells: Vec<String>,
    #[arg(
        long,
        default_value_t = 1_000,
        help = "Maximum live cells to scan for --all"
    )]
    max_cells: u32,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct OfflineTokenPlanArgs {
    descriptor: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    standard: TokenStandardArg,
    #[arg(
        long,
        help = "Exact token type args in hex (32 bytes for sUDT, 36 bytes for basic xUDT)"
    )]
    type_args: String,
    #[arg(long)]
    receiver: String,
    #[arg(long, help = "Unsigned decimal token units")]
    amount: String,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 10_000)]
    max_cells: u32,
    #[arg(long)]
    output: PathBuf,
}

#[derive(Clone, Copy, ValueEnum)]
enum TokenStandardArg {
    Sudt,
    Xudt,
}

impl From<TokenStandardArg> for OfflineTokenStandard {
    fn from(value: TokenStandardArg) -> Self {
        match value {
            TokenStandardArg::Sudt => Self::Sudt,
            TokenStandardArg::Xudt => Self::Xudt,
        }
    }
}

#[derive(Args)]
struct OfflinePlanArgs {
    descriptor: PathBuf,
    output: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long)]
    receiver: String,
    #[arg(long, required_unless_present = "all", conflicts_with = "all")]
    amount_shannons: Option<u64>,
    #[arg(
        long,
        help = "Send the selected mature plain cells, or all when no --cell is given"
    )]
    all: bool,
    #[arg(long = "cell", value_name = "TX_HASH:INDEX")]
    selected_cells: Vec<String>,
    #[arg(long, default_value_t = 1_000)]
    max_cells: u32,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct PqTransferArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    receiver: String,
    #[arg(long)]
    amount_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
}

#[derive(Args)]
struct TokenIssueArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    receiver: String,
    #[arg(long, help = "Unsigned decimal token units")]
    amount: u128,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct TokenTransferArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    receiver: String,
    #[arg(
        long,
        help = "Exact token type args in hex (32 bytes for sUDT, 36 bytes for basic xUDT)"
    )]
    type_args: String,
    #[arg(long, help = "Unsigned decimal token units")]
    amount: u128,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    max_cells: u32,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct ChequeClaimArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long, help = "Standard Cheque sender address")]
    sender: String,
    #[arg(long, help = "Exact sUDT type args in hex (32 bytes)")]
    type_args: String,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    max_cells: u32,
    #[arg(long, default_value_t = 0)]
    receiver_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    receiver_branch: BranchArg,
}

#[derive(Args)]
struct ChequeWithdrawArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long, help = "Standard Cheque recipient address")]
    receiver: String,
    #[arg(long, help = "Exact sUDT type args in hex (32 bytes)")]
    type_args: String,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    max_cells: u32,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct AcpSudtWithdrawArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(
        long,
        help = "Exact token type args in hex (32 bytes for sUDT, 36 for basic xUDT)"
    )]
    type_args: String,
    #[arg(
        long,
        help = "Token units to withdraw; omitted means the full ACP balance"
    )]
    amount: Option<u128>,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    max_cells: u32,
    #[arg(long, default_value_t = 0)]
    owner_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    owner_branch: BranchArg,
}

#[derive(Args)]
struct DaoDepositArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    amount_shannons: u64,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct DaoPrepareArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    deposit_tx_hash: String,
    #[arg(long)]
    deposit_index: u32,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Args)]
struct DaoClaimArgs {
    path: PathBuf,
    #[arg(long)]
    node_url: String,
    #[arg(long, value_enum)]
    network: Network,
    #[arg(long)]
    prepared_tx_hash: String,
    #[arg(long)]
    prepared_index: u32,
    #[arg(long, default_value_t = 1_000)]
    fee_rate: u64,
    #[arg(long, default_value_t = 100_000_000)]
    max_fee_shannons: u64,
    #[arg(long, default_value_t = 0)]
    sender_index: u32,
    #[arg(long, value_enum, default_value_t = BranchArg::Receiving)]
    sender_branch: BranchArg,
}

#[derive(Clone, Copy, ValueEnum)]
enum Network {
    Mainnet,
    Testnet,
}

#[derive(Clone, Copy, ValueEnum)]
enum BranchArg {
    Receiving,
    Change,
}

impl From<BranchArg> for Branch {
    fn from(value: BranchArg) -> Self {
        match value {
            BranchArg::Receiving => Branch::Receiving,
            BranchArg::Change => Branch::Change,
        }
    }
}

impl From<Network> for NetworkType {
    fn from(value: Network) -> Self {
        match value {
            Network::Mainnet => Self::Mainnet,
            Network::Testnet => Self::Testnet,
        }
    }
}

impl From<Network> for DescriptorNetwork {
    fn from(value: Network) -> Self {
        match value {
            Network::Mainnet => Self::Mainnet,
            Network::Testnet => Self::Testnet,
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    match Cli::parse().command {
        Command::Cell { command } => match command {
            CellCommand::List(args) => {
                let (network, address, inventory) = cell_inventory(&args)?;
                let protected = CellProtection::open_local()?.list(network)?;
                let notes: HashMap<_, _> = protected
                    .iter()
                    .map(|entry| ((entry.tx_hash.clone(), entry.index), entry.note.as_str()))
                    .collect();
                let cells: Vec<_> = inventory
                    .cells
                    .iter()
                    .map(|cell| {
                        let note = notes
                            .get(&(cell.out_point.tx_hash.clone(), cell.out_point.index.value()))
                            .copied();
                        serde_json::json!({
                            "cell": cell,
                            "protected": note.is_some(),
                            "note": note,
                        })
                    })
                    .collect();
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "network": network,
                        "address": address,
                        "cells": cells,
                    }))
                    .map_err(|error| error.to_string())?
                );
            }
            CellCommand::Protect {
                account,
                tx_hash,
                output_index,
                note,
            } => {
                let hash = parse_tx_hash(&tx_hash)?;
                let (network, _, inventory) = cell_inventory(&account)?;
                if !inventory.cells.iter().any(|cell| {
                    cell.out_point.tx_hash == hash && cell.out_point.index.value() == output_index
                }) {
                    return Err("Cell is not live at the selected descriptor address".into());
                }
                CellProtection::open_local()?.protect(
                    network,
                    hash.clone(),
                    output_index,
                    &note,
                )?;
                println!("Protected cell {hash:#x}:{output_index} on {network}");
            }
            CellCommand::Unprotect {
                network,
                tx_hash,
                output_index,
            } => {
                let hash = parse_tx_hash(&tx_hash)?;
                let network = network_name(network);
                CellProtection::open_local()?.unprotect(network, &hash, output_index)?;
                println!("Unprotected cell {hash:#x}:{output_index} on {network}");
            }
        },
        #[cfg(feature = "ledger-hid")]
        Command::Ledger { command } => match command {
            LedgerCommand::Devices => {
                let count = HidTransport::available_devices()?;
                println!("Connected Ledger HID devices: {count}");
            }
            LedgerCommand::Info => {
                let mut client = LedgerClient::new(HidTransport::open_first()?);
                let (major, minor, patch) =
                    client.app_version().map_err(|error| error.to_string())?;
                let wallet_id = client.wallet_id().map_err(|error| error.to_string())?;
                println!("CKB app version: {major}.{minor}.{patch}");
                println!("Ledger wallet ID: 0x{}", hex::encode(wallet_id));
            }
            LedgerCommand::Address { network } => {
                let mut client = LedgerClient::new(HidTransport::open_first()?);
                let identity = client
                    .public_identity(&ACCOUNT_PATH, network.into())
                    .map_err(|error| error.to_string())?;
                println!("Ledger account path: m/44'/309'/0'");
                println!(
                    "Public key: 0x{}",
                    hex::encode(identity.compressed_public_key)
                );
                println!("Address: {}", identity.address);
            }
            LedgerCommand::Descriptor { network } => {
                let mut client = LedgerClient::new(HidTransport::open_first()?);
                let wallet_id = client.wallet_id().map_err(|error| error.to_string())?;
                let identity = client
                    .public_identity(&ACCOUNT_PATH, network.into())
                    .map_err(|error| error.to_string())?;
                let descriptor = AccountDescriptor::ledger_single(
                    network.into(),
                    &wallet_id,
                    &identity.compressed_public_key,
                )
                .map_err(|error| error.to_string())?;
                if descriptor
                    .ledger_address()
                    .map_err(|error| error.to_string())?
                    != identity.address
                {
                    return Err("Ledger address differs from the public descriptor".into());
                }
                println!(
                    "{}",
                    descriptor.to_json().map_err(|error| error.to_string())?
                );
                eprintln!(
                    "Back up the Ledger device recovery phrase separately. This public descriptor cannot sign transactions."
                );
            }
            LedgerCommand::MessageSign {
                network,
                message_file,
            } => {
                if !matches!(network, Network::Testnet) {
                    return Err(
                        "Ledger message signing is limited to testnet during development".into(),
                    );
                }
                if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                    return Err(
                        "An interactive terminal is required for Ledger message signing".into(),
                    );
                }
                let message = read_message(message_file.as_deref())?;
                let mut client = LedgerClient::new(HidTransport::open_first()?);
                let identity = client
                    .public_identity(&ACCOUNT_PATH, NetworkType::Testnet)
                    .map_err(|error| error.to_string())?;
                println!("Ledger address: {}", identity.address);
                println!("Message: {message}");
                print!("Type SIGN after reviewing the message and address: ");
                std::io::stdout()
                    .flush()
                    .map_err(|error| error.to_string())?;
                let mut confirmation = String::new();
                std::io::stdin()
                    .read_line(&mut confirmation)
                    .map_err(|error| error.to_string())?;
                if confirmation.trim_end() != "SIGN" {
                    return Err("Ledger message signing cancelled".into());
                }
                let signature = client
                    .sign_message(&ACCOUNT_PATH, &message)
                    .map_err(|error| error.to_string())?;
                let signature = format!("0x{}", hex::encode(signature));
                if verify_neuron_message(&identity.address, &message, &signature)
                    .map_err(|error| error.to_string())?
                    .is_none()
                {
                    return Err("Ledger message signature failed local verification".into());
                }
                println!("Signature: {signature}");
            }
            LedgerCommand::Plan(args) => run_ledger_plan(args)?,
            LedgerCommand::Inspect { package } => {
                let package: LedgerTransferPackage = read_bounded_json(&package)?;
                let review = package.review().map_err(|error| error.to_string())?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "review": review,
                        "package": package,
                        "node_access": false,
                    }))
                    .map_err(|error| error.to_string())?
                );
            }
            LedgerCommand::Sign { package, output } => run_ledger_sign(&package, &output)?,
            LedgerCommand::Submit { package, node_url } => run_ledger_submit(&package, &node_url)?,
        },
        Command::Inspect { path } => {
            let report = neuron_legacy::inspect_profile(path).map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).expect("report serialization")
            );
        }
        Command::LegacyKeystoreDescriptor { path, network } => {
            let password = Zeroizing::new(
                rpassword::prompt_password("Legacy keystore password: ")
                    .map_err(|error| format!("Could not read legacy keystore password: {error}"))?,
            );
            let master =
                read_legacy_master_key(&path, &password).map_err(|error| error.to_string())?;
            drop(password);
            let account =
                NeuronAccount::from_master_key(&master).map_err(|error| error.to_string())?;
            drop(master);
            let descriptor = AccountDescriptor::neuron(&account, network.into());
            println!(
                "{}",
                descriptor.to_json().map_err(|error| error.to_string())?
            );
            eprintln!(
                "Watch-only descriptor created. Keep the original keystore and its password backed up; a mnemonic cannot be reconstructed from this file."
            );
        }
        Command::MultisigDescriptor { path, network } => {
            let file = std::fs::File::open(&path)
                .map_err(|error| format!("Could not read multisig configuration: {error}"))?;
            let mut json = String::new();
            file.take(64 * 1024 + 1)
                .read_to_string(&mut json)
                .map_err(|error| format!("Could not read multisig configuration: {error}"))?;
            if json.len() > 64 * 1024 {
                return Err("Multisig configuration exceeds 64 KiB".into());
            }
            let policy =
                MultisigPolicy::from_neuron_json(&json).map_err(|error| error.to_string())?;
            let descriptor = AccountDescriptor::multisig(policy, network.into())
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                descriptor.to_json().map_err(|error| error.to_string())?
            );
            eprintln!(
                "Keep the original signer keys and multisig policy backed up before receiving funds."
            );
        }
        Command::MultisigNew {
            network,
            version,
            require_first,
            threshold,
            signer_address,
        } => {
            let policy = MultisigPolicy::from_signer_addresses(
                version.into(),
                require_first,
                threshold,
                network.into(),
                &signer_address,
            )
            .map_err(|error| error.to_string())?;
            let descriptor = AccountDescriptor::multisig(policy, network.into())
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                descriptor.to_json().map_err(|error| error.to_string())?
            );
            eprintln!(
                "Back up this complete policy and all required signer wallets before receiving funds."
            );
        }
        Command::MultisigPlan(args) => run_multisig_transfer(args, &[], TransferAction::Plan)?,
        Command::MultisigSign(args) => {
            run_multisig_transfer(args.transfer, &args.signer, TransferAction::Sign)?
        }
        Command::MultisigSend(args) => {
            run_multisig_transfer(args.transfer, &args.signer, TransferAction::Send)?
        }
        Command::MessageVerify {
            address,
            signature,
            message_file,
        } => {
            let message = read_message(message_file.as_deref())?;
            let format = verify_neuron_message(&address, &message, &signature)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "address": address,
                    "valid": format.is_some(),
                    "format": match format {
                        Some(MessageSignatureFormat::Current) => Some("current"),
                        Some(MessageSignatureFormat::Legacy) => Some("legacy"),
                        None => None,
                    },
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::TransactionStatus {
            node_url,
            network,
            tx_hash,
        } => {
            let hash = H256::from_str(tx_hash.trim_start_matches("0x"))
                .map_err(|_| "Invalid transaction hash".to_string())?;
            let journal = Journal::open_local()?;
            if let Some(record) = journal.get(&hash)? {
                let requested_network = match network {
                    Network::Mainnet => "mainnet",
                    Network::Testnet => "testnet",
                };
                if record.network != requested_network {
                    return Err("Tracked transaction belongs to a different network".into());
                }
            }
            let report = transaction_status(&node_url, network.into(), hash)
                .map_err(|error| error.to_string())?;
            journal.update_status(
                &report.tx_hash,
                report.status.clone(),
                report.rejection_reason.clone(),
            )?;
            println!(
                "{}",
                serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?
            );
        }
        Command::TransactionJournal => {
            let journal = Journal::open_local()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "location": journal.root(),
                    "statuses_are_cached": true,
                    "transactions": journal.list()?,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::NodeSync { node_url, network } => {
            let progress = neuron_core::node_sync_progress(&node_url, network.into())
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&progress).map_err(|error| error.to_string())?
            );
        }
        Command::FeeQuote { node_url, network } => {
            let quote = fee_quote(&node_url, network.into()).map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&quote).map_err(|error| error.to_string())?
            );
        }
        Command::OfflinePlan(args) => run_offline_plan(args)?,
        Command::OfflineInspect { path, signed } => {
            if signed {
                let package: OfflineSignedPlainTransfer = read_bounded_json(&path)?;
                let review = package.review().map_err(|error| error.to_string())?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&review).map_err(|error| error.to_string())?
                );
            } else {
                let package: OfflinePlainTransferPackage = read_bounded_json(&path)?;
                let review = package.review().map_err(|error| error.to_string())?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&review).map_err(|error| error.to_string())?
                );
            }
        }
        Command::OfflineSign {
            vault,
            package,
            output,
        } => run_offline_sign(&vault, &package, &output)?,
        Command::OfflineSubmit { signed, node_url } => run_offline_submit(&signed, &node_url)?,
        Command::OfflineMultisigPlan(args) => run_offline_multisig_plan(args)?,
        Command::OfflineMultisigInspect { package } => {
            let package: OfflineMultisigPackage = read_bounded_json(&package)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&package.review().map_err(|error| error.to_string())?)
                    .map_err(|error| error.to_string())?
            );
        }
        Command::OfflineMultisigSign {
            package,
            output,
            signer,
        } => run_offline_multisig_sign(&package, &output, &signer)?,
        Command::OfflineMultisigSubmit { package, node_url } => {
            run_offline_multisig_submit(&package, &node_url)?
        }
        Command::OfflinePqPlan(args) => run_offline_pq_plan(args)?,
        Command::OfflinePqInspect { package } => {
            let package: OfflinePostQuantumPackage = read_bounded_json(&package)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&package.review().map_err(|error| error.to_string())?)
                    .map_err(|error| error.to_string())?
            );
        }
        Command::OfflinePqSign {
            vault,
            package,
            output,
        } => run_offline_pq_sign(&vault, &package, &output)?,
        Command::OfflinePqSubmit { package, node_url } => {
            run_offline_pq_submit(&package, &node_url)?
        }
        Command::OfflineTokenPlan(args) => run_offline_token_plan(args)?,
        Command::OfflineTokenInspect { path, signed } => {
            if signed {
                let package: OfflineSignedTokenTransfer = read_bounded_json(&path)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "review": package.review().map_err(|error| error.to_string())?,
                        "signed_transaction": package.signed_transaction,
                    }))
                    .map_err(|error| error.to_string())?
                );
            } else {
                let package: OfflineTokenTransferPackage = read_bounded_json(&path)?;
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "review": package.review().map_err(|error| error.to_string())?,
                        "transaction": package.transaction,
                    }))
                    .map_err(|error| error.to_string())?
                );
            }
        }
        Command::OfflineTokenSign {
            vault,
            package,
            output,
        } => run_offline_token_sign(&vault, &package, &output)?,
        Command::OfflineTokenSubmit { signed, node_url } => {
            run_offline_token_submit(&signed, &node_url)?
        }
        Command::Wallet { command } => run_wallet(command)?,
        Command::DescriptorAddress {
            path,
            branch,
            index,
        } => {
            let descriptor = load_descriptor(&path)?;
            let address = descriptor_address(&descriptor, branch, index)?;
            println!("{address}");
        }
        Command::DescriptorAcpAddress {
            path,
            branch,
            index,
        } => {
            let descriptor = load_descriptor(&path)?;
            let owner = descriptor_address(&descriptor, branch, index)?;
            let address = acp_address_for_standard(&owner).map_err(|error| error.to_string())?;
            println!("{address}");
        }
        Command::DescriptorAcpInventory {
            path,
            node_url,
            branch,
            index,
            max_cells,
        } => {
            let descriptor = load_descriptor(&path)?;
            let owner = descriptor_address(&descriptor, branch, index)?;
            let address = acp_address_for_standard(&owner).map_err(|error| error.to_string())?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            let inventory = source
                .address_inventory(&address, max_cells)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "owner": owner,
                    "address": address,
                    "inventory": inventory,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::ChequeAddress { sender, receiver } => {
            println!(
                "{}",
                cheque_address(&sender, &receiver).map_err(|error| error.to_string())?
            );
        }
        Command::ChequeInventory {
            sender,
            receiver,
            node_url,
            max_cells,
        } => {
            let address = cheque_address(&sender, &receiver).map_err(|error| error.to_string())?;
            let network = ckb_sdk::types::Address::from_str(&sender)
                .map_err(|error| error.to_string())?
                .network();
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            let inventory = source
                .address_inventory(&address, max_cells)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "sender": sender,
                    "receiver": receiver,
                    "address": address,
                    "inventory": inventory,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::DescriptorScan {
            path,
            node_url,
            gap_limit,
            max_addresses_per_branch,
        } => {
            let descriptor = load_descriptor(&path)?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            eprintln!(
                "Indexer ready at block {}. The node will see the addresses you query.",
                source.initial_indexer_tip()
            );
            if let Some(account) = descriptor
                .neuron_account()
                .map_err(|error| error.to_string())?
            {
                let report = discover_account(
                    &account,
                    &source,
                    descriptor.network().into(),
                    DiscoveryOptions {
                        gap_limit,
                        max_addresses_per_branch,
                    },
                )
                .map_err(|error| error.to_string())?;
                print_discovery_report(&source, &report)?;
            } else {
                let address = descriptor_address(&descriptor, BranchArg::Receiving, 0)?;
                let activity = source
                    .activity(&address)
                    .map_err(|error| error.to_string())?;
                println!("Single-address account: {address}");
                println!("History found: {}", activity.has_history);
                println!(
                    "Live capacity: {} shannons",
                    activity.live_capacity_shannons
                );
                println!("Watch-only: this wallet cannot sign for this address.");
            }
        }
        Command::DescriptorHistory {
            path,
            node_url,
            branch,
            index,
            max_entries,
            details,
        } => {
            let descriptor = load_descriptor(&path)?;
            let address = descriptor_address(&descriptor, branch, index)?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            let history = if details {
                serde_json::to_value(
                    source
                        .address_history_details(&address, max_entries.min(100))
                        .map_err(|error| error.to_string())?,
                )
                .map_err(|error| error.to_string())?
            } else {
                serde_json::to_value(
                    source
                        .address_history(&address, max_entries)
                        .map_err(|error| error.to_string())?,
                )
                .map_err(|error| error.to_string())?
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "address": address,
                    "detailed": details,
                    "history": history,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::DescriptorAccountHistory {
            path,
            node_url,
            gap_limit,
            max_addresses_per_branch,
            max_entries,
        } => {
            if max_entries == 0 || max_entries > 100 {
                return Err("Account history preview limit must be 1 to 100 transactions".into());
            }
            let descriptor = load_descriptor(&path)?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            let addresses =
                discovered_addresses(&descriptor, &source, gap_limit, max_addresses_per_branch)?;
            if addresses.len() > 100 {
                return Err("Account history preview supports up to 100 used addresses".into());
            }
            let histories = addresses
                .iter()
                .map(|address| {
                    source
                        .address_history(address, max_entries)
                        .map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let history = merge_account_history(&histories, max_entries as usize)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&history).map_err(|error| error.to_string())?
            );
        }
        Command::DescriptorAccountDao {
            path,
            node_url,
            gap_limit,
            max_addresses_per_branch,
            max_positions,
        } => {
            if max_positions == 0 || max_positions > 100 {
                return Err("Account DAO preview limit must be 1 to 100 positions".into());
            }
            let descriptor = load_descriptor(&path)?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            let addresses =
                discovered_addresses(&descriptor, &source, gap_limit, max_addresses_per_branch)?;
            if addresses.len() > 100 {
                return Err("Account DAO preview supports up to 100 used addresses".into());
            }
            let positions = addresses
                .iter()
                .map(|address| {
                    source
                        .dao_positions(address, max_positions)
                        .map(|result| (address.clone(), result))
                        .map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            let account = merge_account_dao(&positions, max_positions as usize)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&account).map_err(|error| error.to_string())?
            );
        }
        Command::DescriptorDao {
            path,
            node_url,
            branch,
            index,
            max_cells,
        } => {
            let descriptor = load_descriptor(&path)?;
            let address = descriptor_address(&descriptor, branch, index)?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            let dao = source
                .dao_positions(&address, max_cells)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "address": address,
                    "dao": dao,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::DescriptorInventory {
            path,
            node_url,
            branch,
            index,
            max_cells,
        } => {
            let descriptor = load_descriptor(&path)?;
            let address = descriptor_address(&descriptor, branch, index)?;
            let source = IndexerAddressSource::connect(&node_url, descriptor.network().into(), 10)
                .map_err(|error| error.to_string())?;
            let inventory = source
                .address_inventory(&address, max_cells)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "address": address,
                    "inventory": inventory,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::DescriptorAccountInventory {
            path,
            node_url,
            gap_limit,
            max_addresses_per_branch,
            max_cells_per_address,
        } => {
            if max_cells_per_address == 0 {
                return Err("Cell cap per address must be greater than zero".into());
            }
            let descriptor = load_descriptor(&path)?;
            let network = descriptor.network().into();
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            let mut rows = Vec::new();
            let mut inventories = Vec::new();
            let scanned_addresses: u32;
            if let Some(account) = descriptor
                .neuron_account()
                .map_err(|error| error.to_string())?
            {
                let report = discover_account(
                    &account,
                    &source,
                    network,
                    DiscoveryOptions {
                        gap_limit,
                        max_addresses_per_branch,
                    },
                )
                .map_err(|error| error.to_string())?;
                if !report.complete() {
                    return Err("Account discovery reached the address cap before the unused gap; increase --max-addresses-per-branch".into());
                }
                scanned_addresses = report
                    .receiving
                    .scanned_addresses
                    .checked_add(report.change.scanned_addresses)
                    .ok_or("Address count overflow")?;
                for used in report.receiving.used.iter().chain(&report.change.used) {
                    let inventory = source
                        .address_inventory(&used.address, max_cells_per_address)
                        .map_err(|error| error.to_string())?;
                    rows.push(serde_json::json!({
                        "branch": match used.branch { Branch::Receiving => "receiving", Branch::Change => "change" },
                        "index": used.index,
                        "address": used.address,
                        "inventory": &inventory,
                    }));
                    inventories.push(inventory);
                }
            } else {
                let address = descriptor_address(&descriptor, BranchArg::Receiving, 0)?;
                let inventory = source
                    .address_inventory(&address, max_cells_per_address)
                    .map_err(|error| error.to_string())?;
                rows.push(serde_json::json!({"address": address, "inventory": &inventory}));
                inventories.push(inventory);
                scanned_addresses = 1;
            }
            let summary =
                merge_account_inventories(&inventories).map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "scanned_addresses": scanned_addresses,
                    "live_capacity_shannons": summary.live_capacity_shannons,
                    "tokens": summary.tokens,
                    "addresses": rows,
                    "indexer_tip_min": summary.indexer_tip_min,
                    "indexer_tip_max": summary.indexer_tip_max,
                    "atomic_snapshot": false,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        Command::Light { command } => run_light(command)?,
        Command::Discover {
            node_url,
            network,
            gap_limit,
            max_addresses_per_branch,
        } => {
            if gap_limit == 0 || max_addresses_per_branch == 0 {
                return Err("Gap limit and address cap must both be greater than zero".into());
            }
            let network = network.into();
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            eprintln!(
                "Indexer ready at block {}. The node will see the derived addresses you query.",
                source.initial_indexer_tip()
            );
            eprintln!(
                "Development preview: use only a disposable test mnemonic, not one protecting real funds."
            );
            let phrase = Zeroizing::new(
                rpassword::prompt_password("Recovery phrase: ")
                    .map_err(|error| format!("Could not read recovery phrase: {error}"))?,
            );
            let account =
                NeuronAccount::from_mnemonic(&phrase).map_err(|error| error.to_string())?;
            drop(phrase);
            eprintln!("Scanning receiving and change addresses...");
            let report = discover_account(
                &account,
                &source,
                network,
                DiscoveryOptions {
                    gap_limit,
                    max_addresses_per_branch,
                },
            )
            .map_err(|error| error.to_string())?;
            print_discovery_report(&source, &report)?;
        }
    }
    Ok(())
}

fn load_descriptor(path: &PathBuf) -> Result<AccountDescriptor, String> {
    let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
    if metadata.len() > 16 * 1024 {
        return Err("Account descriptor is too large".into());
    }
    let json = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    AccountDescriptor::from_json(&json).map_err(|error| error.to_string())
}

fn network_name(network: Network) -> &'static str {
    match network {
        Network::Mainnet => "mainnet",
        Network::Testnet => "testnet",
    }
}

fn parse_tx_hash(value: &str) -> Result<H256, String> {
    value
        .trim_start_matches("0x")
        .parse()
        .map_err(|_| "Transaction hash must be 32 bytes of hexadecimal".into())
}

fn parse_selected_cells(values: &[String]) -> Result<Vec<OutPoint>, String> {
    values
        .iter()
        .map(|value| {
            let (hash, index) = value
                .split_once(':')
                .ok_or("Selected cell must be TX_HASH:INDEX")?;
            let hash = parse_tx_hash(hash)?;
            let index = if let Some(hex) = index.strip_prefix("0x") {
                u32::from_str_radix(hex, 16)
            } else {
                index.parse::<u32>()
            }
            .map_err(|_| "Selected cell index must be a u32 in decimal or 0x hexadecimal")?;
            Ok(OutPoint::new(hash.pack(), index))
        })
        .collect()
}

fn cell_inventory(
    args: &CellListArgs,
) -> Result<(&'static str, String, neuron_core::AddressInventory), String> {
    let descriptor = load_descriptor(&args.descriptor)?;
    let network = if descriptor.network() == DescriptorNetwork::Testnet {
        "testnet"
    } else {
        "mainnet"
    };
    let address = descriptor_address(&descriptor, args.branch, args.index)?;
    let source = IndexerAddressSource::connect(&args.node_url, descriptor.network().into(), 10)
        .map_err(|error| error.to_string())?;
    let inventory = source
        .address_inventory(&address, args.max_cells)
        .map_err(|error| error.to_string())?;
    Ok((network, address, inventory))
}

fn descriptor_address(
    descriptor: &AccountDescriptor,
    branch: BranchArg,
    index: u32,
) -> Result<String, String> {
    let requirement = descriptor.recovery_requirement();
    if !matches!(requirement, RecoveryRequirement::NeuronMnemonicOrMasterKey)
        && (index != 0 || !matches!(branch, BranchArg::Receiving))
    {
        return Err("Single-address descriptors do not support HD branches or indexes".into());
    }
    match requirement {
        RecoveryRequirement::NeuronMnemonicOrMasterKey => descriptor
            .address(branch.into(), index)
            .map_err(|error| error.to_string()),
        RecoveryRequirement::SeparatePostQuantumSecretKey => descriptor
            .post_quantum_address()
            .map_err(|error| error.to_string()),
        RecoveryRequirement::MultisigSignerKeysAndPolicy => descriptor
            .multisig_address()
            .map_err(|error| error.to_string()),
        RecoveryRequirement::LedgerDeviceOrRecoveryPhrase => descriptor
            .ledger_address()
            .map_err(|error| error.to_string()),
    }
}

fn discovered_addresses(
    descriptor: &AccountDescriptor,
    source: &IndexerAddressSource,
    gap_limit: u32,
    max_addresses_per_branch: u32,
) -> Result<Vec<String>, String> {
    if let Some(account) = descriptor
        .neuron_account()
        .map_err(|error| error.to_string())?
    {
        let report = discover_account(
            &account,
            source,
            descriptor.network().into(),
            DiscoveryOptions {
                gap_limit,
                max_addresses_per_branch,
            },
        )
        .map_err(|error| error.to_string())?;
        if !report.complete() {
            return Err("Account scan is incomplete; increase the address cap".into());
        }
        Ok(report
            .receiving
            .used
            .iter()
            .chain(&report.change.used)
            .map(|used| used.address.clone())
            .collect())
    } else {
        Ok(vec![descriptor_address(
            descriptor,
            BranchArg::Receiving,
            0,
        )?])
    }
}

fn print_discovery_report(
    source: &IndexerAddressSource,
    report: &DiscoveryReport,
) -> Result<(), String> {
    println!("Indexer tip before scan: {}", source.initial_indexer_tip());
    for branch in [&report.receiving, &report.change] {
        println!(
            "{:?}: {} addresses checked",
            branch.branch, branch.scanned_addresses
        );
        for item in &branch.used {
            println!(
                "  {}: {} (live capacity: {} shannons)",
                item.index, item.address, item.live_capacity_shannons
            );
        }
    }
    println!(
        "Total live capacity in discovered locks: {} shannons",
        report.live_capacity_shannons
    );
    if !report.complete() {
        return Err("Discovery is incomplete: the address cap was reached before the unused-address gap. Increase --max-addresses-per-branch and scan again.".into());
    }
    Ok(())
}

fn run_light(command: LightCommand) -> Result<(), String> {
    match command {
        LightCommand::Register {
            node_url,
            network,
            address,
        } => {
            let source = LightClientAddressSource::connect(&node_url, network.into())
                .map_err(|error| error.to_string())?;
            source
                .register_address(&address)
                .map_err(|error| error.to_string())?;
            println!(
                "Address registered from genesis. Wait for light-client indexing before querying activity."
            );
        }
        LightCommand::Activity {
            node_url,
            network,
            address,
        } => {
            let source = LightClientAddressSource::connect(&node_url, network.into())
                .map_err(|error| error.to_string())?;
            let activity = source
                .activity(&address)
                .map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "address": address,
                    "has_history": activity.has_history,
                    "live_capacity_shannons": activity.live_capacity_shannons,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        LightCommand::RegisterAccount {
            descriptor,
            node_url,
            addresses_per_branch,
        } => {
            if !(1..=1_000).contains(&addresses_per_branch) {
                return Err("Register between 1 and 1,000 addresses per branch".into());
            }
            let descriptor = load_descriptor(&descriptor)?;
            if descriptor
                .neuron_account()
                .map_err(|error| error.to_string())?
                .is_none()
            {
                return Err(
                    "Light-client account registration requires a Neuron HD descriptor".into(),
                );
            }
            let mut addresses = Vec::with_capacity(addresses_per_branch as usize * 2);
            for branch in [Branch::Receiving, Branch::Change] {
                for index in 0..addresses_per_branch {
                    addresses.push(
                        descriptor
                            .address(branch, index)
                            .map_err(|error| error.to_string())?,
                    );
                }
            }
            let source = LightClientAddressSource::connect(&node_url, descriptor.network().into())
                .map_err(|error| error.to_string())?;
            let updated = source
                .register_addresses(&addresses)
                .map_err(|error| error.to_string())?;
            println!(
                "Registered or checked {} addresses across both branches; {} new or late-start scripts were set from genesis. Wait for light-client indexing before discovery.",
                addresses.len(),
                updated
            );
        }
        LightCommand::DiscoverAccount {
            descriptor,
            node_url,
            gap_limit,
            max_addresses_per_branch,
        } => {
            if gap_limit == 0 || !(1..=1_000).contains(&max_addresses_per_branch) {
                return Err(
                    "Use a positive gap limit and an address cap of 1 to 1,000 per branch".into(),
                );
            }
            let descriptor = load_descriptor(&descriptor)?;
            let account = descriptor
                .neuron_account()
                .map_err(|error| error.to_string())?
                .ok_or("Light-client account discovery requires a Neuron HD descriptor")?;
            let source = LightClientAddressSource::connect(&node_url, descriptor.network().into())
                .map_err(|error| error.to_string())?;
            let report = discover_account(
                &account,
                &source,
                descriptor.network().into(),
                DiscoveryOptions {
                    gap_limit,
                    max_addresses_per_branch,
                },
            )
            .map_err(|error| error.to_string())?;
            for branch in [&report.receiving, &report.change] {
                println!(
                    "{:?}: {} addresses checked; complete: {}",
                    branch.branch, branch.scanned_addresses, branch.complete
                );
                for used in &branch.used {
                    println!(
                        "  {}: {} (live capacity: {} shannons)",
                        used.index, used.address, used.live_capacity_shannons
                    );
                }
            }
            println!(
                "Total live capacity: {} shannons",
                report.live_capacity_shannons
            );
            if !report.complete() {
                return Err("Light-client discovery reached the address cap before the unused gap. Register and scan a wider range.".into());
            }
        }
    }
    Ok(())
}

fn run_wallet(command: WalletCommand) -> Result<(), String> {
    eprintln!("Development preview: use only disposable test wallets, not real funds.");
    match command {
        WalletCommand::New { path } => {
            if !std::io::stdout().is_terminal() {
                return Err(
                    "A terminal is required to display a newly generated recovery phrase".into(),
                );
            }
            let password = prompt_new_password()?;
            let phrase = generate_phrase().map_err(|error| error.to_string())?;
            create(&path, &phrase, &password).map_err(|error| error.to_string())?;
            println!(
                "Recovery phrase (write it down offline; anyone with it can control this wallet):"
            );
            println!("{}", phrase.as_str());
            println!("Encrypted vault created: {}", path.display());
        }
        WalletCommand::Import { path } => {
            let phrase = Zeroizing::new(
                rpassword::prompt_password("Recovery phrase: ")
                    .map_err(|error| format!("Could not read recovery phrase: {error}"))?,
            );
            let password = prompt_new_password()?;
            create(&path, &phrase, &password).map_err(|error| error.to_string())?;
            println!("Encrypted vault created: {}", path.display());
        }
        WalletCommand::PhraseExport { path } => {
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                return Err(
                    "An interactive terminal is required to export a recovery phrase".into(),
                );
            }
            print!("Type EXPORT to reveal the recovery phrase on this terminal: ");
            std::io::stdout()
                .flush()
                .map_err(|error| error.to_string())?;
            let mut confirmation = String::new();
            std::io::stdin()
                .read_line(&mut confirmation)
                .map_err(|error| format!("Could not read export confirmation: {error}"))?;
            if confirmation.trim_end() != "EXPORT" {
                return Err("Recovery phrase export cancelled".into());
            }
            let password = Zeroizing::new(
                rpassword::prompt_password("Vault password: ")
                    .map_err(|error| format!("Could not read vault password: {error}"))?,
            );
            let phrase = unlock(&path, &password).map_err(|error| error.to_string())?;
            println!("Recovery phrase (keep offline and private):");
            println!("{}", phrase.as_str());
        }
        WalletCommand::KeystoreImport {
            source,
            destination,
            network,
        } => {
            let old_password = Zeroizing::new(
                rpassword::prompt_password("Legacy keystore password: ")
                    .map_err(|error| format!("Could not read legacy keystore password: {error}"))?,
            );
            let master = read_legacy_master_key(&source, &old_password)
                .map_err(|error| error.to_string())?;
            drop(old_password);
            let account =
                NeuronAccount::from_master_key(&master).map_err(|error| error.to_string())?;
            let address = account
                .address(Branch::Receiving, 0, network.into())
                .map_err(|error| error.to_string())?;
            println!("Recovered receiving address 0: {address}");
            let new_password = prompt_new_password()?;
            create_neuron_master_key(&destination, &master, &new_password)
                .map_err(|error| error.to_string())?;
            drop(master);
            drop(new_password);
            println!(
                "Encrypted master-key vault created: {}",
                destination.display()
            );
            println!(
                "Keep the original keystore and password until the new vault has passed a separate backup drill. A mnemonic cannot be reconstructed from this key."
            );
        }
        WalletCommand::MessageSign {
            path,
            network,
            index,
            branch,
            message_file,
        } => {
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                return Err(
                    "An interactive terminal is required to review and sign a message".into(),
                );
            }
            let message = read_message(message_file.as_deref())?;
            let password = Zeroizing::new(
                rpassword::prompt_password("Vault password: ")
                    .map_err(|error| format!("Could not read vault password: {error}"))?,
            );
            let secret = unlock_neuron_secret(&path, &password)?;
            drop(password);
            let account = secret.account()?;
            let address = account
                .address(branch.into(), index, network.into())
                .map_err(|error| error.to_string())?;
            println!("Address: {address}");
            println!("Message to sign:\n{message}");
            print!("Type SIGN after reviewing the message above: ");
            std::io::stdout()
                .flush()
                .map_err(|error| error.to_string())?;
            let mut confirmation = String::new();
            std::io::stdin()
                .read_line(&mut confirmation)
                .map_err(|error| error.to_string())?;
            if confirmation.trim_end() != "SIGN" {
                return Err("Message signing cancelled".into());
            }
            let signature = match secret {
                NeuronSecret::Mnemonic(phrase) => sign_neuron_message(
                    &phrase,
                    branch.into(),
                    index,
                    network.into(),
                    &address,
                    &message,
                ),
                NeuronSecret::Master(master) => sign_neuron_message_from_master(
                    &master,
                    branch.into(),
                    index,
                    network.into(),
                    &address,
                    &message,
                ),
            }
            .map_err(|error| error.to_string())?;
            println!("Signature: {signature}");
        }
        WalletCommand::PqNew { path, network } => {
            let password = prompt_new_password()?;
            let key = PostQuantumKey::generate().map_err(|error| error.to_string())?;
            create_post_quantum_key(&path, &key.secret_bytes(), &password)
                .map_err(|error| error.to_string())?;
            print_post_quantum_identity(&key, network)?;
            println!(
                "Encrypted post-quantum key vault created: {}",
                path.display()
            );
            println!(
                "Back up the vault file and password separately. Use wallet pq-export to make an offline raw-key backup."
            );
        }
        WalletCommand::PqImport { path, network } => {
            let text = Zeroizing::new(
                rpassword::prompt_password("Post-quantum recovery key (128 hex characters): ")
                    .map_err(|error| format!("Could not read recovery key: {error}"))?,
            );
            let secret = parse_post_quantum_secret(&text)?;
            let key =
                PostQuantumKey::from_secret_bytes(&secret).map_err(|error| error.to_string())?;
            drop(text);
            drop(secret);
            let password = prompt_new_password()?;
            create_post_quantum_key(&path, &key.secret_bytes(), &password)
                .map_err(|error| error.to_string())?;
            print_post_quantum_identity(&key, network)?;
            println!(
                "Encrypted post-quantum key vault created: {}",
                path.display()
            );
        }
        WalletCommand::PqDescriptor { path, network } => {
            let key = unlock_post_quantum_vault(&path)?;
            print_post_quantum_identity(&key, network)?;
        }
        WalletCommand::PqExport { path } => {
            if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
                return Err("An interactive terminal is required to export a recovery key".into());
            }
            print!("Type EXPORT to reveal the raw recovery key on this terminal: ");
            std::io::stdout()
                .flush()
                .map_err(|error| error.to_string())?;
            let mut confirmation = String::new();
            std::io::stdin()
                .read_line(&mut confirmation)
                .map_err(|error| format!("Could not read export confirmation: {error}"))?;
            if confirmation.trim_end() != "EXPORT" {
                return Err("Recovery key export cancelled".into());
            }
            let key = unlock_post_quantum_vault(&path)?;
            let secret = Zeroizing::new(hex::encode(&key.secret_bytes()[..]));
            println!("Raw post-quantum recovery key (keep offline and private):");
            println!("{}", secret.as_str());
        }
        WalletCommand::Descriptor { path, network } => {
            let account = unlock_neuron_account(&path)?;
            let descriptor = AccountDescriptor::neuron(&account, network.into());
            println!(
                "{}",
                descriptor.to_json().map_err(|error| error.to_string())?
            );
        }
        WalletCommand::Receive {
            path,
            network,
            index,
        } => {
            let account = unlock_neuron_account(&path)?;
            let address = account
                .address(neuron_core::Branch::Receiving, index, network.into())
                .map_err(|error| error.to_string())?;
            println!("{address}");
        }
        WalletCommand::Balance {
            path,
            node_url,
            network,
            index,
            branch,
            max_cells,
        } => {
            let network = network.into();
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            let account = unlock_neuron_account(&path)?;
            let address = account
                .address(branch.into(), index, network)
                .map_err(|error| error.to_string())?;
            let inventory = source
                .address_inventory(&address, max_cells)
                .map_err(|error| error.to_string())?;
            let balance = inventory.balance;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "address": address,
                    "index": index,
                    "branch": match branch { BranchArg::Receiving => "receiving", BranchArg::Change => "change" },
                    "plain_shannons": balance.plain_shannons,
                    "dao_shannons": balance.dao_shannons,
                    "typed_shannons": balance.typed_shannons,
                    "data_shannons": balance.data_shannons,
                    "total_shannons": balance.total_shannons,
                    "live_cells": balance.live_cells,
                    "indexer_tip": balance.indexer_tip,
                    "tokens": inventory.tokens,
                    "unrecognized_typed_cells": inventory.unrecognized_typed_cells,
                }))
                .map_err(|error| error.to_string())?
            );
        }
        WalletCommand::Plan(args) => {
            run_transfer(args, TransferAction::Plan, PlainTransferKind::Ordinary)?
        }
        WalletCommand::Sign(args) => {
            run_transfer(args, TransferAction::Sign, PlainTransferKind::Ordinary)?
        }
        WalletCommand::Send(args) => {
            run_transfer(args, TransferAction::Send, PlainTransferKind::Ordinary)?
        }
        WalletCommand::AcpCreatePlan(args) => {
            run_transfer(args, TransferAction::Plan, PlainTransferKind::AcpCreation)?
        }
        WalletCommand::AcpCreateSign(args) => {
            run_transfer(args, TransferAction::Sign, PlainTransferKind::AcpCreation)?
        }
        WalletCommand::AcpCreateSend(args) => {
            run_transfer(args, TransferAction::Send, PlainTransferKind::AcpCreation)?
        }
        WalletCommand::AcpDepositPlan(args) => {
            run_transfer(args, TransferAction::Plan, PlainTransferKind::AcpDeposit)?
        }
        WalletCommand::AcpDepositSign(args) => {
            run_transfer(args, TransferAction::Sign, PlainTransferKind::AcpDeposit)?
        }
        WalletCommand::AcpDepositSend(args) => {
            run_transfer(args, TransferAction::Send, PlainTransferKind::AcpDeposit)?
        }
        WalletCommand::AcpWithdrawPlan(args) => {
            run_transfer(args, TransferAction::Plan, PlainTransferKind::AcpWithdrawal)?
        }
        WalletCommand::AcpWithdrawSign(args) => {
            run_transfer(args, TransferAction::Sign, PlainTransferKind::AcpWithdrawal)?
        }
        WalletCommand::AcpWithdrawSend(args) => {
            run_transfer(args, TransferAction::Send, PlainTransferKind::AcpWithdrawal)?
        }
        WalletCommand::PqPlan(args) => run_post_quantum_transfer(args, TransferAction::Plan)?,
        WalletCommand::PqSign(args) => run_post_quantum_transfer(args, TransferAction::Sign)?,
        WalletCommand::PqSend(args) => run_post_quantum_transfer(args, TransferAction::Send)?,
        WalletCommand::DaoDepositPlan(args) => run_dao_deposit(args, TransferAction::Plan)?,
        WalletCommand::DaoDepositSign(args) => run_dao_deposit(args, TransferAction::Sign)?,
        WalletCommand::DaoDepositSend(args) => run_dao_deposit(args, TransferAction::Send)?,
        WalletCommand::DaoPreparePlan(args) => run_dao_prepare(args, TransferAction::Plan)?,
        WalletCommand::DaoPrepareSign(args) => run_dao_prepare(args, TransferAction::Sign)?,
        WalletCommand::DaoPrepareSend(args) => run_dao_prepare(args, TransferAction::Send)?,
        WalletCommand::DaoClaimPlan(args) => run_dao_claim(args, TransferAction::Plan)?,
        WalletCommand::DaoClaimSign(args) => run_dao_claim(args, TransferAction::Sign)?,
        WalletCommand::DaoClaimSend(args) => run_dao_claim(args, TransferAction::Send)?,
        WalletCommand::XudtIssuePlan(args) => {
            run_token_issue(args, TransferAction::Plan, TokenStandard::Xudt)?
        }
        WalletCommand::XudtIssueSign(args) => {
            run_token_issue(args, TransferAction::Sign, TokenStandard::Xudt)?
        }
        WalletCommand::XudtIssueSend(args) => {
            run_token_issue(args, TransferAction::Send, TokenStandard::Xudt)?
        }
        WalletCommand::AcpXudtCreatePlan(args) => run_token_transfer(
            args,
            TransferAction::Plan,
            TokenStandard::Xudt,
            TokenReceiverMode::Acp,
        )?,
        WalletCommand::AcpXudtCreateSign(args) => run_token_transfer(
            args,
            TransferAction::Sign,
            TokenStandard::Xudt,
            TokenReceiverMode::Acp,
        )?,
        WalletCommand::AcpXudtCreateSend(args) => run_token_transfer(
            args,
            TransferAction::Send,
            TokenStandard::Xudt,
            TokenReceiverMode::Acp,
        )?,
        WalletCommand::XudtTransferPlan(args) => run_token_transfer(
            args,
            TransferAction::Plan,
            TokenStandard::Xudt,
            TokenReceiverMode::Standard,
        )?,
        WalletCommand::XudtTransferSign(args) => run_token_transfer(
            args,
            TransferAction::Sign,
            TokenStandard::Xudt,
            TokenReceiverMode::Standard,
        )?,
        WalletCommand::XudtTransferSend(args) => run_token_transfer(
            args,
            TransferAction::Send,
            TokenStandard::Xudt,
            TokenReceiverMode::Standard,
        )?,
        WalletCommand::SudtIssuePlan(args) => {
            run_token_issue(args, TransferAction::Plan, TokenStandard::Sudt)?
        }
        WalletCommand::SudtIssueSign(args) => {
            run_token_issue(args, TransferAction::Sign, TokenStandard::Sudt)?
        }
        WalletCommand::SudtIssueSend(args) => {
            run_token_issue(args, TransferAction::Send, TokenStandard::Sudt)?
        }
        WalletCommand::AcpSudtCreatePlan(args) => run_token_transfer(
            args,
            TransferAction::Plan,
            TokenStandard::Sudt,
            TokenReceiverMode::Acp,
        )?,
        WalletCommand::AcpSudtCreateSign(args) => run_token_transfer(
            args,
            TransferAction::Sign,
            TokenStandard::Sudt,
            TokenReceiverMode::Acp,
        )?,
        WalletCommand::AcpSudtCreateSend(args) => run_token_transfer(
            args,
            TransferAction::Send,
            TokenStandard::Sudt,
            TokenReceiverMode::Acp,
        )?,
        WalletCommand::SudtTransferPlan(args) => run_token_transfer(
            args,
            TransferAction::Plan,
            TokenStandard::Sudt,
            TokenReceiverMode::Standard,
        )?,
        WalletCommand::SudtTransferSign(args) => run_token_transfer(
            args,
            TransferAction::Sign,
            TokenStandard::Sudt,
            TokenReceiverMode::Standard,
        )?,
        WalletCommand::SudtTransferSend(args) => run_token_transfer(
            args,
            TransferAction::Send,
            TokenStandard::Sudt,
            TokenReceiverMode::Standard,
        )?,
        WalletCommand::ChequeIssuePlan(args) => run_token_transfer(
            args,
            TransferAction::Plan,
            TokenStandard::Sudt,
            TokenReceiverMode::Cheque,
        )?,
        WalletCommand::ChequeIssueSign(args) => run_token_transfer(
            args,
            TransferAction::Sign,
            TokenStandard::Sudt,
            TokenReceiverMode::Cheque,
        )?,
        WalletCommand::ChequeIssueSend(args) => run_token_transfer(
            args,
            TransferAction::Send,
            TokenStandard::Sudt,
            TokenReceiverMode::Cheque,
        )?,
        WalletCommand::ChequeClaimPlan(args) => run_cheque_claim(args, TransferAction::Plan)?,
        WalletCommand::ChequeClaimSign(args) => run_cheque_claim(args, TransferAction::Sign)?,
        WalletCommand::ChequeClaimSend(args) => run_cheque_claim(args, TransferAction::Send)?,
        WalletCommand::ChequeWithdrawPlan(args) => run_cheque_withdraw(args, TransferAction::Plan)?,
        WalletCommand::ChequeWithdrawSign(args) => run_cheque_withdraw(args, TransferAction::Sign)?,
        WalletCommand::ChequeWithdrawSend(args) => run_cheque_withdraw(args, TransferAction::Send)?,
        WalletCommand::AcpSudtDepositPlan(args) => {
            run_acp_token_deposit(args, TransferAction::Plan, TokenStandard::Sudt)?
        }
        WalletCommand::AcpSudtDepositSign(args) => {
            run_acp_token_deposit(args, TransferAction::Sign, TokenStandard::Sudt)?
        }
        WalletCommand::AcpSudtDepositSend(args) => {
            run_acp_token_deposit(args, TransferAction::Send, TokenStandard::Sudt)?
        }
        WalletCommand::AcpSudtWithdrawPlan(args) => {
            run_acp_token_withdraw(args, TransferAction::Plan, TokenStandard::Sudt)?
        }
        WalletCommand::AcpSudtWithdrawSign(args) => {
            run_acp_token_withdraw(args, TransferAction::Sign, TokenStandard::Sudt)?
        }
        WalletCommand::AcpSudtWithdrawSend(args) => {
            run_acp_token_withdraw(args, TransferAction::Send, TokenStandard::Sudt)?
        }
        WalletCommand::AcpXudtDepositPlan(args) => {
            run_acp_token_deposit(args, TransferAction::Plan, TokenStandard::Xudt)?
        }
        WalletCommand::AcpXudtDepositSign(args) => {
            run_acp_token_deposit(args, TransferAction::Sign, TokenStandard::Xudt)?
        }
        WalletCommand::AcpXudtDepositSend(args) => {
            run_acp_token_deposit(args, TransferAction::Send, TokenStandard::Xudt)?
        }
        WalletCommand::AcpXudtWithdrawPlan(args) => {
            run_acp_token_withdraw(args, TransferAction::Plan, TokenStandard::Xudt)?
        }
        WalletCommand::AcpXudtWithdrawSign(args) => {
            run_acp_token_withdraw(args, TransferAction::Sign, TokenStandard::Xudt)?
        }
        WalletCommand::AcpXudtWithdrawSend(args) => {
            run_acp_token_withdraw(args, TransferAction::Send, TokenStandard::Xudt)?
        }
    }
    Ok(())
}

struct SignerLocation {
    vault: PathBuf,
    branch: Branch,
    index: u32,
}

fn parse_signer_location(spec: &str) -> Result<SignerLocation, String> {
    let mut parts = spec.rsplitn(3, ':');
    let index = parts
        .next()
        .ok_or("Signer must be VAULT_PATH:receiving|change:INDEX")?
        .parse::<u32>()
        .map_err(|_| "Signer index must be a nonnegative integer")?;
    let branch = match parts.next() {
        Some("receiving") => Branch::Receiving,
        Some("change") => Branch::Change,
        _ => return Err("Signer branch must be receiving or change".into()),
    };
    let vault = parts
        .next()
        .filter(|part| !part.is_empty())
        .ok_or("Signer vault path is missing")?;
    Ok(SignerLocation {
        vault: PathBuf::from(vault),
        branch,
        index,
    })
}

fn run_multisig_transfer(
    args: MultisigTransferArgs,
    signer_specs: &[String],
    action: TransferAction,
) -> Result<(), String> {
    let descriptor = load_descriptor(&args.descriptor)?;
    let policy = descriptor
        .multisig_policy()
        .map_err(|error| error.to_string())?;
    if action != TransferAction::Plan && descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Multisig signing is limited to testnet".into());
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err("An interactive terminal is required for multisig signing".into());
    }
    let locations = signer_specs
        .iter()
        .map(|spec| parse_signer_location(spec))
        .collect::<Result<Vec<_>, _>>()?;
    if action != TransferAction::Plan && (locations.is_empty() || locations.len() > 255) {
        return Err("Multisig signing needs 1 to 255 signer vault entries".into());
    }
    let sender = descriptor
        .multisig_address()
        .map_err(|error| error.to_string())?;
    let plan = prepare_multisig_transfer(&MultisigTransferRequest {
        node_url: &args.node_url,
        network: descriptor.network().into(),
        policy,
        receiver: &args.receiver,
        amount_shannons: args.amount_shannons,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
    })
    .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "network": descriptor.network(),
            "sender": sender,
            "receiver": args.receiver,
            "amount_shannons": args.amount_shannons,
            "fee_shannons": plan.fee_shannons,
            "indexer_tip_before_build": plan.indexer_tip_before_build,
            "unsigned_transaction": plan.transaction(),
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, "multisig transfer")?;
    let mut secrets = Vec::with_capacity(locations.len());
    for location in &locations {
        let password = Zeroizing::new(
            rpassword::prompt_password(format!(
                "Vault password for {}: ",
                location.vault.display()
            ))
            .map_err(|error| format!("Could not read vault password: {error}"))?,
        );
        secrets.push(unlock_neuron_secret(&location.vault, &password)?);
    }
    let signers = secrets
        .iter()
        .zip(&locations)
        .map(|(secret, location)| match secret {
            NeuronSecret::Mnemonic(phrase) => MultisigSigner::Mnemonic {
                phrase,
                branch: location.branch,
                index: location.index,
            },
            NeuronSecret::Master(master) => MultisigSigner::MasterKey {
                master,
                branch: location.branch,
                index: location.index,
            },
        })
        .collect::<Vec<_>>();
    let signed = sign_prepared_multisig_transfer(plan, policy, &signers, &args.node_url)
        .map_err(|error| error.to_string())?;
    drop(signers);
    drop(secrets);
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| format!("Multisig transaction failed script validation: {error}"))?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "fee_shannons": signed.fee_shannons,
            "script_cycles": cycles.cycles.value(),
            "signed_transaction": signed.transaction,
            "broadcast": false,
            "submit_after_validation": action == TransferAction::Send,
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Send {
        submit_validated_transaction(&node, signed.transaction, cycles.cycles.value())?;
    }
    Ok(())
}

fn run_offline_plan(args: OfflinePlanArgs) -> Result<(), String> {
    let descriptor = load_descriptor(&args.descriptor)?;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Offline plain signing is limited to testnet".into());
    }
    let sender = descriptor_address(&descriptor, args.sender_branch, args.sender_index)?;
    let excluded = CellProtection::open_local()?.excluded_outpoints("testnet")?;
    let selected = parse_selected_cells(&args.selected_cells)?;
    let prepared = if args.all {
        prepare_send_all_selected(
            &SendAllRequest {
                node_url: &args.node_url,
                network: NetworkType::Testnet,
                sender: &sender,
                receiver: &args.receiver,
                fee_rate: args.fee_rate,
                max_fee_shannons: args.max_fee_shannons,
                max_cells: args.max_cells,
            },
            &excluded,
            &selected,
        )
    } else {
        prepare_transfer_selected(
            &TransferRequest {
                node_url: &args.node_url,
                network: NetworkType::Testnet,
                sender: &sender,
                receiver: &args.receiver,
                amount_shannons: args.amount_shannons.expect("amount or --all required"),
                fee_rate: args.fee_rate,
                max_fee_shannons: args.max_fee_shannons,
            },
            &excluded,
            &selected,
        )
    }
    .map_err(|error| error.to_string())?;
    let amount_shannons = prepared
        .transaction()
        .inner
        .outputs
        .first()
        .ok_or("Prepared transfer has no output")?
        .capacity
        .value();
    let package = create_offline_plain_package(
        &prepared,
        descriptor.network(),
        &sender,
        &args.receiver,
        args.sender_branch.into(),
        args.sender_index,
        amount_shannons,
        &args.node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json_exclusive(&args.output, &package)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": args.output,
            "review": review,
            "signed": false,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_offline_sign(vault: &Path, package_path: &Path, output: &Path) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to review an offline signature".into());
    }
    let package: OfflinePlainTransferPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "unsigned_transaction": package.transaction,
            "node_access": false,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SIGN after reviewing the full offline transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read signing confirmation: {error}"))?;
    if confirmation.trim_end() != "SIGN" {
        return Err("Offline signing cancelled".into());
    }
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(vault, &password)?;
    drop(password);
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => package.sign_with_mnemonic(&phrase),
        NeuronSecret::Master(master) => package.sign_with_master(&master),
    }
    .map_err(|error| error.to_string())?;
    signed.review().map_err(|error| error.to_string())?;
    write_json_exclusive(output, &signed)?;
    println!("Signed package created: {}", output.display());
    println!("Transaction hash: {:#x}", signed.signed_transaction.hash);
    Ok(())
}

fn run_offline_submit(signed_path: &Path, node_url: &str) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to submit an offline signature".into());
    }
    let signed: OfflineSignedPlainTransfer = read_bounded_json(signed_path)?;
    let review = signed.review().map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "signed_transaction": signed.signed_transaction,
            "submit_after_confirmation": true,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SEND after reviewing the full signed transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read submission confirmation: {error}"))?;
    if confirmation.trim_end() != "SEND" {
        return Err("Offline submission cancelled".into());
    }
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node =
        ckb_sdk::rpc::CkbRpcClient::new_with_timeout(node_url, std::time::Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.signed_transaction.inner.clone())
        .map_err(|error| format!("Offline-signed transaction failed script validation: {error}"))?;
    submit_validated_transaction(&node, signed.signed_transaction, cycles.cycles.value())
}

fn run_offline_token_plan(args: OfflineTokenPlanArgs) -> Result<(), String> {
    let descriptor = load_descriptor(&args.descriptor)?;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Offline token signing is limited to testnet".into());
    }
    let sender = descriptor_address(&descriptor, args.sender_branch, args.sender_index)?;
    let amount = parse_token_amount(&args.amount).map_err(|error| error.to_string())?;
    let standard: OfflineTokenStandard = args.standard.into();
    let request = XudtTransferRequest {
        node_url: &args.node_url,
        network: NetworkType::Testnet,
        sender: &sender,
        receiver: &args.receiver,
        type_args: &args.type_args,
        amount,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
        max_cells: args.max_cells,
    };
    let prepared = match standard {
        OfflineTokenStandard::Sudt => prepare_basic_sudt_transfer(&request),
        OfflineTokenStandard::Xudt => prepare_basic_xudt_transfer(&request),
    }
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?.ensure_unprotected("testnet", &prepared.transaction())?;
    let package = create_offline_token_package(
        &prepared,
        standard,
        descriptor.network(),
        &args.type_args,
        &sender,
        &args.receiver,
        args.sender_branch.into(),
        args.sender_index,
        amount,
        args.fee_rate,
        &args.node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json_exclusive(&args.output, &package)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": args.output,
            "review": review,
            "signed": false,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_offline_token_sign(vault: &Path, package_path: &Path, output: &Path) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to review an offline signature".into());
    }
    let package: OfflineTokenTransferPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "unsigned_transaction": package.transaction,
            "node_access": false,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SIGN after reviewing the full offline token transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read signing confirmation: {error}"))?;
    if confirmation.trim_end() != "SIGN" {
        return Err("Offline token signing cancelled".into());
    }
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(vault, &password)?;
    drop(password);
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => package.sign_with_mnemonic(&phrase),
        NeuronSecret::Master(master) => package.sign_with_master(&master),
    }
    .map_err(|error| error.to_string())?;
    signed.review().map_err(|error| error.to_string())?;
    write_json_exclusive(output, &signed)?;
    println!("Signed token package created: {}", output.display());
    println!("Transaction hash: {:#x}", signed.signed_transaction.hash);
    Ok(())
}

fn run_offline_token_submit(signed_path: &Path, node_url: &str) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to submit an offline signature".into());
    }
    let signed: OfflineSignedTokenTransfer = read_bounded_json(signed_path)?;
    let review = signed.review().map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "signed_transaction": signed.signed_transaction,
            "submit_after_confirmation": true,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SEND after reviewing the full signed token transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read submission confirmation: {error}"))?;
    if confirmation.trim_end() != "SEND" {
        return Err("Offline token submission cancelled".into());
    }
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node =
        ckb_sdk::rpc::CkbRpcClient::new_with_timeout(node_url, std::time::Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.signed_transaction.inner.clone())
        .map_err(|error| {
            format!("Offline-signed token transaction failed script validation: {error}")
        })?;
    submit_validated_transaction(&node, signed.signed_transaction, cycles.cycles.value())
}

fn run_offline_multisig_plan(args: OfflineMultisigPlanArgs) -> Result<(), String> {
    let descriptor = load_descriptor(&args.transfer.descriptor)?;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Offline multisig signing is limited to testnet".into());
    }
    let policy = descriptor
        .multisig_policy()
        .map_err(|error| error.to_string())?;
    let prepared = prepare_multisig_transfer(&MultisigTransferRequest {
        node_url: &args.transfer.node_url,
        network: NetworkType::Testnet,
        policy,
        receiver: &args.transfer.receiver,
        amount_shannons: args.transfer.amount_shannons,
        fee_rate: args.transfer.fee_rate,
        max_fee_shannons: args.transfer.max_fee_shannons,
    })
    .map_err(|error| error.to_string())?;
    let package = create_offline_multisig_package(
        &prepared,
        descriptor.network(),
        policy,
        &args.transfer.receiver,
        args.transfer.amount_shannons,
        &args.transfer.node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json_exclusive(&args.output, &package)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": args.output,
            "review": review,
            "node_access": true,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_offline_multisig_sign(
    package_path: &Path,
    output: &Path,
    signer_spec: &str,
) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to review an offline signature".into());
    }
    let package: OfflineMultisigPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    let location = parse_signer_location(signer_spec)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "transaction": package.transaction,
            "policy": package.policy,
            "node_access": false,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SIGN after reviewing the full offline multisig transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| error.to_string())?;
    if confirmation.trim_end() != "SIGN" {
        return Err("Offline multisig signing cancelled".into());
    }
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&location.vault, &password)?;
    drop(password);
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => {
            package.sign_with_mnemonic(&phrase, location.branch, location.index)
        }
        NeuronSecret::Master(master) => {
            package.sign_with_master(&master, location.branch, location.index)
        }
    }
    .map_err(|error| error.to_string())?;
    let review = signed.review().map_err(|error| error.to_string())?;
    write_json_exclusive(output, &signed)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": output,
            "review": review,
            "node_access": false,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_offline_multisig_submit(package_path: &Path, node_url: &str) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to submit an offline signature".into());
    }
    let package: OfflineMultisigPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    let signed = package
        .complete_transaction()
        .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "signed_transaction": signed,
            "submit_after_confirmation": true,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SEND after reviewing the full multisig transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| error.to_string())?;
    if confirmation.trim_end() != "SEND" {
        return Err("Offline multisig submission cancelled".into());
    }
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node =
        ckb_sdk::rpc::CkbRpcClient::new_with_timeout(node_url, std::time::Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.inner.clone())
        .map_err(|error| {
            format!("Offline multisig transaction failed script validation: {error}")
        })?;
    submit_validated_transaction(&node, signed, cycles.cycles.value())
}

fn run_offline_pq_plan(args: OfflinePqPlanArgs) -> Result<(), String> {
    let descriptor = load_descriptor(&args.descriptor)?;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Offline post-quantum signing is limited to testnet".into());
    }
    let sender = descriptor
        .post_quantum_address()
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints("testnet")?;
    let prepared = prepare_post_quantum_transfer_excluding(
        &TransferRequest {
            node_url: &args.node_url,
            network: NetworkType::Testnet,
            sender: &sender,
            receiver: &args.receiver,
            amount_shannons: args.amount_shannons,
            fee_rate: args.fee_rate,
            max_fee_shannons: args.max_fee_shannons,
        },
        &excluded,
    )
    .map_err(|error| error.to_string())?;
    let package = create_offline_post_quantum_package(
        &prepared,
        descriptor.network(),
        &sender,
        &args.receiver,
        args.amount_shannons,
        &args.node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json_exclusive(&args.output, &package)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": args.output,
            "review": review,
            "node_access": true,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

#[cfg(feature = "ledger-hid")]
fn run_ledger_plan(args: LedgerPlanArgs) -> Result<(), String> {
    let descriptor = load_descriptor(&args.descriptor)?;
    if descriptor.network() != DescriptorNetwork::Testnet {
        return Err("Ledger transaction signing is limited to testnet".into());
    }
    let sender = descriptor
        .ledger_address()
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints("testnet")?;
    let prepared = prepare_transfer_excluding(
        &TransferRequest {
            node_url: &args.node_url,
            network: NetworkType::Testnet,
            sender: &sender,
            receiver: &args.receiver,
            amount_shannons: args.amount_shannons,
            fee_rate: args.fee_rate,
            max_fee_shannons: args.max_fee_shannons,
        },
        &excluded,
    )
    .map_err(|error| error.to_string())?;
    let plain = create_offline_plain_package(
        &prepared,
        DescriptorNetwork::Testnet,
        &sender,
        &args.receiver,
        Branch::Receiving,
        0,
        args.amount_shannons,
        &args.node_url,
    )
    .map_err(|error| error.to_string())?;
    let package =
        LedgerTransferPackage::from_plain(plain, descriptor).map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json_exclusive(&args.output, &package)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": args.output,
            "review": review,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

#[cfg(feature = "ledger-hid")]
fn run_ledger_sign(package_path: &Path, output: &Path) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required for Ledger transaction signing".into());
    }
    let package: LedgerTransferPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    if review.signed {
        return Err("Ledger package is already signed".into());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "package": package,
            "node_access": false,
        }))
        .map_err(|error| error.to_string())?
    );
    confirm_dao_action(TransferAction::Sign, "Ledger transfer")?;
    let mut client = LedgerClient::new(HidTransport::open_first()?);
    let signed = package
        .sign_with_device(&mut client)
        .map_err(|error| error.to_string())?;
    let review = signed.review().map_err(|error| error.to_string())?;
    write_json_exclusive(output, &signed)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": output,
            "review": review,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

#[cfg(feature = "ledger-hid")]
fn run_ledger_submit(package_path: &Path, node_url: &str) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required for Ledger transaction submission".into());
    }
    let package: LedgerTransferPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    let signed = package
        .signed_transaction()
        .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "signed_transaction": signed,
            "submit_after_confirmation": true,
        }))
        .map_err(|error| error.to_string())?
    );
    confirm_dao_action(TransferAction::Send, "Ledger transfer")?;
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node =
        ckb_sdk::rpc::CkbRpcClient::new_with_timeout(node_url, std::time::Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.inner.clone())
        .map_err(|error| format!("Ledger-signed transaction failed script validation: {error}"))?;
    submit_validated_transaction(&node, signed, cycles.cycles.value())
}

fn run_offline_pq_sign(vault: &Path, package_path: &Path, output: &Path) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to review an offline signature".into());
    }
    let package: OfflinePostQuantumPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "transaction": package.transaction,
            "node_access": false,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SIGN after reviewing the full offline post-quantum transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| error.to_string())?;
    if confirmation.trim_end() != "SIGN" {
        return Err("Offline post-quantum signing cancelled".into());
    }
    let key = unlock_post_quantum_vault(vault)?;
    let signed = package.sign(&key).map_err(|error| error.to_string())?;
    let review = signed.review().map_err(|error| error.to_string())?;
    write_json_exclusive(output, &signed)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "output": output,
            "review": review,
            "node_access": false,
            "broadcast": false,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_offline_pq_submit(package_path: &Path, node_url: &str) -> Result<(), String> {
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err("An interactive terminal is required to submit an offline signature".into());
    }
    let package: OfflinePostQuantumPackage = read_bounded_json(package_path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    let signed = package
        .signed_transaction()
        .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "review": review,
            "signed_transaction": signed,
            "submit_after_confirmation": true,
        }))
        .map_err(|error| error.to_string())?
    );
    print!("Type SEND after reviewing the full post-quantum transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| error.to_string())?;
    if confirmation.trim_end() != "SEND" {
        return Err("Offline post-quantum submission cancelled".into());
    }
    IndexerAddressSource::connect(node_url, NetworkType::Testnet, 10)
        .map_err(|error| error.to_string())?;
    let node =
        ckb_sdk::rpc::CkbRpcClient::new_with_timeout(node_url, std::time::Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.inner.clone())
        .map_err(|error| {
            format!("Offline post-quantum transaction failed script validation: {error}")
        })?;
    submit_validated_transaction(&node, signed, cycles.cycles.value())
}

fn read_bounded_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err("Package must be a regular JSON file of at most 4 MiB".into());
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > LIMIT {
        return Err("Package exceeds the 4 MiB limit".into());
    }
    serde_json::from_slice(&bytes).map_err(|error| format!("Invalid package JSON: {error}"))
}

fn write_json_exclusive<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    if bytes.len() > 4 * 1024 * 1024 {
        return Err("Package exceeds the 4 MiB limit".into());
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path).map_err(|error| error.to_string())?;
    file.write_all(&bytes).map_err(|error| error.to_string())?;
    file.sync_all().map_err(|error| error.to_string())?;
    Ok(())
}

fn confirm_dao_action(action: TransferAction, name: &str) -> Result<(), String> {
    let word = if action == TransferAction::Send {
        "SEND"
    } else {
        "SIGN"
    };
    print!("Type {word} after reviewing the full {name} transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read signing confirmation: {error}"))?;
    if confirmation.trim_end() != word {
        return Err(format!("{name} signing cancelled"));
    }
    Ok(())
}

fn submit_validated_transaction(
    node: &ckb_sdk::rpc::CkbRpcClient,
    transaction: JsonTransactionView,
    cycles: u64,
) -> Result<(), String> {
    CellProtection::open_local()?.ensure_unprotected("testnet", &transaction)?;
    let expected_hash = transaction.hash.clone();
    let journal = Journal::open_local()?;
    journal.record_submission("testnet", expected_hash.clone())?;
    println!("Script cycles: {cycles}");
    println!("Expected transaction hash: {expected_hash:#x}");
    println!("Transaction journal: {}", journal.root().display());
    println!("Submitting to the selected testnet node...");
    let returned_hash = node
        .send_transaction(transaction.inner, None)
        .map_err(|error| {
            format!("Submission result is uncertain for {expected_hash:#x}: {error}")
        })?;
    if returned_hash != expected_hash {
        return Err(format!(
            "Node returned a different hash after submission; check {expected_hash:#x} and {returned_hash:#x} on the selected node"
        ));
    }
    journal.update_submission(&expected_hash, Submission::Accepted)?;
    println!("Submitted transaction: {returned_hash:#x}");
    Ok(())
}

fn run_token_issue(
    args: TokenIssueArgs,
    action: TransferAction,
    standard: TokenStandard,
) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err(format!(
            "{} issuance signing is limited to testnet until security review",
            standard.label()
        ));
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err(format!(
            "An interactive terminal is required to review {} issuance",
            standard.label()
        ));
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let account = secret.account()?;
    let sender = account
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let request = XudtIssueRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        receiver: &args.receiver,
        amount: args.amount,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
    };
    let (prepared, type_script) = match standard {
        TokenStandard::Sudt => prepare_basic_sudt_issue(&request),
        TokenStandard::Xudt => prepare_basic_xudt_issue(&request),
    }
    .map_err(|error| error.to_string())?;
    let type_script: ckb_jsonrpc_types::Script = type_script.into();
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": standard.action("issue_basic"),
            "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
            "sender": sender,
            "receiver": args.receiver,
            "amount": args.amount.to_string(),
            "type_script": type_script,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "extensions": false,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, &format!("{} issuance", standard.label()))?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_transfer(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_transfer_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| {
            format!(
                "Signed {} issuance failed script validation: {error}",
                standard.label()
            )
        })?;
    if action == TransferAction::Send {
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_acp_token_withdraw(
    args: AcpSudtWithdrawArgs,
    action: TransferAction,
    standard: TokenStandard,
) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err(format!(
            "ACP {} withdrawal signing is limited to testnet until security review",
            standard.label()
        ));
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err(format!(
            "An interactive terminal is required to review an ACP {} withdrawal",
            standard.label()
        ));
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let owner = secret
        .account()?
        .address(args.owner_branch.into(), args.owner_index, network)
        .map_err(|error| error.to_string())?;
    let acp = acp_address_for_standard(&owner).map_err(|error| error.to_string())?;
    let request = AcpSudtWithdrawRequest {
        node_url: &args.node_url,
        network,
        owner: &owner,
        type_args: &args.type_args,
        amount: args.amount,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
        max_cells: args.max_cells,
    };
    let prepared = match standard {
        TokenStandard::Sudt => prepare_acp_sudt_withdrawal(&request),
        TokenStandard::Xudt => prepare_acp_xudt_withdrawal(&request),
    }
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?
        .ensure_unprotected(network_name(args.network), &prepared.transaction())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": format!("acp_withdraw_{}", standard.label().to_lowercase()),
            "network": network_name(args.network),
            "owner": owner,
            "acp_address": acp,
            "type_args": args.type_args,
            "amount": args.amount.map(|value| value.to_string()),
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, &format!("ACP {} withdrawal", standard.label()))?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_acp_withdrawal(
            prepared,
            &phrase,
            args.owner_branch.into(),
            args.owner_index,
            network,
            &owner,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_acp_withdrawal_from_master(
            prepared,
            &master,
            args.owner_branch.into(),
            args.owner_index,
            network,
            &owner,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| {
            format!(
                "Signed ACP {} withdrawal failed script validation: {error}",
                standard.label()
            )
        })?;
    if action == TransferAction::Send {
        CellProtection::open_local()?
            .ensure_unprotected(network_name(args.network), &signed.transaction)?;
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_acp_token_deposit(
    args: TokenTransferArgs,
    action: TransferAction,
    standard: TokenStandard,
) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err(format!(
            "ACP {} deposit signing is limited to testnet until security review",
            standard.label()
        ));
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err(format!(
            "An interactive terminal is required to review an ACP {} deposit",
            standard.label()
        ));
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let sender = secret
        .account()?
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let acp = acp_address_for_standard(&args.receiver).map_err(|error| error.to_string())?;
    let request = AcpSudtDepositRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        recipient: &args.receiver,
        type_args: &args.type_args,
        amount: args.amount,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
        max_cells: args.max_cells,
    };
    let prepared = match standard {
        TokenStandard::Sudt => prepare_acp_sudt_deposit(&request),
        TokenStandard::Xudt => prepare_acp_xudt_deposit(&request),
    }
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?
        .ensure_unprotected(network_name(args.network), &prepared.transaction())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": format!("acp_deposit_{}", standard.label().to_lowercase()),
            "network": network_name(args.network),
            "sender": sender,
            "recipient": args.receiver,
            "receiver": acp,
            "type_args": args.type_args,
            "amount": args.amount.to_string(),
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, &format!("ACP {} deposit", standard.label()))?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_acp_deposit(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_acp_deposit_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| {
            format!(
                "Signed ACP {} deposit failed script validation: {error}",
                standard.label()
            )
        })?;
    if action == TransferAction::Send {
        CellProtection::open_local()?
            .ensure_unprotected(network_name(args.network), &signed.transaction)?;
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_cheque_withdraw(args: ChequeWithdrawArgs, action: TransferAction) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err(
            "sUDT Cheque withdrawal signing is limited to testnet until security review".into(),
        );
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err(
            "An interactive terminal is required to review an sUDT Cheque withdrawal".into(),
        );
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let sender = secret
        .account()?
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let cheque = cheque_address(&sender, &args.receiver).map_err(|error| error.to_string())?;
    let prepared = prepare_basic_sudt_cheque_withdrawal(&ChequeWithdrawRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        receiver: &args.receiver,
        type_args: &args.type_args,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
        max_cells: args.max_cells,
    })
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?
        .ensure_unprotected(network_name(args.network), &prepared.transaction())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": "cheque_withdraw_sudt",
            "network": network_name(args.network),
            "sender": sender,
            "receiver": args.receiver,
            "cheque_address": cheque,
            "type_args": args.type_args,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, "sUDT Cheque withdrawal")?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_cheque_withdrawal(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_cheque_withdrawal_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| {
            format!("Signed sUDT Cheque withdrawal failed script validation: {error}")
        })?;
    if action == TransferAction::Send {
        CellProtection::open_local()?
            .ensure_unprotected(network_name(args.network), &signed.transaction)?;
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_cheque_claim(args: ChequeClaimArgs, action: TransferAction) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err("sUDT Cheque claim signing is limited to testnet until security review".into());
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err("An interactive terminal is required to review an sUDT Cheque claim".into());
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let receiver = secret
        .account()?
        .address(args.receiver_branch.into(), args.receiver_index, network)
        .map_err(|error| error.to_string())?;
    let cheque = cheque_address(&args.sender, &receiver).map_err(|error| error.to_string())?;
    let prepared = prepare_basic_sudt_cheque_claim(&ChequeClaimRequest {
        node_url: &args.node_url,
        network,
        sender: &args.sender,
        receiver: &receiver,
        type_args: &args.type_args,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
        max_cells: args.max_cells,
    })
    .map_err(|error| error.to_string())?;
    let standard_lock: ckb_jsonrpc_types::Script = ckb_types::packed::Script::from(
        &Address::from_str(&receiver).expect("derived receiver address is valid"),
    )
    .into();
    let token_receiver = if prepared.transaction().inner.outputs[0].lock == standard_lock {
        receiver.clone()
    } else {
        acp_address_for_standard(&receiver).map_err(|error| error.to_string())?
    };
    CellProtection::open_local()?
        .ensure_unprotected(network_name(args.network), &prepared.transaction())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": "cheque_claim_sudt",
            "network": network_name(args.network),
            "sender": args.sender,
            "receiver": receiver,
            "cheque_address": cheque,
            "token_receiver": token_receiver,
            "type_args": args.type_args,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, "sUDT Cheque claim")?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_cheque_claim(
            prepared,
            &phrase,
            args.receiver_branch.into(),
            args.receiver_index,
            network,
            &receiver,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_cheque_claim_from_master(
            prepared,
            &master,
            args.receiver_branch.into(),
            args.receiver_index,
            network,
            &receiver,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| format!("Signed sUDT Cheque claim failed script validation: {error}"))?;
    if action == TransferAction::Send {
        CellProtection::open_local()?
            .ensure_unprotected(network_name(args.network), &signed.transaction)?;
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_token_transfer(
    args: TokenTransferArgs,
    action: TransferAction,
    standard: TokenStandard,
    mode: TokenReceiverMode,
) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err(format!(
            "{} transfer signing is limited to testnet until security review",
            standard.label()
        ));
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err(format!(
            "An interactive terminal is required to review a {} transfer",
            standard.label()
        ));
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let account = secret.account()?;
    let sender = account
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let receiver = match mode {
        TokenReceiverMode::Standard => args.receiver.clone(),
        TokenReceiverMode::Cheque => {
            cheque_address(&sender, &args.receiver).map_err(|error| error.to_string())?
        }
        TokenReceiverMode::Acp => {
            acp_address_for_standard(&args.receiver).map_err(|error| error.to_string())?
        }
    };
    let request = XudtTransferRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        receiver: &receiver,
        type_args: &args.type_args,
        amount: args.amount,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
        max_cells: args.max_cells,
    };
    let prepared = match (standard, mode) {
        (TokenStandard::Sudt, TokenReceiverMode::Cheque) => {
            prepare_basic_sudt_cheque_issue(&request, &args.receiver)
        }
        (TokenStandard::Sudt, TokenReceiverMode::Acp) => {
            prepare_basic_sudt_acp_create(&request, &args.receiver)
        }
        (TokenStandard::Xudt, TokenReceiverMode::Acp) => {
            prepare_basic_xudt_acp_create(&request, &args.receiver)
        }
        (TokenStandard::Sudt, TokenReceiverMode::Standard) => prepare_basic_sudt_transfer(&request),
        (TokenStandard::Xudt, TokenReceiverMode::Standard) => prepare_basic_xudt_transfer(&request),
        (TokenStandard::Xudt, TokenReceiverMode::Cheque) => {
            unreachable!("only sUDT Cheque commands use this mode")
        }
    }
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?
        .ensure_unprotected(network_name(args.network), &prepared.transaction())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": match mode {
                TokenReceiverMode::Standard => standard.action("transfer_basic"),
                TokenReceiverMode::Cheque => "cheque_issue_sudt".to_owned(),
                TokenReceiverMode::Acp => format!("acp_{}_create", standard.label().to_ascii_lowercase()),
            },
            "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
            "sender": sender,
            "receiver": receiver,
            "cheque_recipient": if mode == TokenReceiverMode::Cheque { Some(&args.receiver) } else { None },
            "standard_recipient": if mode == TokenReceiverMode::Standard { None } else { Some(&args.receiver) },
            "amount": args.amount.to_string(),
            "type_args": args.type_args,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(
        action,
        match mode {
            TokenReceiverMode::Standard => "token transfer",
            TokenReceiverMode::Cheque => "sUDT Cheque issue",
            TokenReceiverMode::Acp => "ACP token cell creation",
        },
    )?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_transfer(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_transfer_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| {
            format!(
                "Signed {} transfer failed script validation: {error}",
                standard.label()
            )
        })?;
    if action == TransferAction::Send {
        CellProtection::open_local()?
            .ensure_unprotected(network_name(args.network), &signed.transaction)?;
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_dao_deposit(args: DaoDepositArgs, action: TransferAction) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err("DAO deposit signing is limited to testnet until security review".into());
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err("An interactive terminal is required to review and sign a DAO deposit".into());
    }
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let account = secret.account()?;
    let sender = account
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let prepared = prepare_dao_deposit(&DaoDepositRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        amount_shannons: args.amount_shannons,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
    })
    .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": "dao_deposit",
            "node_url": args.node_url,
            "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
            "sender": sender,
            "sender_index": args.sender_index,
            "sender_branch": match args.sender_branch { BranchArg::Receiving => "receiving", BranchArg::Change => "change" },
            "amount_shannons": args.amount_shannons,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, "DAO deposit")?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_dao_deposit(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_dao_deposit_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| format!("Signed DAO deposit failed script validation: {error}"))?;
    if action == TransferAction::Send {
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_dao_prepare(args: DaoPrepareArgs, action: TransferAction) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err("DAO withdrawal signing is limited to testnet until security review".into());
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err(
            "An interactive terminal is required to review and sign a DAO withdrawal".into(),
        );
    }
    let deposit_out_point = parse_out_point(&args.deposit_tx_hash, args.deposit_index)?;
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let account = secret.account()?;
    let sender = account
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let prepared = prepare_dao_withdrawal(&DaoPrepareRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        deposit_out_point,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
    })
    .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": "dao_prepare_withdrawal",
            "node_url": args.node_url,
            "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
            "sender": sender,
            "deposit_tx_hash": args.deposit_tx_hash,
            "deposit_index": args.deposit_index,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    confirm_dao_action(action, "DAO withdrawal")?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_dao_withdrawal(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_dao_withdrawal_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| format!("Signed DAO withdrawal failed script validation: {error}"))?;
    if action == TransferAction::Send {
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn parse_out_point(tx_hash: &str, index: u32) -> Result<OutPoint, String> {
    let bytes = hex::decode(tx_hash.strip_prefix("0x").unwrap_or(tx_hash))
        .map_err(|_| "Transaction hash must be 32 bytes of hexadecimal".to_string())?;
    let hash = Byte32::from_slice(&bytes)
        .map_err(|_| "Transaction hash must be 32 bytes of hexadecimal".to_string())?;
    Ok(OutPoint::new_builder().tx_hash(hash).index(index).build())
}

fn run_dao_claim(args: DaoClaimArgs, action: TransferAction) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err("DAO claim signing is limited to testnet until security review".into());
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err("An interactive terminal is required to review and sign a DAO claim".into());
    }
    let prepared_out_point = parse_out_point(&args.prepared_tx_hash, args.prepared_index)?;
    let network = args.network.into();
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let account = secret.account()?;
    let sender = account
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let prepared = prepare_dao_claim(&DaoClaimRequest {
        node_url: &args.node_url,
        network,
        sender: &sender,
        prepared_out_point,
        fee_rate: args.fee_rate,
        max_fee_shannons: args.max_fee_shannons,
    })
    .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let current_epoch = EpochNumberWithFraction::from_full_value(
        node.get_tip_header()
            .map_err(|error| error.to_string())?
            .inner
            .epoch
            .value(),
    );
    let unlock_epoch = EpochNumberWithFraction::from_full_value(prepared.unlock_epoch_full_value);
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "action": "dao_claim",
            "node_url": args.node_url,
            "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
            "sender": sender,
            "prepared_tx_hash": args.prepared_tx_hash,
            "prepared_index": args.prepared_index,
            "maximum_withdraw_shannons": prepared.maximum_withdraw_shannons,
            "fee_shannons": prepared.fee_shannons,
            "unlock_epoch_full_value": prepared.unlock_epoch_full_value,
            "unlock_epoch_number": unlock_epoch.number(),
            "unlock_epoch_index": unlock_epoch.index(),
            "unlock_epoch_length": unlock_epoch.length(),
            "current_epoch_full_value": current_epoch.full_value(),
            "current_epoch_number": current_epoch.number(),
            "current_epoch_index": current_epoch.index(),
            "current_epoch_length": current_epoch.length(),
            "mature": current_epoch >= unlock_epoch,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    if current_epoch < unlock_epoch {
        return Err("DAO claim is not mature at the selected node tip".into());
    }
    confirm_dao_action(action, "DAO claim")?;
    let signed = match secret {
        NeuronSecret::Mnemonic(phrase) => sign_prepared_dao_claim(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        NeuronSecret::Master(master) => sign_prepared_dao_claim_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| format!("Signed DAO claim failed script validation: {error}"))?;
    if action == TransferAction::Send {
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn run_transfer(
    args: TransferArgs,
    action: TransferAction,
    kind: PlainTransferKind,
) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err(
            "Signing is limited to testnet until the wallet security review is complete".into(),
        );
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err("An interactive terminal is required to review and sign a transfer".into());
    }
    let network = args.network.into();
    if matches!(
        kind,
        PlainTransferKind::AcpCreation | PlainTransferKind::AcpDeposit
    ) && (args.all || args.multisig_descriptor.is_some())
    {
        return Err(
            "ACP creation and deposits require an exact amount and no multisig policy".into(),
        );
    }
    if kind == PlainTransferKind::AcpWithdrawal
        && (!args.all || args.multisig_descriptor.is_some() || !args.selected_cells.is_empty())
    {
        return Err(
            "ACP withdrawal requires --all, a standard receiver, and no manual cell selection"
                .into(),
        );
    }
    if kind == PlainTransferKind::AcpDeposit && !args.selected_cells.is_empty() {
        return Err("Manual plain cell selection is not yet available for ACP deposits".into());
    }
    let multisig_policy = if let Some(path) = &args.multisig_descriptor {
        if args.all {
            return Err("Multisig funding needs an exact amount, not --all".into());
        }
        let descriptor = load_descriptor(path)?;
        if descriptor.network() != DescriptorNetwork::from(args.network)
            || descriptor
                .multisig_address()
                .map_err(|error| error.to_string())?
                != args.receiver
        {
            return Err("Multisig receiver does not match the supplied public policy".into());
        }
        Some(
            descriptor
                .multisig_policy()
                .map_err(|error| error.to_string())?
                .clone(),
        )
    } else {
        None
    };
    IndexerAddressSource::connect(&args.node_url, network, 10)
        .map_err(|error| error.to_string())?;
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_neuron_secret(&args.path, &password)?;
    drop(password);
    let account = secret.account()?;
    let sender = account
        .address(args.sender_branch.into(), args.sender_index, network)
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints(network_name(args.network))?;
    let selected = parse_selected_cells(&args.selected_cells)?;
    let prepared = if args.all {
        let request = SendAllRequest {
            node_url: &args.node_url,
            network,
            sender: &sender,
            receiver: &args.receiver,
            fee_rate: args.fee_rate,
            max_fee_shannons: args.max_fee_shannons,
            max_cells: args.max_cells,
        };
        if kind == PlainTransferKind::AcpWithdrawal {
            prepare_acp_withdrawal(&request, &excluded)
        } else {
            prepare_send_all_selected(&request, &excluded, &selected)
        }
    } else {
        let request = TransferRequest {
            node_url: &args.node_url,
            network,
            sender: &sender,
            receiver: &args.receiver,
            amount_shannons: args
                .amount_shannons
                .expect("clap requires an amount or --all"),
            fee_rate: args.fee_rate,
            max_fee_shannons: args.max_fee_shannons,
        };
        if kind == PlainTransferKind::AcpCreation {
            prepare_acp_creation_selected(&request, &excluded, &selected)
        } else if kind == PlainTransferKind::AcpDeposit {
            prepare_acp_deposit(&request, &excluded)
        } else if let Some(policy) = &multisig_policy {
            if !selected.is_empty() {
                return Err("Manual cell selection is unavailable for multisig funding".into());
            }
            prepare_multisig_funding(&request, policy)
        } else {
            prepare_transfer_selected(&request, &excluded, &selected)
        }
    }
    .map_err(|error| error.to_string())?;
    CellProtection::open_local()?
        .ensure_unprotected(network_name(args.network), &prepared.transaction())?;
    let transaction = prepared.transaction();
    let amount_shannons = if kind == PlainTransferKind::AcpDeposit {
        args.amount_shannons
            .expect("ACP deposit requires an amount")
    } else {
        transaction.inner.outputs[0].capacity.value()
    };
    let review = serde_json::json!({
        "node_url": args.node_url,
        "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
        "sender": sender,
        "sender_index": args.sender_index,
        "sender_branch": match args.sender_branch { BranchArg::Receiving => "receiving", BranchArg::Change => "change" },
        "receiver": args.receiver,
        "multisig_policy_supplied": multisig_policy.is_some(),
        "acp_creation": kind == PlainTransferKind::AcpCreation,
        "acp_deposit": kind == PlainTransferKind::AcpDeposit,
        "acp_withdrawal": kind == PlainTransferKind::AcpWithdrawal,
        "acp_source_address": if kind == PlainTransferKind::AcpWithdrawal { Some(acp_address_for_standard(&sender).map_err(|error| error.to_string())?) } else { None },
        "amount_shannons": amount_shannons,
        "send_all": args.all,
        "fee_shannons": prepared.fee_shannons,
        "indexer_tip_before_build": prepared.indexer_tip_before_build,
        "signed": false,
        "broadcast": false,
        "submit_after_confirmation": action == TransferAction::Send,
        "transaction": transaction,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&review).map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    let confirmation_word = if action == TransferAction::Send {
        "SEND"
    } else {
        "SIGN"
    };
    print!("Type {confirmation_word} after reviewing the full transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read signing confirmation: {error}"))?;
    if confirmation.trim_end() != confirmation_word {
        return Err("Transfer cancelled".into());
    }
    let signed = match (secret, kind) {
        (NeuronSecret::Mnemonic(phrase), PlainTransferKind::AcpDeposit) => {
            sign_prepared_acp_deposit(
                prepared,
                &phrase,
                args.sender_branch.into(),
                args.sender_index,
                network,
                &sender,
                &args.node_url,
            )
        }
        (NeuronSecret::Master(master), PlainTransferKind::AcpDeposit) => {
            sign_prepared_acp_deposit_from_master(
                prepared,
                &master,
                args.sender_branch.into(),
                args.sender_index,
                network,
                &sender,
                &args.node_url,
            )
        }
        (NeuronSecret::Mnemonic(phrase), PlainTransferKind::AcpWithdrawal) => {
            sign_prepared_acp_withdrawal(
                prepared,
                &phrase,
                args.sender_branch.into(),
                args.sender_index,
                network,
                &sender,
                &args.node_url,
            )
        }
        (NeuronSecret::Master(master), PlainTransferKind::AcpWithdrawal) => {
            sign_prepared_acp_withdrawal_from_master(
                prepared,
                &master,
                args.sender_branch.into(),
                args.sender_index,
                network,
                &sender,
                &args.node_url,
            )
        }
        (NeuronSecret::Mnemonic(phrase), _) => sign_prepared_transfer(
            prepared,
            &phrase,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
        (NeuronSecret::Master(master), _) => sign_prepared_transfer_from_master(
            prepared,
            &master,
            args.sender_branch.into(),
            args.sender_index,
            network,
            &sender,
            &args.node_url,
        ),
    }
    .map_err(|error| error.to_string())?;
    if action == TransferAction::Send {
        CellProtection::open_local()?
            .ensure_unprotected(network_name(args.network), &signed.transaction)?;
        let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
            &args.node_url,
            std::time::Duration::from_secs(15),
        )
        .map_err(|error| error.to_string())?;
        let cycles = node
            .estimate_cycles(signed.transaction.inner.clone())
            .map_err(|error| format!("Signed transaction failed script validation: {error}"))?;
        submit_validated_transaction(&node, signed.transaction, cycles.cycles.value())?;
    } else {
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "signed": true,
                "broadcast": false,
                "fee_shannons": signed.fee_shannons,
                "transaction": signed.transaction,
            }))
            .map_err(|error| error.to_string())?
        );
    }
    Ok(())
}

fn run_post_quantum_transfer(args: PqTransferArgs, action: TransferAction) -> Result<(), String> {
    if action != TransferAction::Plan && matches!(args.network, Network::Mainnet) {
        return Err("Post-quantum signing is limited to testnet until the wallet security review and mainnet acceptance".into());
    }
    if action != TransferAction::Plan
        && (!std::io::stdin().is_terminal() || !std::io::stdout().is_terminal())
    {
        return Err("An interactive terminal is required to review and sign a transfer".into());
    }
    let key = unlock_post_quantum_vault(&args.path)?;
    let sender = key
        .descriptor(args.network.into())
        .and_then(|descriptor| descriptor.post_quantum_address().map_err(Into::into))
        .map_err(|error| error.to_string())?;
    let excluded = CellProtection::open_local()?.excluded_outpoints(network_name(args.network))?;
    let prepared = prepare_post_quantum_transfer_excluding(
        &TransferRequest {
            node_url: &args.node_url,
            network: args.network.into(),
            sender: &sender,
            receiver: &args.receiver,
            amount_shannons: args.amount_shannons,
            fee_rate: args.fee_rate,
            max_fee_shannons: args.max_fee_shannons,
        },
        &excluded,
    )
    .map_err(|error| error.to_string())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "node_url": args.node_url,
            "network": match args.network { Network::Mainnet => "mainnet", Network::Testnet => "testnet" },
            "sender": sender,
            "receiver": args.receiver,
            "amount_shannons": args.amount_shannons,
            "fee_shannons": prepared.fee_shannons,
            "indexer_tip_before_build": prepared.indexer_tip_before_build,
            "signed": false,
            "broadcast": false,
            "submit_after_confirmation": action == TransferAction::Send,
            "transaction": prepared.transaction(),
        }))
        .map_err(|error| error.to_string())?
    );
    if action == TransferAction::Plan {
        return Ok(());
    }
    let confirmation_word = if action == TransferAction::Send {
        "SEND"
    } else {
        "SIGN"
    };
    print!("Type {confirmation_word} after reviewing the full post-quantum transaction above: ");
    std::io::stdout()
        .flush()
        .map_err(|error| error.to_string())?;
    let mut confirmation = String::new();
    std::io::stdin()
        .read_line(&mut confirmation)
        .map_err(|error| format!("Could not read signing confirmation: {error}"))?;
    if confirmation.trim_end() != confirmation_word {
        return Err("Post-quantum signing cancelled".into());
    }
    let signed = sign_prepared_post_quantum_transfer(prepared, &key, &sender, &args.node_url)
        .map_err(|error| error.to_string())?;
    let node = ckb_sdk::rpc::CkbRpcClient::new_with_timeout(
        &args.node_url,
        std::time::Duration::from_secs(30),
    )
    .map_err(|error| error.to_string())?;
    let cycles = node
        .estimate_cycles(signed.transaction.inner.clone())
        .map_err(|error| {
            format!("Signed post-quantum transaction failed script validation: {error}")
        })?;
    if action == TransferAction::Send {
        return submit_validated_transaction(&node, signed.transaction, cycles.cycles.value());
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "signed": true,
            "broadcast": false,
            "script_cycles": cycles.cycles.value(),
            "fee_shannons": signed.fee_shannons,
            "transaction": signed.transaction,
        }))
        .map_err(|error| error.to_string())?
    );
    Ok(())
}

fn prompt_new_password() -> Result<Zeroizing<String>, String> {
    let password = Zeroizing::new(
        rpassword::prompt_password("New vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    if password.chars().count() < 12 {
        return Err("Vault password must contain at least 12 characters".into());
    }
    let confirmation = Zeroizing::new(
        rpassword::prompt_password("Confirm vault password: ")
            .map_err(|error| format!("Could not read password confirmation: {error}"))?,
    );
    if password != confirmation {
        return Err("Vault passwords do not match".into());
    }
    Ok(password)
}

fn unlock_neuron_account(path: &Path) -> Result<NeuronAccount, String> {
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    unlock_neuron_secret(path, &password)?.account()
}

fn unlock_neuron_secret(path: &Path, password: &str) -> Result<NeuronSecret, String> {
    match unlock(path, password) {
        Ok(phrase) => Ok(NeuronSecret::Mnemonic(phrase)),
        Err(VaultError::InvalidFormat) => {
            let master =
                unlock_neuron_master_key(path, password).map_err(|error| error.to_string())?;
            Ok(NeuronSecret::Master(master))
        }
        Err(error) => Err(error.to_string()),
    }
}

fn parse_post_quantum_secret(text: &str) -> Result<Zeroizing<[u8; 64]>, String> {
    let mut secret = Zeroizing::new([0u8; 64]);
    hex::decode_to_slice(text.trim(), &mut secret[..])
        .map_err(|_| "Post-quantum recovery key must be exactly 128 hex characters".to_string())?;
    Ok(secret)
}

fn unlock_post_quantum_vault(path: &Path) -> Result<PostQuantumKey, String> {
    let password = Zeroizing::new(
        rpassword::prompt_password("Vault password: ")
            .map_err(|error| format!("Could not read vault password: {error}"))?,
    );
    let secret = unlock_post_quantum_key(path, &password).map_err(|error| error.to_string())?;
    drop(password);
    PostQuantumKey::from_secret_bytes(&secret).map_err(|error| error.to_string())
}

fn print_post_quantum_identity(key: &PostQuantumKey, network: Network) -> Result<(), String> {
    let descriptor = key
        .descriptor(network.into())
        .map_err(|error| error.to_string())?;
    println!(
        "Post-quantum address: {}",
        descriptor
            .post_quantum_address()
            .map_err(|error| error.to_string())?
    );
    println!(
        "Public descriptor:\n{}",
        descriptor.to_json().map_err(|error| error.to_string())?
    );
    println!(
        "Use only disposable testnet funds; the desktop migration flow and wallet security review are incomplete."
    );
    Ok(())
}

fn read_message(path: Option<&Path>) -> Result<String, String> {
    const MAX_MESSAGE_BYTES: usize = 64 * 1024;
    let message = if let Some(path) = path {
        let metadata = std::fs::metadata(path).map_err(|error| error.to_string())?;
        if metadata.len() > MAX_MESSAGE_BYTES as u64 {
            return Err("Message exceeds the 64 KiB limit".into());
        }
        std::fs::read_to_string(path).map_err(|error| error.to_string())?
    } else if std::io::stdin().is_terminal() {
        print!("Message: ");
        std::io::stdout()
            .flush()
            .map_err(|error| error.to_string())?;
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .map_err(|error| error.to_string())?;
        line.trim_end_matches(['\r', '\n']).to_owned()
    } else {
        let mut message = String::new();
        std::io::stdin()
            .take((MAX_MESSAGE_BYTES + 1) as u64)
            .read_to_string(&mut message)
            .map_err(|error| error.to_string())?;
        message
    };
    if message.len() > MAX_MESSAGE_BYTES {
        return Err("Message exceeds the 64 KiB limit".into());
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_token_amounts_are_strict_unsigned_decimals() {
        assert_eq!(parse_token_amount("0").unwrap(), 0);
        assert_eq!(parse_token_amount("150").unwrap(), 150);
        assert_eq!(
            parse_token_amount("340282366920938463463374607431768211455").unwrap(),
            u128::MAX
        );
        for invalid in ["", "040", "+1", "-1", "1.5", "1e6", "0x10", " 1"] {
            assert!(parse_token_amount(invalid).is_err(), "{invalid}");
        }
        assert!(parse_token_amount("340282366920938463463374607431768211456").is_err());
    }

    #[test]
    fn offline_token_plan_parses_both_standards_and_requires_testnet() {
        let base = [
            "neuron-cli",
            "offline-token-plan",
            "descriptor.json",
            "--node-url",
            "http://127.0.0.1:8114",
            "--standard",
            "sudt",
            "--type-args",
            &"00".repeat(32),
            "--receiver",
            "ckt1example",
            "--amount",
            "100",
            "--output",
            "token-package.json",
        ];
        assert!(Cli::try_parse_from(base).is_ok());
        let xudt = base.map(|argument| {
            if argument == "sudt" {
                "xudt".to_owned()
            } else {
                argument.to_owned()
            }
        });
        assert!(Cli::try_parse_from(xudt).is_ok());
        assert!(
            Cli::try_parse_from(base.map(|argument| {
                if argument == "sudt" {
                    "btc".to_owned()
                } else {
                    argument.to_owned()
                }
            }))
            .is_err()
        );
    }

    #[test]
    fn multisig_signer_location_parses_branch_and_index() {
        let parsed = parse_signer_location("C:/wallet:vault.json:change:3").unwrap();
        assert_eq!(parsed.vault, PathBuf::from("C:/wallet:vault.json"));
        assert_eq!(parsed.branch, Branch::Change);
        assert_eq!(parsed.index, 3);
        assert!(parse_signer_location("wallet.json:invalid:0").is_err());
        assert!(parse_signer_location("wallet.json:receiving:-1").is_err());
    }

    #[test]
    fn multisig_descriptor_address_uses_single_address_without_hd_fallback() {
        let policy = MultisigPolicy::new(
            neuron_core::MultisigVersion::Legacy,
            0,
            1,
            vec!["00112233445566778899aabbccddeeff00112233".into()],
        )
        .unwrap();
        let descriptor = AccountDescriptor::multisig(policy, DescriptorNetwork::Testnet).unwrap();
        assert_eq!(
            descriptor_address(&descriptor, BranchArg::Receiving, 0).unwrap(),
            descriptor.multisig_address().unwrap()
        );
        assert!(descriptor_address(&descriptor, BranchArg::Change, 0).is_err());
        assert!(descriptor_address(&descriptor, BranchArg::Receiving, 1).is_err());
    }

    #[test]
    fn transfer_cli_requires_exactly_one_amount_mode() {
        let base = [
            "neuron-cli",
            "wallet",
            "plan",
            "wallet.json",
            "--node-url",
            "http://127.0.0.1:8114",
            "--network",
            "testnet",
            "--receiver",
            "ckt1example",
        ];
        assert!(Cli::try_parse_from(base).is_err());
        assert!(Cli::try_parse_from(base.into_iter().chain(["--all"])).is_ok());
        assert!(
            Cli::try_parse_from(base.into_iter().chain(["--amount-shannons", "7000000000"]))
                .is_ok()
        );
        assert!(
            Cli::try_parse_from(base.into_iter().chain([
                "--all",
                "--amount-shannons",
                "7000000000"
            ]))
            .is_err()
        );
    }

    #[test]
    fn post_quantum_secret_import_requires_exact_hex_length() {
        let secret = parse_post_quantum_secret(&"ab".repeat(64)).unwrap();
        assert_eq!(&secret[..], &[0xab; 64]);
        assert!(parse_post_quantum_secret(&"ab".repeat(63)).is_err());
        assert!(parse_post_quantum_secret(&"zz".repeat(64)).is_err());
    }

    #[test]
    fn post_quantum_signing_rejects_mainnet_before_unlocking() {
        let args = PqTransferArgs {
            path: PathBuf::from("missing-vault.json"),
            node_url: "http://127.0.0.1:1".into(),
            network: Network::Mainnet,
            receiver: "invalid".into(),
            amount_shannons: 100_000_000,
            fee_rate: 1_000,
            max_fee_shannons: 100_000_000,
        };
        for action in [TransferAction::Sign, TransferAction::Send] {
            assert!(
                run_post_quantum_transfer(
                    PqTransferArgs {
                        path: args.path.clone(),
                        node_url: args.node_url.clone(),
                        network: Network::Mainnet,
                        receiver: args.receiver.clone(),
                        amount_shannons: args.amount_shannons,
                        fee_rate: args.fee_rate,
                        max_fee_shannons: args.max_fee_shannons,
                    },
                    action,
                )
                .unwrap_err()
                .contains("limited to testnet")
            );
        }
    }

    #[test]
    fn dao_claim_signing_rejects_mainnet_before_unlocking() {
        let args = DaoClaimArgs {
            path: PathBuf::from("missing-vault.json"),
            node_url: "http://127.0.0.1:1".into(),
            network: Network::Mainnet,
            prepared_tx_hash: "invalid".into(),
            prepared_index: 0,
            fee_rate: 1_000,
            max_fee_shannons: 100_000_000,
            sender_index: 0,
            sender_branch: BranchArg::Receiving,
        };
        assert!(
            run_dao_claim(args, TransferAction::Sign)
                .unwrap_err()
                .contains("limited to testnet")
        );
    }

    #[test]
    fn out_point_parser_rejects_malformed_hash() {
        assert!(parse_out_point("0x1234", 0).is_err());
        let point = parse_out_point(&format!("0x{}", "ab".repeat(32)), 3).unwrap();
        let index: u32 = point.index().unpack();
        assert_eq!(index, 3);
    }
}
