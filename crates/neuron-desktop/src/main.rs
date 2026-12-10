use ckb_types::prelude::Pack;
use ckb_types::{H256, packed::OutPoint};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    group_box::{GroupBox, GroupBoxVariants as _},
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    label::Label,
};
use gpui_kit::*;
use neuron_core::{
    AccountDaoPositions, AccountDescriptor, AccountHistory, AccountInventorySummary,
    AddressBalance, AddressHistory, AddressInventory, Branch, DaoPhase, DaoPositions,
    DiscoveryOptions, DiscoveryReport, FeeQuote, IndexerAddressSource, OfflinePlainReview,
    OfflinePlainTransferPackage, OfflinePostQuantumPackage, OfflinePostQuantumReview,
    OfflineSignedPlainTransfer, OfflineSignedTokenTransfer, OfflineTokenReview,
    OfflineTokenStandard, OfflineTokenTransferPackage, RecoveryRequirement,
    TransactionStatusSource, acp_address_for_standard, fee_quote, merge_account_dao,
    merge_account_history, merge_account_inventories, parse_token_amount, transaction_status,
};
use neuron_journal::{CellProtection, Journal, JournalRecord, ProtectedCell};
use zeroize::Zeroizing;

mod message_actions;
mod offline_plan;
mod offline_pq;
mod offline_sign;
mod offline_submit;
mod offline_token;
mod recovery;
mod wallet_import;
mod watch_store;
use message_actions::{sign_testnet_message, verify_message};
use offline_plan::{PlainPlanRequest, create_plain_plan};
use offline_pq::{
    create_post_quantum_plan, read_post_quantum_package, sign_post_quantum_package,
    submit_post_quantum_package,
};
use offline_sign::{read_plain_package, sign_plain_package};
use offline_submit::{read_signed_package, submit_signed_package};
use offline_token::{
    TokenPlanRequest, create_token_plan, read_signed_token_package, read_token_package,
    sign_token_package, submit_signed_token_package,
};
use recovery::verify_recovery;
use wallet_import::{
    generate_testnet_mnemonic, generate_testnet_post_quantum_key, import_testnet_legacy_keystore,
    import_testnet_mnemonic, import_testnet_post_quantum_key,
};
use watch_store::{WatchPortfolio, WatchStore};

fn watch_address(descriptor: &AccountDescriptor) -> Result<String, String> {
    match descriptor.recovery_requirement() {
        RecoveryRequirement::NeuronMnemonicOrMasterKey => descriptor
            .address(Branch::Receiving, 0)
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

#[derive(Clone, Copy)]
enum ReadMode {
    Balance,
    Assets,
    Acp,
    History,
    Dao,
}

enum ReadResult {
    Balance(AddressBalance),
    Assets(AddressInventory, Vec<ProtectedCell>),
    Acp(String, AddressInventory),
    History(AddressHistory),
    Dao(DaoPositions),
}

struct AppView {
    section: Section,
    node_url: Entity<InputState>,
    address: Entity<InputState>,
    descriptor_path: Entity<InputState>,
    import_vault_path: Entity<InputState>,
    import_phrase: Entity<InputState>,
    import_password: Entity<InputState>,
    import_password_confirm: Entity<InputState>,
    legacy_source_path: Entity<InputState>,
    legacy_source_password: Entity<InputState>,
    legacy_vault_path: Entity<InputState>,
    legacy_new_password: Entity<InputState>,
    legacy_new_password_confirm: Entity<InputState>,
    pq_vault_path: Entity<InputState>,
    pq_recovery_key: Entity<InputState>,
    pq_password: Entity<InputState>,
    pq_password_confirm: Entity<InputState>,
    wallet_import_busy: bool,
    recovery_vault_path: Entity<InputState>,
    recovery_password: Entity<InputState>,
    recovery_busy: bool,
    send_receiver: Entity<InputState>,
    send_amount: Entity<InputState>,
    send_index: Entity<InputState>,
    send_fee_rate: Entity<InputState>,
    send_package_path: Entity<InputState>,
    send_branch: Branch,
    send_all: bool,
    plan_busy: bool,
    plan_review: Option<(OfflinePlainReview, String)>,
    pq_plan_review: Option<(OfflinePostQuantumReview, String)>,
    token_sudt: bool,
    token_type_args: Entity<InputState>,
    token_receiver: Entity<InputState>,
    token_amount: Entity<InputState>,
    token_index: Entity<InputState>,
    token_fee_rate: Entity<InputState>,
    token_package_path: Entity<InputState>,
    token_load_path: Entity<InputState>,
    token_vault_path: Entity<InputState>,
    token_password: Entity<InputState>,
    token_confirm: Entity<InputState>,
    token_signed_path: Entity<InputState>,
    token_submit_confirm: Entity<InputState>,
    token_busy: bool,
    token_review: Option<(OfflineTokenReview, String)>,
    token_loaded: Option<(OfflineTokenTransferPackage, OfflineTokenReview)>,
    token_signed_result: Option<(String, String)>,
    token_loaded_signed: Option<(OfflineSignedTokenTransfer, OfflineTokenReview)>,
    token_submitted_hash: Option<String>,
    offline_unsigned_path: Entity<InputState>,
    offline_vault_path: Entity<InputState>,
    offline_signed_path: Entity<InputState>,
    offline_password: Entity<InputState>,
    offline_confirm: Entity<InputState>,
    loaded_package: Option<(OfflinePlainTransferPackage, OfflinePlainReview)>,
    loaded_pq_unsigned: Option<(OfflinePostQuantumPackage, OfflinePostQuantumReview)>,
    offline_busy: bool,
    signed_result: Option<(String, String)>,
    submit_signed_path: Entity<InputState>,
    submit_confirm: Entity<InputState>,
    loaded_signed: Option<(OfflineSignedPlainTransfer, OfflinePlainReview)>,
    loaded_pq_signed: Option<(OfflinePostQuantumPackage, OfflinePostQuantumReview)>,
    submit_busy: bool,
    submitted_hash: Option<String>,
    message_address: Entity<InputState>,
    message_text: Entity<TextareaState>,
    message_signature: Entity<InputState>,
    message_vault_path: Entity<InputState>,
    message_password: Entity<InputState>,
    message_confirm: Entity<InputState>,
    message_index: Entity<InputState>,
    message_branch: Branch,
    message_busy: bool,
    message_result: Option<String>,
    portfolio: WatchPortfolio,
    descriptor: Option<AccountDescriptor>,
    network: ckb_sdk::types::NetworkType,
    status: String,
    balance: Option<AddressBalance>,
    assets: Option<AddressInventory>,
    acp_assets: Option<(String, AddressInventory)>,
    protected_cells: Vec<ProtectedCell>,
    cell_note: Entity<InputState>,
    cell_busy: bool,
    selected_cells: Vec<OutPoint>,
    account_inventory: Option<AccountInventorySummary>,
    history: Option<AddressHistory>,
    account_history: Option<AccountHistory>,
    fee_quote: Option<FeeQuote>,
    dao: Option<DaoPositions>,
    account_dao: Option<AccountDaoPositions>,
    discovery: Option<DiscoveryReport>,
    journal: Vec<JournalRecord>,
    journal_request_id: u64,
    request_id: u64,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    fn select_imported_account(
        &mut self,
        descriptor: AccountDescriptor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let address = watch_address(&descriptor)?;
        let mut portfolio = self.portfolio.clone();
        portfolio.add(descriptor.clone())?;
        WatchStore::default()?.save(&portfolio)?;
        self.portfolio = portfolio;
        self.network = descriptor.network().into();
        self.descriptor = Some(descriptor);
        self.show_saved_node_url(window, cx);
        self.address
            .update(cx, |input, cx| input.set_value(address, window, cx));
        self.clear_results();
        Ok(())
    }

    fn verify_personal_message(&mut self, cx: &mut Context<Self>) {
        let address = self.message_address.read(cx).value().to_string();
        let text = self.message_text.read(cx).value().to_string();
        let signature = self.message_signature.read(cx).value().to_string();
        if text.len() > 64 * 1024 || signature.len() > 256 {
            self.status = "Message or signature exceeds the supported limit.".into();
            cx.notify();
            return;
        }
        match verify_message(&address, &text, &signature) {
            Ok(result) => {
                self.message_result = Some(result.clone());
                self.status = result;
            }
            Err(error) => self.status = format!("Could not verify message: {error}"),
        }
        cx.notify();
    }

    fn sign_personal_message(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.message_busy {
            return;
        }
        let password = Zeroizing::new(self.message_password.read(cx).value().to_string());
        let confirmation = self.message_confirm.read(cx).value().to_string();
        self.message_password
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.message_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Select a saved testnet account before signing a message.".into();
            cx.notify();
            return;
        };
        let index = match self.message_index.read(cx).value().parse::<u32>() {
            Ok(index) => index,
            Err(_) => {
                self.status = "Enter a whole-number sender index.".into();
                cx.notify();
                return;
            }
        };
        let text = self.message_text.read(cx).value().to_string();
        let vault = self.message_vault_path.read(cx).value().to_string();
        if text.len() > 64 * 1024 || !std::path::Path::new(&vault).is_absolute() {
            self.status = "Enter a message of at most 64 KiB and an absolute vault path.".into();
            cx.notify();
            return;
        }
        if confirmation != "SIGN" || password.is_empty() {
            self.status = "Review the message and type SIGN with the vault password.".into();
            cx.notify();
            return;
        }
        let branch = self.message_branch;
        let expected_account_json = descriptor.to_json().unwrap_or_default();
        self.message_busy = true;
        self.message_result = None;
        self.status = "Signing the message with the selected testnet account...".into();
        cx.notify();
        let requested_text = text.clone();
        let work = cx.background_executor().spawn(async move {
            sign_testnet_message(
                &descriptor,
                std::path::Path::new(&vault),
                &password,
                branch,
                index,
                &text,
            )
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.message_busy = false;
                match result {
                    Ok((address, signature)) => {
                        let account_matches = view.descriptor.as_ref().and_then(|account| account.to_json().ok())
                            .is_some_and(|json| json == expected_account_json);
                        if !account_matches || view.message_text.read(cx).value().as_ref() != requested_text.as_str() {
                            view.status = "Message or selected account changed while signing. Review and sign again.".into();
                        } else {
                            view.message_address.update(cx, |input, cx| input.set_value(address, window, cx));
                            view.message_signature.update(cx, |input, cx| input.set_value(signature, window, cx));
                            view.status = "Testnet message signed and locally verified. No transaction was created.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not sign message: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_signed_package(&mut self, cx: &mut Context<Self>) {
        if self.submit_busy {
            return;
        }
        let path = self.submit_signed_path.read(cx).value().to_string();
        if !std::path::Path::new(&path).is_absolute() {
            self.status = "Choose an absolute signed package path.".into();
            cx.notify();
            return;
        }
        self.loaded_signed = None;
        self.submitted_hash = None;
        self.submit_busy = true;
        self.status = "Verifying the signed package before submission...".into();
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { read_signed_package(std::path::Path::new(&path)) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.submit_busy = false;
                match result {
                    Ok((signed, review)) => {
                        let account_matches = view.descriptor.as_ref().and_then(|descriptor| {
                            descriptor.address(review.sender_branch, review.sender_index).ok()
                        }).is_some_and(|address| address == review.sender);
                        if account_matches {
                            view.loaded_signed = Some((signed, review));
                            view.status = "Signed package loaded for the selected account. Inspect the full signed transaction and type SEND to submit.".into();
                        } else {
                            view.status = "The signed package sender does not match the selected account.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not load signed package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_loaded_package(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submit_busy {
            return;
        }
        if self.submitted_hash.is_some() {
            self.status = "This package was already submitted in this session. Refresh the transaction journal before taking further action.".into();
            cx.notify();
            return;
        }
        let confirmation = self.submit_confirm.read(cx).value().to_string();
        self.submit_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some((signed, review)) = self.loaded_signed.clone() else {
            self.status = "Load and verify a signed package first.".into();
            cx.notify();
            return;
        };
        let account_matches = self
            .descriptor
            .as_ref()
            .and_then(|descriptor| {
                descriptor
                    .address(review.sender_branch, review.sender_index)
                    .ok()
            })
            .is_some_and(|address| address == review.sender);
        if !account_matches {
            self.loaded_signed = None;
            self.status = "The selected account changed. Load the signed package again.".into();
            cx.notify();
            return;
        }
        if confirmation != "SEND" {
            self.status = "Review the full signed transaction and type SEND to confirm.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        self.submit_busy = true;
        self.submitted_hash = None;
        self.status = format!(
            "Validating and submitting {:#x} to the selected testnet node...",
            review.transaction_hash
        );
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { submit_signed_package(&signed, &node_url) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.submit_busy = false;
                match result {
                    Ok(hash) => {
                        view.submitted_hash = Some(hash);
                        view.status = "Testnet transaction submitted and recorded in the local journal. Refresh its status after a block is mined.".into();
                    }
                    Err(error) => view.status = format!("Could not confirm submission: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_unsigned_package(&mut self, cx: &mut Context<Self>) {
        if self.offline_busy {
            return;
        }
        let path = self.offline_unsigned_path.read(cx).value().to_string();
        if !std::path::Path::new(&path).is_absolute() {
            self.status = "Choose an absolute unsigned package path.".into();
            cx.notify();
            return;
        }
        self.loaded_package = None;
        self.signed_result = None;
        self.offline_busy = true;
        self.status = "Verifying the unsigned package and its parent transactions...".into();
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { read_plain_package(std::path::Path::new(&path)) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.offline_busy = false;
                match result {
                    Ok((package, review)) => {
                        let account_matches = view.descriptor.as_ref().and_then(|descriptor| {
                            descriptor.address(review.sender_branch, review.sender_index).ok()
                        }).is_some_and(|address| address == review.sender);
                        if account_matches {
                            view.loaded_package = Some((package, review));
                            view.status = "Unsigned package verified for the selected account. Inspect the full package before signing.".into();
                        } else {
                            view.status = "The unsigned package sender does not match the selected account.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not load unsigned package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_loaded_package(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offline_busy {
            return;
        }
        let password = Zeroizing::new(self.offline_password.read(cx).value().to_string());
        let confirmation = self.offline_confirm.read(cx).value().to_string();
        self.offline_password
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.offline_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some((package, review)) = self.loaded_package.clone() else {
            self.status = "Load and verify an unsigned package first.".into();
            cx.notify();
            return;
        };
        let account_matches = self
            .descriptor
            .as_ref()
            .and_then(|descriptor| {
                descriptor
                    .address(review.sender_branch, review.sender_index)
                    .ok()
            })
            .is_some_and(|address| address == review.sender);
        if !account_matches {
            self.loaded_package = None;
            self.status = "The selected account changed. Load the package again.".into();
            cx.notify();
            return;
        }
        if confirmation != "SIGN" || password.is_empty() {
            self.status =
                "Review the package, enter the vault password, and type SIGN to confirm.".into();
            cx.notify();
            return;
        }
        let vault = self.offline_vault_path.read(cx).value().to_string();
        let output = self.offline_signed_path.read(cx).value().to_string();
        if !std::path::Path::new(&vault).is_absolute()
            || !std::path::Path::new(&output).is_absolute()
        {
            self.status = "Choose absolute vault and signed package paths.".into();
            cx.notify();
            return;
        }
        self.offline_busy = true;
        self.signed_result = None;
        self.status = "Unlocking the vault and signing the reviewed testnet package...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            sign_plain_package(
                &package,
                std::path::Path::new(&vault),
                &password,
                std::path::Path::new(&output),
            )
            .map(|hash| (hash, output))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.offline_busy = false;
                match result {
                    Ok((hash, path)) => {
                        view.signed_result = Some((hash, path));
                        view.status = "Signed package saved. Review and submit it separately; no transaction was broadcast.".into();
                    }
                    Err(error) => view.status = format!("Could not sign package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn plan_plain_send(&mut self, cx: &mut Context<Self>) {
        if self.plan_busy {
            return;
        }
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Select a saved testnet account before planning a transfer.".into();
            cx.notify();
            return;
        };
        if !matches!(
            descriptor.recovery_requirement(),
            RecoveryRequirement::NeuronMnemonicOrMasterKey
        ) {
            self.status = "This planner supports a standard Neuron account only.".into();
            cx.notify();
            return;
        }
        let receiver = self.send_receiver.read(cx).value().to_string();
        let amount = if self.send_all {
            Some(None)
        } else {
            self.send_amount
                .read(cx)
                .value()
                .parse::<u64>()
                .ok()
                .map(Some)
        };
        let index = self.send_index.read(cx).value().parse::<u32>();
        let fee_rate = self.send_fee_rate.read(cx).value().parse::<u64>();
        let output = self.send_package_path.read(cx).value().to_string();
        let (Some(amount), Ok(index), Ok(fee_rate)) = (amount, index, fee_rate) else {
            self.status = "Enter a whole-number amount, sender index, and fee rate.".into();
            cx.notify();
            return;
        };
        if amount == Some(0) || fee_rate == 0 || !std::path::Path::new(&output).is_absolute() {
            self.status =
                "Amount and fee rate must be positive; choose an absolute package path.".into();
            cx.notify();
            return;
        }
        let branch = self.send_branch;
        let selected_cells = self.selected_cells.clone();
        if !selected_cells.is_empty()
            && descriptor
                .address(branch, index)
                .ok()
                .is_none_or(|sender| sender != self.address.read(cx).value().as_ref())
        {
            self.status = "Selected cells belong to a different address. Check that sender address and index again.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        let requested_url = node_url.clone();
        let requested_address = self.address.read(cx).value().to_string();
        let requested_descriptor = descriptor.to_json().unwrap_or_default();
        let requested_selection = selected_cells.clone();
        self.plan_busy = true;
        self.plan_review = None;
        self.status = "Building a verifiable unsigned testnet transaction package...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            create_plain_plan(PlainPlanRequest {
                descriptor: &descriptor,
                node_url: &node_url,
                receiver: &receiver,
                branch,
                index,
                amount_shannons: amount,
                selected_cells: &selected_cells,
                fee_rate,
                output: std::path::Path::new(&output),
            })
            .map(|review| (review, output))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.plan_busy = false;
                match result {
                    Ok((review, path)) => {
                        if view.node_url.read(cx).value().as_ref() != requested_url
                            || view.address.read(cx).value().as_ref() != requested_address
                            || view.descriptor.as_ref().and_then(|account| account.to_json().ok()).as_deref() != Some(requested_descriptor.as_str())
                            || view.selected_cells != requested_selection
                        {
                            view.status = format!("Inputs changed while planning. Inspect the saved package at {path} before using it.");
                        } else {
                            view.plan_review = Some((review, path));
                            view.selected_cells.clear();
                            view.status = "Unsigned plain CKB package saved. Review its full transaction before signing; no transaction was broadcast.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not plan transfer: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn plan_token_send(&mut self, cx: &mut Context<Self>) {
        if self.token_busy {
            return;
        }
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Select a saved testnet account before planning a token transfer.".into();
            cx.notify();
            return;
        };
        if !matches!(
            descriptor.recovery_requirement(),
            RecoveryRequirement::NeuronMnemonicOrMasterKey
        ) {
            self.status = "This token planner supports a standard Neuron account only.".into();
            cx.notify();
            return;
        }
        let type_args = self
            .token_type_args
            .read(cx)
            .value()
            .trim()
            .trim_start_matches("0x")
            .to_ascii_lowercase();
        let receiver = self.token_receiver.read(cx).value().to_string();
        let amount = match parse_token_amount(self.token_amount.read(cx).value().as_ref()) {
            Ok(amount) => amount,
            Err(_) => {
                self.status =
                    "Enter token units as an unsigned decimal integer without leading zeros."
                        .into();
                cx.notify();
                return;
            }
        };
        let index = self.token_index.read(cx).value().parse::<u32>();
        let fee_rate = self.token_fee_rate.read(cx).value().parse::<u64>();
        let output = self.token_package_path.read(cx).value().to_string();
        let (Ok(index), Ok(fee_rate)) = (index, fee_rate) else {
            self.status = "Enter a whole-number sender index and fee rate.".into();
            cx.notify();
            return;
        };
        if amount == 0
            || fee_rate == 0
            || type_args.is_empty()
            || !std::path::Path::new(&output).is_absolute()
        {
            self.status = "Token amount, fee rate, and type args must be non-empty; choose an absolute package path.".into();
            cx.notify();
            return;
        }
        let standard = if self.token_sudt {
            OfflineTokenStandard::Sudt
        } else {
            OfflineTokenStandard::Xudt
        };
        let branch = self.send_branch;
        let node_url = self.node_url.read(cx).value().to_string();
        let requested_url = node_url.clone();
        let requested_descriptor = descriptor.to_json().unwrap_or_default();
        self.token_busy = true;
        self.token_review = None;
        self.status = format!(
            "Building a verifiable unsigned {} token package...",
            standard.label()
        );
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            create_token_plan(TokenPlanRequest {
                descriptor: &descriptor,
                node_url: &node_url,
                standard,
                type_args: &type_args,
                receiver: &receiver,
                branch,
                index,
                amount,
                fee_rate,
                output: std::path::Path::new(&output),
            })
            .map(|review| (review, output))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.token_busy = false;
                match result {
                    Ok((review, path)) => {
                        if view.node_url.read(cx).value().as_ref() != requested_url
                            || view
                                .descriptor
                                .as_ref()
                                .and_then(|account| account.to_json().ok())
                                .as_deref()
                                != Some(requested_descriptor.as_str())
                        {
                            view.status = format!("Inputs changed while planning. Inspect the saved package at {path} before using it.");
                        } else {
                            view.token_review = Some((review, path));
                            view.status = "Unsigned token package saved. Verify it, then sign after review; no transaction was broadcast.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not plan token transfer: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_token_package(&mut self, cx: &mut Context<Self>) {
        if self.token_busy {
            return;
        }
        let path = self.token_load_path.read(cx).value().to_string();
        if !std::path::Path::new(&path).is_absolute() {
            self.status = "Choose an absolute unsigned token package path.".into();
            cx.notify();
            return;
        }
        self.token_loaded = None;
        self.token_signed_result = None;
        self.token_busy = true;
        self.status = "Verifying the unsigned token package and its parent transactions...".into();
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { read_token_package(std::path::Path::new(&path)) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.token_busy = false;
                match result {
                    Ok((package, review)) => {
                        let account_matches = view
                            .descriptor
                            .as_ref()
                            .and_then(|descriptor| {
                                descriptor
                                    .address(review.sender_branch, review.sender_index)
                                    .ok()
                            })
                            .is_some_and(|address| address == review.sender);
                        if account_matches {
                            view.token_loaded = Some((package, review));
                            view.status = "Unsigned token package verified for the selected account. Review the full package before signing.".into();
                        } else {
                            view.status = "The token package sender does not match the selected account.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not load token package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_loaded_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.token_busy {
            return;
        }
        let password = Zeroizing::new(self.token_password.read(cx).value().to_string());
        let confirmation = self.token_confirm.read(cx).value().to_string();
        self.token_password
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.token_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some((package, review)) = self.token_loaded.clone() else {
            self.status = "Verify an unsigned token package first.".into();
            cx.notify();
            return;
        };
        let account_matches = self
            .descriptor
            .as_ref()
            .and_then(|descriptor| {
                descriptor
                    .address(review.sender_branch, review.sender_index)
                    .ok()
            })
            .is_some_and(|address| address == review.sender);
        if !account_matches {
            self.token_loaded = None;
            self.status = "The selected account changed. Verify the token package again.".into();
            cx.notify();
            return;
        }
        if confirmation != "SIGN" || password.is_empty() {
            self.status =
                "Review the token package, enter the vault password, and type SIGN to confirm."
                    .into();
            cx.notify();
            return;
        }
        let vault = self.token_vault_path.read(cx).value().to_string();
        let output = self.token_signed_path.read(cx).value().to_string();
        if !std::path::Path::new(&vault).is_absolute()
            || !std::path::Path::new(&output).is_absolute()
        {
            self.status = "Choose absolute token vault and signed package paths.".into();
            cx.notify();
            return;
        }
        self.token_busy = true;
        self.token_signed_result = None;
        self.status = "Unlocking the vault and signing the reviewed token package...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            sign_token_package(
                &package,
                std::path::Path::new(&vault),
                &password,
                std::path::Path::new(&output),
            )
            .map(|hash| (hash, output))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.token_busy = false;
                match result {
                    Ok((hash, path)) => {
                        view.token_signed_result = Some((hash, path));
                        view.status = "Signed token package saved. Review and submit it separately; no transaction was broadcast.".into();
                    }
                    Err(error) => view.status = format!("Could not sign token package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_signed_token(&mut self, cx: &mut Context<Self>) {
        if self.token_busy {
            return;
        }
        let path = self.token_signed_path.read(cx).value().to_string();
        if !std::path::Path::new(&path).is_absolute() {
            self.status = "Choose an absolute signed token package path.".into();
            cx.notify();
            return;
        }
        self.token_loaded_signed = None;
        self.token_busy = true;
        self.status = "Verifying the signed token package...".into();
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { read_signed_token_package(std::path::Path::new(&path)) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.token_busy = false;
                match result {
                    Ok((signed, review)) => {
                        let account_matches = view
                            .descriptor
                            .as_ref()
                            .and_then(|descriptor| {
                                descriptor
                                    .address(review.sender_branch, review.sender_index)
                                    .ok()
                            })
                            .is_some_and(|address| address == review.sender);
                        if account_matches {
                            view.token_loaded_signed = Some((signed, review));
                            view.status = "Signed token package verified for the selected account. Type SEND to submit it.".into();
                        } else {
                            view.status = "The signed token package sender does not match the selected account.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not load signed token package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_loaded_token(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.token_busy {
            return;
        }
        if self.token_submitted_hash.is_some() {
            self.status = "This token package was already submitted in this session. Refresh the transaction journal before taking further action.".into();
            cx.notify();
            return;
        }
        let confirmation = self.token_submit_confirm.read(cx).value().to_string();
        self.token_submit_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some((signed, review)) = self.token_loaded_signed.clone() else {
            self.status = "Verify a signed token package first.".into();
            cx.notify();
            return;
        };
        let account_matches = self
            .descriptor
            .as_ref()
            .and_then(|descriptor| {
                descriptor
                    .address(review.sender_branch, review.sender_index)
                    .ok()
            })
            .is_some_and(|address| address == review.sender);
        if !account_matches {
            self.token_loaded_signed = None;
            self.status =
                "The selected account changed. Verify the signed token package again.".into();
            cx.notify();
            return;
        }
        if confirmation != "SEND" {
            self.status = "Review the signed token transaction and type SEND to confirm.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        self.token_busy = true;
        self.token_submitted_hash = None;
        self.status = format!(
            "Validating and submitting {:#x} to the selected testnet node...",
            review.transaction_hash
        );
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { submit_signed_token_package(&signed, &node_url) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.token_busy = false;
                match result {
                    Ok(hash) => {
                        view.token_submitted_hash = Some(hash);
                        view.status = "Token transaction submitted and recorded in the local journal. Refresh its status after a block is mined.".into();
                    }
                    Err(error) => view.status = format!("Could not confirm token submission: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn plan_post_quantum_send(&mut self, cx: &mut Context<Self>) {
        if self.plan_busy {
            return;
        }
        if self.send_all {
            self.status = "Turn off send all before planning an exact post-quantum amount.".into();
            cx.notify();
            return;
        }
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Select a saved post-quantum testnet account first.".into();
            cx.notify();
            return;
        };
        let Ok(sender) = descriptor.post_quantum_address() else {
            self.status = "The selected account is not a post-quantum account.".into();
            cx.notify();
            return;
        };
        let receiver = self.send_receiver.read(cx).value().to_string();
        let amount = self.send_amount.read(cx).value().parse::<u64>();
        let fee_rate = self.send_fee_rate.read(cx).value().parse::<u64>();
        let output = self.send_package_path.read(cx).value().to_string();
        let (Ok(amount), Ok(fee_rate)) = (amount, fee_rate) else {
            self.status =
                "Enter a whole-number amount and fee rate for the post-quantum transfer.".into();
            cx.notify();
            return;
        };
        if amount == 0 || fee_rate == 0 || !std::path::Path::new(&output).is_absolute() {
            self.status =
                "Amount and fee rate must be positive; choose an absolute package path.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        self.plan_busy = true;
        self.pq_plan_review = None;
        self.status = "Building a verifiable unsigned post-quantum testnet package...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            create_post_quantum_plan(
                &descriptor,
                &node_url,
                &receiver,
                amount,
                fee_rate,
                std::path::Path::new(&output),
            )
            .map(|review| (review, output))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.plan_busy = false;
                match result {
                    Ok((review, path)) => {
                        if view.descriptor.as_ref().and_then(|account| account.post_quantum_address().ok()).as_deref() == Some(sender.as_str()) {
                            view.pq_plan_review = Some((review, path));
                            view.status = "Unsigned post-quantum package saved. Review its full transaction before signing; no transaction was broadcast.".into();
                        } else {
                            view.status = format!("Unsigned post-quantum package saved at {path}, but the selected account changed. Select the sender before reviewing it.");
                        }
                    }
                    Err(error) => view.status = format!("Could not plan post-quantum transfer: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_post_quantum_unsigned(&mut self, cx: &mut Context<Self>) {
        if self.offline_busy {
            return;
        }
        let path = self.offline_unsigned_path.read(cx).value().to_string();
        if !std::path::Path::new(&path).is_absolute() {
            self.status = "Choose an absolute unsigned package path.".into();
            cx.notify();
            return;
        }
        self.loaded_pq_unsigned = None;
        self.offline_busy = true;
        self.status =
            "Verifying the unsigned post-quantum package and parent transactions...".into();
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { read_post_quantum_package(std::path::Path::new(&path), false) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.offline_busy = false;
                match result {
                    Ok((package, review)) => {
                        if view.descriptor.as_ref().and_then(|account| account.post_quantum_address().ok()).as_deref() == Some(review.sender.as_str()) {
                            view.loaded_pq_unsigned = Some((package, review));
                            view.status = "Unsigned post-quantum package verified for the selected account. Inspect the full package before signing.".into();
                        } else {
                            view.status = "The post-quantum package sender does not match the selected account.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not load post-quantum package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn sign_loaded_post_quantum(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offline_busy {
            return;
        }
        let password = Zeroizing::new(self.offline_password.read(cx).value().to_string());
        let confirmation = self.offline_confirm.read(cx).value().to_string();
        self.offline_password
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.offline_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some((package, review)) = self.loaded_pq_unsigned.clone() else {
            self.status = "Load and verify an unsigned post-quantum package first.".into();
            cx.notify();
            return;
        };
        if self
            .descriptor
            .as_ref()
            .and_then(|account| account.post_quantum_address().ok())
            .as_deref()
            != Some(review.sender.as_str())
        {
            self.loaded_pq_unsigned = None;
            self.status =
                "The selected account changed. Load the post-quantum package again.".into();
            cx.notify();
            return;
        }
        if confirmation != "SIGN" || password.is_empty() || password.len() > 1024 {
            self.status =
                "Review the full package, enter the vault password, and type SIGN.".into();
            cx.notify();
            return;
        }
        let vault = self.offline_vault_path.read(cx).value().to_string();
        let output = self.offline_signed_path.read(cx).value().to_string();
        if !std::path::Path::new(&vault).is_absolute()
            || !std::path::Path::new(&output).is_absolute()
        {
            self.status = "Choose absolute vault and signed package paths.".into();
            cx.notify();
            return;
        }
        self.offline_busy = true;
        self.status = "Unlocking the post-quantum vault and signing the reviewed package...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            sign_post_quantum_package(
                &package,
                std::path::Path::new(&vault),
                &password,
                std::path::Path::new(&output),
            )
            .map(|hash| (hash, output))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.offline_busy = false;
                match result {
                    Ok((hash, path)) => {
                        view.signed_result = Some((hash, path));
                        view.status = "Signed post-quantum package saved. Review and submit it separately; no transaction was broadcast.".into();
                    }
                    Err(error) => view.status = format!("Could not sign post-quantum package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_post_quantum_signed(&mut self, cx: &mut Context<Self>) {
        if self.submit_busy {
            return;
        }
        let path = self.submit_signed_path.read(cx).value().to_string();
        if !std::path::Path::new(&path).is_absolute() {
            self.status = "Choose an absolute signed package path.".into();
            cx.notify();
            return;
        }
        self.loaded_pq_signed = None;
        self.submitted_hash = None;
        self.submit_busy = true;
        self.status = "Verifying the signed post-quantum package...".into();
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { read_post_quantum_package(std::path::Path::new(&path), true) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.submit_busy = false;
                match result {
                    Ok((package, review)) => {
                        if view.descriptor.as_ref().and_then(|account| account.post_quantum_address().ok()).as_deref() == Some(review.sender.as_str()) {
                            view.loaded_pq_signed = Some((package, review));
                            view.status = "Signed post-quantum package verified. Inspect the full signed transaction and type SEND to submit.".into();
                        } else {
                            view.status = "The signed post-quantum package sender does not match the selected account.".into();
                        }
                    }
                    Err(error) => view.status = format!("Could not load signed post-quantum package: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_loaded_post_quantum(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submit_busy {
            return;
        }
        let confirmation = self.submit_confirm.read(cx).value().to_string();
        self.submit_confirm
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some((package, review)) = self.loaded_pq_signed.clone() else {
            self.status = "Load and verify a signed post-quantum package first.".into();
            cx.notify();
            return;
        };
        if self
            .descriptor
            .as_ref()
            .and_then(|account| account.post_quantum_address().ok())
            .as_deref()
            != Some(review.sender.as_str())
        {
            self.loaded_pq_signed = None;
            self.status =
                "The selected account changed. Load the post-quantum package again.".into();
            cx.notify();
            return;
        }
        if self.submitted_hash.is_some() || confirmation != "SEND" {
            self.status = "Review the full signed transaction and type SEND to confirm. Check the journal before retrying a prior submission.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        self.submit_busy = true;
        self.status = format!(
            "Validating and submitting post-quantum transaction {:#x}...",
            review.transaction_hash
        );
        cx.notify();
        let work = cx
            .background_executor()
            .spawn(async move { submit_post_quantum_package(&package, &node_url) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.submit_busy = false;
                match result {
                    Ok(hash) => {
                        view.submitted_hash = Some(hash);
                        view.status = "Post-quantum testnet transaction submitted and recorded in the local journal. Refresh its status after a block is mined.".into();
                    }
                    Err(error) => view.status = format!("Could not confirm post-quantum submission: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_mnemonic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wallet_import_busy {
            return;
        }
        let path = self.import_vault_path.read(cx).value().to_string();
        let phrase = Zeroizing::new(self.import_phrase.read(cx).value().to_string());
        let password = Zeroizing::new(self.import_password.read(cx).value().to_string());
        let confirmation =
            Zeroizing::new(self.import_password_confirm.read(cx).value().to_string());
        for field in [
            &self.import_phrase,
            &self.import_password,
            &self.import_password_confirm,
        ] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if !std::path::Path::new(&path).is_absolute() || phrase.len() > 512 || password.len() > 1024
        {
            self.status =
                "Enter an absolute vault path, a BIP-39 phrase, and a password of at most 1024 bytes.".into();
            cx.notify();
            return;
        }
        if password != confirmation {
            self.status =
                "Vault passwords do not match. Enter the phrase and both passwords again.".into();
            cx.notify();
            return;
        }
        self.wallet_import_busy = true;
        self.status = "Importing a testnet account into a new encrypted vault...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let descriptor =
                import_testnet_mnemonic(std::path::Path::new(&path), &phrase, &password)?;
            Ok::<_, String>((descriptor, path))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.wallet_import_busy = false;
                match result {
                    Ok((descriptor, vault_path)) => {
                        match view.select_imported_account(descriptor, window, cx) {
                            Ok(()) => {
                                view.status = format!("Testnet account imported. Back up the encrypted vault at {vault_path} and its password separately before funding it.");
                            }
                            Err(error) => {
                                view.status = format!("Encrypted vault created at {vault_path}, but the public account could not be saved: {error}. Keep the vault file; import its public descriptor through the CLI.");
                            }
                        }
                    }
                    Err(error) => view.status = format!("Could not import account: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn generate_mnemonic(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wallet_import_busy {
            return;
        }
        let path = self.import_vault_path.read(cx).value().to_string();
        let password = Zeroizing::new(self.import_password.read(cx).value().to_string());
        let confirmation =
            Zeroizing::new(self.import_password_confirm.read(cx).value().to_string());
        for field in [
            &self.import_phrase,
            &self.import_password,
            &self.import_password_confirm,
        ] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if !std::path::Path::new(&path).is_absolute() || password.len() > 1024 {
            self.status =
                "Enter an absolute path for the new vault and a password of at most 1024 bytes."
                    .into();
            cx.notify();
            return;
        }
        if password != confirmation {
            self.status = "Vault passwords do not match. Enter both passwords again.".into();
            cx.notify();
            return;
        }
        self.wallet_import_busy = true;
        self.status =
            "Generating a new Neuron-compatible testnet wallet and encrypted vault...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let descriptor = generate_testnet_mnemonic(std::path::Path::new(&path), &password)?;
            Ok::<_, String>((descriptor, path))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.wallet_import_busy = false;
                match result {
                    Ok((descriptor, vault_path)) => match view.select_imported_account(descriptor, window, cx) {
                        Ok(()) => view.status = format!("New testnet wallet created at {vault_path}. Before funding it, reveal the phrase in a private terminal with the CLI `wallet phrase-export` command, write it down offline, and check a copied vault backup against this account."),
                        Err(error) => view.status = format!("Encrypted wallet created at {vault_path}, but the public account could not be saved: {error}. Keep the vault and password; use the CLI to export the recovery phrase."),
                    },
                    Err(error) => view.status = format!("Could not create testnet wallet: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_legacy_keystore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wallet_import_busy {
            return;
        }
        let source = self.legacy_source_path.read(cx).value().to_string();
        let destination = self.legacy_vault_path.read(cx).value().to_string();
        let source_password =
            Zeroizing::new(self.legacy_source_password.read(cx).value().to_string());
        let new_password = Zeroizing::new(self.legacy_new_password.read(cx).value().to_string());
        let confirmation = Zeroizing::new(
            self.legacy_new_password_confirm
                .read(cx)
                .value()
                .to_string(),
        );
        for field in [
            &self.legacy_source_password,
            &self.legacy_new_password,
            &self.legacy_new_password_confirm,
        ] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if !std::path::Path::new(&source).is_absolute()
            || !std::path::Path::new(&destination).is_absolute()
            || source == destination
            || source_password.len() > 1024
            || new_password.len() > 1024
        {
            self.status = "Enter distinct absolute source and new vault paths, with passwords of at most 1024 bytes.".into();
            cx.notify();
            return;
        }
        if new_password != confirmation {
            self.status = "New vault passwords do not match. Enter all passwords again.".into();
            cx.notify();
            return;
        }
        self.wallet_import_busy = true;
        self.status =
            "Importing the Neuron keystore into a separate encrypted testnet vault...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let descriptor = import_testnet_legacy_keystore(
                std::path::Path::new(&source),
                std::path::Path::new(&destination),
                &source_password,
                &new_password,
            )?;
            Ok::<_, String>((descriptor, destination))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.wallet_import_busy = false;
                match result {
                    Ok((descriptor, vault_path)) => match view.select_imported_account(descriptor, window, cx) {
                        Ok(()) => view.status = format!("Neuron keystore imported into {vault_path}. Keep the original keystore and password until an independent backup of the new vault passes recovery check. A mnemonic cannot be reconstructed from this key."),
                        Err(error) => view.status = format!("Encrypted master-key vault created at {vault_path}, but the public account could not be saved: {error}. Keep the new vault and the original keystore."),
                    },
                    Err(error) => view.status = format!("Could not import Neuron keystore: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_post_quantum_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wallet_import_busy {
            return;
        }
        let path = self.pq_vault_path.read(cx).value().to_string();
        let recovery_key = Zeroizing::new(self.pq_recovery_key.read(cx).value().to_string());
        let password = Zeroizing::new(self.pq_password.read(cx).value().to_string());
        let confirmation = Zeroizing::new(self.pq_password_confirm.read(cx).value().to_string());
        for field in [
            &self.pq_recovery_key,
            &self.pq_password,
            &self.pq_password_confirm,
        ] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if !std::path::Path::new(&path).is_absolute()
            || recovery_key.len() > 256
            || password.len() > 1024
        {
            self.status = "Enter an absolute vault path, a 128-character recovery key, and a password of at most 1024 bytes.".into();
            cx.notify();
            return;
        }
        if password != confirmation {
            self.status =
                "Vault passwords do not match. Enter the recovery key and both passwords again."
                    .into();
            cx.notify();
            return;
        }
        self.wallet_import_busy = true;
        self.status =
            "Restoring a post-quantum testnet account into a new encrypted vault...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let descriptor = import_testnet_post_quantum_key(
                std::path::Path::new(&path),
                &recovery_key,
                &password,
            )?;
            Ok::<_, String>((descriptor, path))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.wallet_import_busy = false;
                match result {
                    Ok((descriptor, vault_path)) => match view.select_imported_account(descriptor, window, cx) {
                        Ok(()) => view.status = format!("Post-quantum testnet account restored. Keep the offline recovery key and the encrypted vault at {vault_path} backed up separately."),
                        Err(error) => view.status = format!("Encrypted post-quantum vault created at {vault_path}, but the public account could not be saved: {error}. Keep the recovery key and vault file."),
                    },
                    Err(error) => view.status = format!("Could not restore post-quantum account: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn generate_post_quantum_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.wallet_import_busy {
            return;
        }
        let path = self.pq_vault_path.read(cx).value().to_string();
        let password = Zeroizing::new(self.pq_password.read(cx).value().to_string());
        let confirmation = Zeroizing::new(self.pq_password_confirm.read(cx).value().to_string());
        for field in [
            &self.pq_recovery_key,
            &self.pq_password,
            &self.pq_password_confirm,
        ] {
            field.update(cx, |input, cx| input.set_value("", window, cx));
        }
        if !std::path::Path::new(&path).is_absolute() || password.len() > 1024 {
            self.status =
                "Enter an absolute path for the new vault and a password of at most 1024 bytes."
                    .into();
            cx.notify();
            return;
        }
        if password != confirmation {
            self.status = "Vault passwords do not match. Enter both passwords again.".into();
            cx.notify();
            return;
        }
        self.wallet_import_busy = true;
        self.status =
            "Generating a separate post-quantum testnet key and encrypted vault...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let descriptor =
                generate_testnet_post_quantum_key(std::path::Path::new(&path), &password)?;
            Ok::<_, String>((descriptor, path))
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.wallet_import_busy = false;
                match result {
                    Ok((descriptor, vault_path)) => match view.select_imported_account(descriptor, window, cx) {
                        Ok(()) => view.status = format!("Post-quantum testnet account created. Copy the encrypted vault at {vault_path} to an independent safe place, keep its password separately, and check the backup before funding."),
                        Err(error) => view.status = format!("Encrypted post-quantum vault created at {vault_path}, but the public account could not be saved: {error}. Keep the vault file and its password."),
                    },
                    Err(error) => view.status = format!("Could not create post-quantum account: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_backup_recovery(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.recovery_busy {
            return;
        }
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Select the public account whose backup you want to check.".into();
            cx.notify();
            return;
        };
        let path = self.recovery_vault_path.read(cx).value().to_string();
        let password = Zeroizing::new(self.recovery_password.read(cx).value().to_string());
        self.recovery_password
            .update(cx, |input, cx| input.set_value("", window, cx));
        if !std::path::Path::new(&path).is_absolute()
            || password.is_empty()
            || password.len() > 1024
        {
            self.status =
                "Enter an absolute backup vault path and its password (at most 1024 bytes).".into();
            cx.notify();
            return;
        }
        self.recovery_busy = true;
        self.status = "Checking the backup against the selected public account...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            verify_recovery(std::path::Path::new(&path), &password, &descriptor)
        });
        cx.spawn_in(window, async move |view, cx| {
            let result = work.await;
            let _ = view.update_in(cx, |view, _, cx| {
                view.recovery_busy = false;
                view.status = match result {
                    Ok(()) => "Backup recovery check passed: this vault unlocks to the selected public account. Keep an independent offline copy of the backup and password.".into(),
                    Err(error) => format!("Backup recovery check failed: {error}"),
                };
                cx.notify();
            });
        })
        .detach();
    }

    fn load_descriptor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.descriptor_path.read(cx).value().to_string();
        let loaded = (|| {
            let descriptor = WatchStore::read_descriptor(std::path::Path::new(&path))?;
            let address = watch_address(&descriptor)?;
            let mut portfolio = self.portfolio.clone();
            portfolio.add(descriptor.clone())?;
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>((descriptor, address, portfolio))
        })();
        match loaded {
            Ok((descriptor, address, portfolio)) => {
                self.portfolio = portfolio;
                self.network = descriptor.network().into();
                self.descriptor = Some(descriptor);
                self.address.update(cx, |input, cx| {
                    input.set_value(address, window, cx);
                });
                self.show_saved_node_url(window, cx);
                self.clear_results();
                self.status = "Public account saved and selected.".into();
            }
            Err(error) => self.status = format!("Could not load public account: {error}"),
        }
        cx.notify();
    }

    fn show_saved_node_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = self.portfolio.node_url(self.network).to_owned();
        self.node_url.update(cx, |input, cx| {
            input.set_value(url, window, cx);
        });
    }

    fn select_account(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let selected = (|| {
            let mut portfolio = self.portfolio.clone();
            portfolio.select(index)?;
            let descriptor = portfolio
                .selected_descriptor()
                .ok_or("Saved account is missing")?;
            let address = watch_address(descriptor)?;
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>((portfolio, address))
        })();
        match selected {
            Ok((portfolio, address)) => {
                self.descriptor = portfolio.selected_descriptor().cloned();
                self.network = self
                    .descriptor
                    .as_ref()
                    .expect("selected descriptor")
                    .network()
                    .into();
                self.portfolio = portfolio;
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.show_saved_node_url(window, cx);
                self.clear_results();
                self.status = "Saved public account selected.".into();
            }
            Err(error) => self.status = format!("Could not select account: {error}"),
        }
        cx.notify();
    }

    fn save_node_url(&mut self, cx: &mut Context<Self>) {
        let url = self.node_url.read(cx).value().to_string();
        let result = (|| {
            let mut portfolio = self.portfolio.clone();
            portfolio.set_node_url(self.network, url)?;
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>(portfolio)
        })();
        match result {
            Ok(portfolio) => {
                self.portfolio = portfolio;
                self.clear_results();
                self.status = "Node URL saved for this network.".into();
            }
            Err(error) => self.status = format!("Could not save node URL: {error}"),
        }
        cx.notify();
    }

    fn reset_node_url(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            let mut portfolio = self.portfolio.clone();
            portfolio.reset_node_url(self.network);
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>(portfolio)
        })();
        match result {
            Ok(portfolio) => {
                self.portfolio = portfolio;
                self.show_saved_node_url(window, cx);
                self.clear_results();
                self.status = "Default node URL restored for this network.".into();
            }
            Err(error) => self.status = format!("Could not reset node URL: {error}"),
        }
        cx.notify();
    }

    fn clear_results(&mut self) {
        self.request_id = self.request_id.wrapping_add(1);
        self.plan_review = None;
        self.pq_plan_review = None;
        self.token_review = None;
        self.token_loaded = None;
        self.token_signed_result = None;
        self.token_loaded_signed = None;
        self.token_submitted_hash = None;
        self.loaded_package = None;
        self.loaded_pq_unsigned = None;
        self.signed_result = None;
        self.loaded_signed = None;
        self.loaded_pq_signed = None;
        self.submitted_hash = None;
        self.balance = None;
        self.assets = None;
        self.acp_assets = None;
        self.protected_cells.clear();
        self.selected_cells.clear();
        self.account_inventory = None;
        self.history = None;
        self.account_history = None;
        self.fee_quote = None;
        self.dao = None;
        self.account_dao = None;
        self.discovery = None;
        self.journal.clear();
        self.journal_request_id = self.journal_request_id.wrapping_add(1);
    }

    fn update_cell_protection(
        &mut self,
        hash: H256,
        index: u32,
        protect: bool,
        cx: &mut Context<Self>,
    ) {
        if self.cell_busy {
            return;
        }
        let address = self.address.read(cx).value().to_string();
        let owns_address = self
            .descriptor
            .as_ref()
            .and_then(|descriptor| watch_address(descriptor).ok())
            .is_some_and(|selected| selected == address);
        if !owns_address {
            self.status = "Select the account's first address to manage its cells.".into();
            cx.notify();
            return;
        }
        if self.assets.as_ref().is_none_or(|assets| {
            !assets
                .cells
                .iter()
                .any(|cell| cell.out_point.tx_hash == hash && cell.out_point.index.value() == index)
        }) {
            self.status = "Check live cells again before changing protection.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        let network = self.network;
        let network_name = if network == ckb_sdk::types::NetworkType::Mainnet {
            "mainnet"
        } else {
            "testnet"
        };
        let note = self.cell_note.read(cx).value().to_string();
        self.cell_busy = true;
        self.status = if protect {
            "Checking the live cell before protecting it..."
        } else {
            "Removing the local cell protection flag..."
        }
        .into();
        cx.notify();
        let requested_address = address.clone();
        let requested_url = node_url.clone();
        let selected_point = OutPoint::new(hash.clone().pack(), index);
        let work = cx.background_executor().spawn(async move {
            let store = CellProtection::open_local()?;
            if protect {
                let source = IndexerAddressSource::connect(&node_url, network, 10)
                    .map_err(|error| error.to_string())?;
                let inventory = source
                    .address_inventory(&address, 100)
                    .map_err(|error| error.to_string())?;
                if !inventory.cells.iter().any(|cell| {
                    cell.out_point.tx_hash == hash && cell.out_point.index.value() == index
                }) {
                    return Err("Cell is no longer live at the selected address".into());
                }
                store.protect(network_name, hash, index, &note)?;
            } else {
                store.unprotect(network_name, &hash, index)?;
            }
            store.list(network_name)
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.cell_busy = false;
                match result {
                    Ok(protected) => {
                        if view.network == network
                            && view.address.read(cx).value().as_ref() == requested_address
                            && view.node_url.read(cx).value().as_ref() == requested_url
                        {
                            view.protected_cells = protected;
                            if protect {
                                view.selected_cells.retain(|point| point != &selected_point);
                            }
                            view.status = if protect {
                                "Cell protected locally. Wallet planners will skip it."
                            } else {
                                "Local cell protection removed."
                            }
                            .into();
                        } else {
                            view.status = "Cell protection changed. Check live cells again.".into();
                        }
                    }
                    Err(error) => {
                        view.status = format!("Could not change cell protection: {error}")
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn toggle_selected_cell(&mut self, point: OutPoint, cx: &mut Context<Self>) {
        if self.plan_busy {
            self.status =
                "Wait for the current plan to finish before changing cell selection.".into();
            cx.notify();
            return;
        }
        if let Some(position) = self.selected_cells.iter().position(|item| item == &point) {
            self.selected_cells.remove(position);
        } else {
            self.selected_cells.push(point);
        }
        self.plan_review = None;
        self.status = format!(
            "{} plain cells selected for the next transfer plan.",
            self.selected_cells.len()
        );
        cx.notify();
    }

    fn load_journal(&mut self, cx: &mut Context<Self>) {
        let network = self.network;
        self.journal_request_id = self.journal_request_id.wrapping_add(1);
        let request_id = self.journal_request_id;
        self.status = "Loading locally submitted transactions...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let records = Journal::open_local()?.list()?;
            let name = if network == ckb_sdk::types::NetworkType::Mainnet {
                "mainnet"
            } else {
                "testnet"
            };
            Ok::<_, String>(
                records
                    .into_iter()
                    .filter(|record| record.network == name)
                    .collect::<Vec<_>>(),
            )
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.journal_request_id != request_id || view.network != network {
                    return;
                }
                match result {
                    Ok(records) => {
                        view.status = format!(
                            "Loaded {} local transactions. Statuses are cached until refreshed.",
                            records.len()
                        );
                        view.journal = records;
                    }
                    Err(error) => {
                        view.status = format!("Could not load transaction journal: {error}")
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_transaction(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(record) = self.journal.get(index).cloned() else {
            self.status = "Select a tracked transaction first.".into();
            cx.notify();
            return;
        };
        let network = self.network;
        let expected_network = if network == ckb_sdk::types::NetworkType::Mainnet {
            "mainnet"
        } else {
            "testnet"
        };
        if record.network != expected_network {
            self.status = "Tracked transaction belongs to another network.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        self.journal_request_id = self.journal_request_id.wrapping_add(1);
        let request_id = self.journal_request_id;
        self.status = "Refreshing transaction status...".into();
        cx.notify();
        let requested_url = node_url.clone();
        let work = cx.background_executor().spawn(async move {
            let journal = Journal::open_local()?;
            let stored = journal
                .get(&record.tx_hash)?
                .ok_or("Tracked transaction is missing")?;
            if stored.network != expected_network {
                return Err("Tracked transaction belongs to another network".into());
            }
            let report = transaction_status(&node_url, network, record.tx_hash)
                .map_err(|error| error.to_string())?;
            journal.update_status(
                &report.tx_hash,
                report.status.clone(),
                report.rejection_reason,
            )?;
            let records = journal.list()?;
            Ok::<_, String>((
                report.status,
                records
                    .into_iter()
                    .filter(|item| item.network == expected_network)
                    .collect::<Vec<_>>(),
            ))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.journal_request_id != request_id
                    || view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                {
                    return;
                }
                match result {
                    Ok((status, records)) => {
                        view.status = format!("Transaction status refreshed: {status:?}.");
                        view.journal = records;
                    }
                    Err(error) => view.status = format!("Could not refresh transaction: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_all_transactions(&mut self, cx: &mut Context<Self>) {
        let network = self.network;
        let network_name = if network == ckb_sdk::types::NetworkType::Mainnet {
            "mainnet"
        } else {
            "testnet"
        };
        let node_url = self.node_url.read(cx).value().to_string();
        let requested_url = node_url.clone();
        self.journal_request_id = self.journal_request_id.wrapping_add(1);
        let request_id = self.journal_request_id;
        self.status = "Refreshing local transaction statuses against the selected node...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let journal = Journal::open_local()?;
            let pending = journal.list()?.into_iter()
                .filter(|record| record.network == network_name)
                .collect::<Vec<_>>();
            if pending.len() > 100 {
                return Err("Batch status refresh supports at most 100 local transactions; refresh individual hashes first".into());
            }
            let source = TransactionStatusSource::connect(&node_url, network)
                .map_err(|error| error.to_string())?;
            let mut refreshed = 0usize;
            let mut failed = 0usize;
            for record in pending {
                match source.status(record.tx_hash.clone()) {
                    Ok(report) => {
                        if journal.update_status(&record.tx_hash, report.status, report.rejection_reason).is_ok() {
                            refreshed += 1;
                        } else {
                            failed += 1;
                        }
                    }
                    Err(_) => failed += 1,
                }
            }
            let records = journal.list()?.into_iter()
                .filter(|record| record.network == network_name)
                .collect::<Vec<_>>();
            Ok::<_, String>((records, refreshed, failed))
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.journal_request_id != request_id || view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str() {
                    return;
                }
                match result {
                    Ok((records, refreshed, failed)) => {
                        view.journal = records;
                        view.status = format!("Refreshed {refreshed} local transactions; {failed} could not be refreshed. Unknown does not prove a send failed.");
                    }
                    Err(error) => view.status = format!("Could not refresh local transactions: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn restore_descriptor_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(descriptor) = &self.descriptor else {
            self.status = "Load a public account descriptor first.".into();
            cx.notify();
            return;
        };
        match watch_address(descriptor) {
            Ok(address) => {
                self.address.update(cx, |input, cx| {
                    input.set_value(address, window, cx);
                });
                self.clear_results();
                self.status = "Showing the saved account address.".into();
            }
            Err(error) => self.status = error,
        }
        cx.notify();
    }

    fn show_next_receive_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            let descriptor = self
                .descriptor
                .as_ref()
                .ok_or("Load a public account first")?;
            descriptor
                .neuron_account()
                .map_err(|error| error.to_string())?
                .ok_or("This account has one address; use Show saved account address")?;
            let scan = self
                .discovery
                .as_ref()
                .ok_or("Scan the saved account first")?;
            let index = scan.next_receiving_index().ok_or(
                "Receiving scan is incomplete; increase the scan limit before choosing an address",
            )?;
            let address = descriptor
                .address(Branch::Receiving, index)
                .map_err(|error| error.to_string())?;
            Ok::<_, String>((index, address))
        })();
        match result {
            Ok((index, address)) => {
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.status = format!(
                    "Showing receiving address #{index}, unused at the last scan. Check for use by another wallet before sharing it."
                );
            }
            Err(error) => self.status = error,
        }
        cx.notify();
    }

    fn forget_descriptor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            let mut portfolio = self.portfolio.clone();
            portfolio.forget_selected()?;
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>(portfolio)
        })();
        match result {
            Ok(portfolio) => {
                self.descriptor = portfolio.selected_descriptor().cloned();
                if let Some(descriptor) = &self.descriptor {
                    self.network = descriptor.network().into();
                }
                self.portfolio = portfolio;
                let address = self
                    .descriptor
                    .as_ref()
                    .and_then(|d| watch_address(d).ok())
                    .unwrap_or_default();
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.show_saved_node_url(window, cx);
                self.clear_results();
                self.status = "Selected public account forgotten.".into();
            }
            Err(error) => self.status = format!("Could not forget saved public account: {error}"),
        }
        cx.notify();
    }

    fn check(&mut self, mode: ReadMode, cx: &mut Context<Self>) {
        let node_url = self.node_url.read(cx).value().to_string();
        let address = self.address.read(cx).value().to_string();
        let network = self.network;
        if matches!(mode, ReadMode::Assets) {
            self.selected_cells.clear();
        }
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        let requested_url = node_url.clone();
        let requested_address = address.clone();
        self.status = match mode {
            ReadMode::Balance => "Checking balance...",
            ReadMode::Assets => "Checking assets and live cells...",
            ReadMode::Acp => "Checking the owner's Anyone-Can-Pay cells...",
            ReadMode::History => "Checking committed history...",
            ReadMode::Dao => "Checking DAO positions...",
        }
        .into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            match mode {
                ReadMode::Balance => source
                    .address_balance(&address, 10_000)
                    .map(ReadResult::Balance)
                    .map_err(|error| error.to_string()),
                ReadMode::Assets => {
                    let inventory = source
                        .address_inventory(&address, 100)
                        .map_err(|error| error.to_string())?;
                    let network_name = if network == ckb_sdk::types::NetworkType::Mainnet {
                        "mainnet"
                    } else {
                        "testnet"
                    };
                    let protected = CellProtection::open_local()?.list(network_name)?;
                    Ok(ReadResult::Assets(inventory, protected))
                }
                ReadMode::Acp => {
                    let acp_address =
                        acp_address_for_standard(&address).map_err(|error| error.to_string())?;
                    let inventory = source
                        .address_inventory(&acp_address, 100)
                        .map_err(|error| error.to_string())?;
                    Ok(ReadResult::Acp(acp_address, inventory))
                }
                ReadMode::History => source
                    .address_history(&address, 10)
                    .map(ReadResult::History)
                    .map_err(|error| error.to_string()),
                ReadMode::Dao => source
                    .dao_positions(&address, 100)
                    .map(ReadResult::Dao)
                    .map_err(|error| error.to_string()),
            }
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.request_id != request_id {
                    return;
                }
                if view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                    || view.address.read(cx).value().as_ref() != requested_address.as_str()
                {
                    view.status = "Inputs changed. Run a new check.".into();
                    view.balance = None;
                    view.assets = None;
                    view.acp_assets = None;
                    view.protected_cells.clear();
                    view.selected_cells.clear();
                    view.history = None;
                    view.dao = None;
                    view.discovery = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(ReadResult::Balance(balance)) => {
                        view.balance = Some(balance);
                        view.status =
                            "Balance loaded. DAO and asset cells are shown separately.".into();
                    }
                    Ok(ReadResult::Assets(assets, protected)) => {
                        view.assets = Some(assets);
                        view.protected_cells = protected;
                        view.status =
                            "Assets and cells loaded from one checked indexer tip.".into();
                    }
                    Ok(ReadResult::Acp(address, assets)) => {
                        view.acp_assets = Some((address, assets));
                        view.status =
                            "Anyone-Can-Pay cells loaded from one checked indexer tip.".into();
                    }
                    Ok(ReadResult::History(history)) => {
                        view.history = Some(history);
                        view.status =
                            "Committed history loaded. Pending transactions are not shown.".into();
                    }
                    Ok(ReadResult::Dao(dao)) => {
                        view.dao = Some(dao);
                        view.status =
                            "DAO positions loaded. Compensation is not calculated yet.".into();
                    }
                    Err(error) => view.status = error,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn scan_account(&mut self, cx: &mut Context<Self>) {
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Load a public account descriptor first.".into();
            cx.notify();
            return;
        };
        let account = match descriptor.neuron_account() {
            Ok(Some(account)) => account,
            Ok(None) => {
                self.status = "This account has one address. Use Check balance.".into();
                cx.notify();
                return;
            }
            Err(error) => {
                self.status = error.to_string();
                cx.notify();
                return;
            }
        };
        let node_url = self.node_url.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.status = "Scanning receiving and change addresses...".into();
        cx.notify();
        let requested_url = node_url.clone();
        let work = cx.background_executor().spawn(async move {
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            neuron_core::discover_account(&account, &source, network, DiscoveryOptions::default())
                .map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.request_id != request_id {
                    return;
                }
                if view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                {
                    view.status = "Inputs changed. Run a new scan.".into();
                    view.discovery = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(report) => {
                        view.status = if report.complete() {
                            "Account scan complete for a 20-address gap on both branches.".into()
                        } else {
                            "Address cap reached before the 20-address gap. This scan is incomplete.".into()
                        };
                        view.discovery = Some(report);
                    }
                    Err(error) => view.status = error,
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_account_history(&mut self, cx: &mut Context<Self>) {
        let Some(report) = &self.discovery else {
            self.status = "Scan the saved account before checking account history.".into();
            cx.notify();
            return;
        };
        if !report.complete() {
            self.status = "Complete the account scan before checking account history.".into();
            cx.notify();
            return;
        }
        let addresses = report
            .receiving
            .used
            .iter()
            .chain(&report.change.used)
            .map(|used| used.address.clone())
            .collect::<Vec<_>>();
        if addresses.len() > 100 {
            self.status = "Account history preview supports up to 100 discovered addresses.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.status = "Checking history across discovered account addresses...".into();
        cx.notify();
        let requested_url = node_url.clone();
        let work = cx.background_executor().spawn(async move {
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            let histories = addresses
                .iter()
                .map(|address| {
                    source
                        .address_history(address, 100)
                        .map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            merge_account_history(&histories, 100).map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.request_id != request_id
                    || view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                {
                    return;
                }
                match result {
                    Ok(history) => {
                        view.status = if history.complete {
                            "Account history loaded across discovered addresses; tips are non-atomic.".into()
                        } else {
                            "Account history reached its preview limit; results are incomplete.".into()
                        };
                        view.account_history = Some(history);
                    }
                    Err(error) => view.status = format!("Could not load account history: {error}"),
                }
                cx.notify();
            });
        }).detach();
    }

    fn check_fee_quote(&mut self, cx: &mut Context<Self>) {
        let node_url = self.node_url.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.status = "Checking node fee rates...".into();
        cx.notify();
        let requested_url = node_url.clone();
        let work = cx
            .background_executor()
            .spawn(async move { fee_quote(&node_url, network).map_err(|error| error.to_string()) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.request_id != request_id
                    || view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                {
                    return;
                }
                match result {
                    Ok(quote) => {
                        view.fee_quote = Some(quote);
                        view.status =
                            "Node fee rates loaded. A baseline does not guarantee inclusion."
                                .into();
                    }
                    Err(error) => view.status = format!("Could not load fee rates: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_account_dao(&mut self, cx: &mut Context<Self>) {
        let Some(report) = &self.discovery else {
            self.status = "Scan the saved account before checking account DAO positions.".into();
            cx.notify();
            return;
        };
        if !report.complete() {
            self.status = "Complete the account scan before checking DAO positions.".into();
            cx.notify();
            return;
        }
        let addresses = report
            .receiving
            .used
            .iter()
            .chain(&report.change.used)
            .map(|used| used.address.clone())
            .collect::<Vec<_>>();
        if addresses.len() > 100 {
            self.status = "Account DAO preview supports up to 100 discovered addresses.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.status = "Checking DAO positions across discovered account addresses...".into();
        cx.notify();
        let requested_url = node_url.clone();
        let work = cx.background_executor().spawn(async move {
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            let positions = addresses
                .iter()
                .map(|address| {
                    source
                        .dao_positions(address, 100)
                        .map(|result| (address.clone(), result))
                        .map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            merge_account_dao(&positions, 100).map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.request_id != request_id
                    || view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                {
                    return;
                }
                match result {
                    Ok(dao) => {
                        view.account_dao = Some(dao);
                        view.status =
                            "Account DAO positions loaded; indexer tips are non-atomic.".into();
                    }
                    Err(error) => {
                        view.status = format!("Could not load account DAO positions: {error}")
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn check_account_assets(&mut self, cx: &mut Context<Self>) {
        let Some(report) = &self.discovery else {
            self.status = "Scan the saved account before checking account assets.".into();
            cx.notify();
            return;
        };
        if !report.complete() {
            self.status = "Complete the account scan before checking account assets.".into();
            cx.notify();
            return;
        }
        let addresses = report
            .receiving
            .used
            .iter()
            .chain(&report.change.used)
            .map(|used| used.address.clone())
            .collect::<Vec<_>>();
        if addresses.len() > 100 {
            self.status = "Account asset preview supports up to 100 discovered addresses.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        self.status = "Checking assets across discovered account addresses...".into();
        cx.notify();
        let requested_url = node_url.clone();
        let work = cx.background_executor().spawn(async move {
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            let inventories = addresses
                .iter()
                .map(|address| {
                    source
                        .address_inventory(address, 100)
                        .map_err(|error| error.to_string())
                })
                .collect::<Result<Vec<_>, _>>()?;
            merge_account_inventories(&inventories).map_err(|error| error.to_string())
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                if view.request_id != request_id
                    || view.network != network
                    || view.node_url.read(cx).value().as_ref() != requested_url.as_str()
                {
                    return;
                }
                match result {
                    Ok(inventory) => {
                        view.account_inventory = Some(inventory);
                        view.status = "Account assets loaded; indexer tips are non-atomic.".into();
                    }
                    Err(error) => view.status = format!("Could not load account assets: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    Overview,
    Accounts,
    Keys,
    Send,
    Assets,
    Dao,
    History,
    Messages,
    Settings,
}

impl Section {
    const ALL: [Section; 9] = [
        Section::Overview,
        Section::Accounts,
        Section::Keys,
        Section::Send,
        Section::Assets,
        Section::Dao,
        Section::History,
        Section::Messages,
        Section::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Accounts => "Accounts",
            Self::Keys => "Keys & recovery",
            Self::Send => "Send",
            Self::Assets => "Assets & cells",
            Self::Dao => "Nervos DAO",
            Self::History => "History",
            Self::Messages => "Messages",
            Self::Settings => "Settings",
        }
    }

    fn heading(self) -> &'static str {
        match self {
            Self::Overview => {
                "Balance, account summary, and the current status of the last action."
            }
            Self::Accounts => "Load, switch, scan, and derive watch-only Neuron accounts.",
            Self::Keys => {
                "Create or import encrypted vaults and check an independent backup. Testnet only."
            }
            Self::Send => {
                "Plan an unsigned package, review and sign it, then submit it to a testnet node."
            }
            Self::Assets => {
                "Token balances, live cells, local protection, and exact input selection."
            }
            Self::Dao => "Read Nervos DAO positions per address and across the saved account.",
            Self::History => "Committed history and locally submitted transactions.",
            Self::Messages => "Sign and verify Neuron personal messages.",
            Self::Settings => "Network, full-node RPC, and fee baseline.",
        }
    }
}

fn info_lines(lines: Vec<String>) -> AnyElement {
    v_flex()
        .gap_1()
        .children(lines.into_iter().map(|line| Label::new(line).text_sm()))
        .into_any_element()
}

fn field(label: impl Into<SharedString>, input: impl IntoElement) -> AnyElement {
    v_flex()
        .gap_1()
        .child(Label::new(label).text_xs())
        .child(input)
        .into_any_element()
}

fn hint(text: impl Into<SharedString>) -> AnyElement {
    Label::new(text).text_xs().into_any_element()
}

fn card(id: &'static str, title: impl Into<SharedString>, children: Vec<AnyElement>) -> AnyElement {
    GroupBox::new()
        .id(id)
        .outline()
        .title(Label::new(title).text_sm())
        .children(children)
        .into_any_element()
}

impl AppView {
    fn account_kind(&self) -> Option<&'static str> {
        self.descriptor
            .as_ref()
            .map(|descriptor| match descriptor.recovery_requirement() {
                RecoveryRequirement::NeuronMnemonicOrMasterKey => "Neuron mnemonic / master key",
                RecoveryRequirement::SeparatePostQuantumSecretKey => "post-quantum key",
                RecoveryRequirement::MultisigSignerKeysAndPolicy => "multisig policy",
                RecoveryRequirement::LedgerDeviceOrRecoveryPhrase => "Ledger hardware",
            })
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut buttons = Vec::new();
        for section in Section::ALL {
            let selected = self.section == section;
            let button = Button::new(format!("section-{section:?}"))
                .w_full()
                .label(section.label())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.section = section;
                    cx.notify();
                }));
            buttons.push(if selected {
                button.primary().into_any_element()
            } else {
                button.ghost().into_any_element()
            });
        }
        let account = self.descriptor.as_ref().map(|descriptor| {
            let address = watch_address(descriptor).unwrap_or_default();
            let short = if address.len() > 20 {
                format!("{}…{}", &address[..10], &address[address.len() - 8..])
            } else {
                address
            };
            (
                format!(
                    "{} · {:?}",
                    self.account_kind().unwrap_or("account"),
                    descriptor.network()
                ),
                short,
            )
        });
        v_flex()
            .w(px(216.0))
            .h_full()
            .flex_shrink_0()
            .gap_1()
            .p_3()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .child(Label::new("Neuron Rust"))
            .child(
                Label::new("development preview · testnet only")
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(div().h(px(12.0)))
            .children(buttons)
            .child(div().flex_1())
            .child(
                Label::new(
                    account
                        .as_ref()
                        .map(|(kind, _)| kind.clone())
                        .unwrap_or_else(|| "No saved account selected".to_owned()),
                )
                .text_xs()
                .text_color(cx.theme().muted_foreground),
            )
            .child(
                Label::new(
                    account
                        .map(|(_, address)| address)
                        .unwrap_or_else(|| "Load a descriptor in Accounts".to_owned()),
                )
                .text_xs()
                .text_color(cx.theme().muted_foreground),
            )
            .into_any_element()
    }

    fn render_overview(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut lines = Vec::new();
        if let Some(kind) = self.account_kind() {
            lines.push(format!("Saved account: {kind}"));
        }
        if let Some(balance) = self.balance {
            lines.push(format!("Plain CKB: {} shannons", balance.plain_shannons));
            lines.push(format!("DAO capacity: {} shannons", balance.dao_shannons));
            lines.push(format!("Typed cells: {} shannons", balance.typed_shannons));
            lines.push(format!("Data cells: {} shannons", balance.data_shannons));
            lines.push(format!(
                "Total: {} shannons across {} cells · indexer block {}",
                balance.total_shannons, balance.live_cells, balance.indexer_tip
            ));
        }
        if let Some(assets) = &self.account_inventory {
            lines.push(format!(
                "Account assets: {} shannons across {} used addresses · {} token types (tips {:?}–{:?}; non-atomic)",
                assets.live_capacity_shannons,
                assets.queried_addresses,
                assets.tokens.len(),
                assets.indexer_tip_min,
                assets.indexer_tip_max
            ));
        }
        if let Some(discovery) = &self.discovery {
            lines.push(format!(
                "Observed live capacity (non-atomic): {} shannons · {} receiving and {} change addresses used",
                discovery.live_capacity_shannons,
                discovery.receiving.used.len(),
                discovery.change.used.len()
            ));
        }
        if let Some(quote) = &self.fee_quote {
            lines.push(format!(
                "Fee baseline: {} shannons/kilo · node minimum {} · recent median {} (pool block {})",
                quote.baseline_shannons_per_kilo,
                quote.node_minimum_shannons_per_kilo,
                quote
                    .recent_median_shannons_per_kilo
                    .map_or("unavailable".into(), |rate| rate.to_string()),
                quote.pool_tip
            ));
        }
        let mut summary = vec![
            Label::new("Address").text_xs().into_any_element(),
            Input::new(&self.address).id("address").into_any_element(),
            hint("Checks in Assets, DAO, and History read this exact address."),
        ];
        if lines.is_empty() {
            summary.push(hint(
                "Run a check to load a balance for the current address.",
            ));
        } else {
            summary.push(info_lines(lines));
        }
        summary.push(
            Button::new("check-balance")
                .primary()
                .label("Check balance")
                .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Balance, cx)))
                .into_any_element(),
        );
        let next_steps = vec![
            hint("Send plans a transaction, signs it with a vault, and submits it."),
            hint("Assets lists tokens and live cells, and controls local protection."),
            hint("Keys & recovery creates or imports encrypted testnet vaults."),
        ];
        v_flex()
            .gap_4()
            .child(card("overview-account", "Current account", summary))
            .child(card("overview-next", "Where to go next", next_steps))
            .into_any_element()
    }

    fn render_accounts(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let account_buttons = self
            .portfolio
            .accounts()
            .iter()
            .enumerate()
            .map(|(index, descriptor)| {
                let address = watch_address(descriptor).unwrap_or_default();
                let short_address = if address.len() > 18 {
                    format!("{}…{}", &address[..8], &address[address.len() - 8..])
                } else {
                    address
                };
                let label = format!(
                    "{} Account {} · {:?} · {}",
                    if self.portfolio.selected_index() == Some(index) {
                        "Selected"
                    } else {
                        "Switch to"
                    },
                    index + 1,
                    descriptor.network(),
                    short_address
                );
                Button::new(format!("select-account-{index}"))
                    .label(label)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.select_account(index, window, cx)
                    }))
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        let mut saved = vec![
            hint("Public descriptors only. Switching an account never unlocks a vault."),
            v_flex()
                .gap_2()
                .children(account_buttons)
                .into_any_element(),
            field(
                "Public account descriptor file",
                Input::new(&self.descriptor_path).id("descriptor-path"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("load-descriptor")
                        .primary()
                        .label("Load public account")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.load_descriptor(window, cx)),
                        ),
                )
                .child(
                    Button::new("saved-account-address")
                        .label("Show saved address")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.restore_descriptor_address(window, cx)
                        })),
                )
                .child(
                    Button::new("forget-descriptor")
                        .label("Forget selected account")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.forget_descriptor(window, cx)),
                        ),
                )
                .into_any_element(),
        ];

        let mut scan = vec![
            hint("A scan needs a synced full node. It reports an explicit completeness result."),
            h_flex()
                .gap_2()
                .child(
                    Button::new("scan-account")
                        .primary()
                        .label("Scan saved account")
                        .on_click(cx.listener(|view, _, _, cx| view.scan_account(cx))),
                )
                .child(
                    Button::new("next-receive-address")
                        .label("Show next receiving address")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.show_next_receive_address(window, cx)
                        })),
                )
                .into_any_element(),
        ];
        if let Some(discovery) = &self.discovery {
            let lines = discovery
                .receiving
                .used
                .iter()
                .chain(&discovery.change.used)
                .map(|address| {
                    format!(
                        "{:?} #{}: {} · {} shannons",
                        address.branch,
                        address.index,
                        address.address,
                        address.live_capacity_shannons
                    )
                })
                .collect::<Vec<_>>();
            scan.push(info_lines(lines));
        }
        saved.push(card("accounts-scan", "Scan and derive addresses", scan));

        v_flex()
            .gap_4()
            .child(card("accounts-saved", "Saved accounts", saved))
            .into_any_element()
    }

    fn render_keys(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mnemonic = vec![
            hint("Creates or imports a 24-word phrase into a new encrypted vault."),
            field(
                "New vault file (absolute path)",
                Input::new(&self.import_vault_path).id("import-vault-path"),
            ),
            field(
                "Recovery phrase",
                Input::new(&self.import_phrase).id("import-phrase"),
            ),
            field(
                "New password",
                Input::new(&self.import_password).id("import-password"),
            ),
            field(
                "Confirm vault password",
                Input::new(&self.import_password_confirm).id("import-password-confirm"),
            ),
        ];
        let legacy = vec![
            hint("Copies a Neuron keystore into a separate vault; the source file is untouched."),
            field(
                "Original keystore file",
                Input::new(&self.legacy_source_path).id("legacy-source-path"),
            ),
            field(
                "Original keystore password",
                Input::new(&self.legacy_source_password).id("legacy-source-password"),
            ),
            field(
                "New master-key vault file",
                Input::new(&self.legacy_vault_path).id("legacy-vault-path"),
            ),
            field(
                "New vault password",
                Input::new(&self.legacy_new_password).id("legacy-new-password"),
            ),
            field(
                "Confirm new vault password",
                Input::new(&self.legacy_new_password_confirm).id("legacy-new-password-confirm"),
            ),
        ];
        let post_quantum = vec![
            hint("The post-quantum key is independent of a mnemonic. Back up its recovery key."),
            field(
                "New post-quantum vault file",
                Input::new(&self.pq_vault_path).id("pq-vault-path"),
            ),
            field(
                "Offline recovery key",
                Input::new(&self.pq_recovery_key).id("pq-recovery-key"),
            ),
            field(
                "New password",
                Input::new(&self.pq_password).id("pq-password"),
            ),
            field(
                "Confirm password",
                Input::new(&self.pq_password_confirm).id("pq-password-confirm"),
            ),
        ];
        let backup = vec![
            hint("Unlocks a copied vault and compares it with the selected public account."),
            field(
                "Backup vault file",
                Input::new(&self.recovery_vault_path).id("recovery-vault-path"),
            ),
            field(
                "Backup vault password",
                Input::new(&self.recovery_password).id("recovery-password"),
            ),
        ];
        v_flex()
            .gap_4()
            .child(card(
                "keys-mnemonic",
                "Mnemonic vault",
                mnemonic
                    .into_iter()
                    .chain([h_flex()
                        .gap_2()
                        .child(
                            Button::new("import-mnemonic")
                                .primary()
                                .label("Import phrase")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.import_mnemonic(window, cx)
                                })),
                        )
                        .child(
                            Button::new("generate-mnemonic")
                                .label("Create new phrase")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.generate_mnemonic(window, cx)
                                })),
                        )
                        .into_any_element()])
                    .collect(),
            ))
            .child(card(
                "keys-keystore",
                "Neuron keystore",
                legacy
                    .into_iter()
                    .chain([Button::new("import-legacy-keystore")
                        .primary()
                        .label("Import keystore")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.import_legacy_keystore(window, cx)
                        }))
                        .into_any_element()])
                    .collect(),
            ))
            .child(card(
                "keys-pq",
                "Post-quantum key",
                post_quantum
                    .into_iter()
                    .chain([h_flex()
                        .gap_2()
                        .child(
                            Button::new("import-pq-key")
                                .primary()
                                .label("Restore from recovery key")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.import_post_quantum_key(window, cx)
                                })),
                        )
                        .child(
                            Button::new("generate-pq-key")
                                .label("Create new key")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.generate_post_quantum_key(window, cx)
                                })),
                        )
                        .into_any_element()])
                    .collect(),
            ))
            .child(card(
                "keys-backup",
                "Backup check",
                backup
                    .into_iter()
                    .chain([Button::new("check-backup-recovery")
                        .primary()
                        .label("Check backup recovery")
                        .on_click(
                            cx.listener(|view, _, window, cx| {
                                view.check_backup_recovery(window, cx)
                            }),
                        )
                        .into_any_element()])
                    .collect(),
            ))
            .into_any_element()
    }

    fn render_send(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let post_quantum_receiver_buttons = self
            .portfolio
            .accounts()
            .iter()
            .enumerate()
            .filter_map(|(index, descriptor)| {
                if !matches!(
                    descriptor.recovery_requirement(),
                    RecoveryRequirement::SeparatePostQuantumSecretKey
                ) || descriptor.network() != neuron_core::DescriptorNetwork::Testnet
                {
                    return None;
                }
                let receiver = descriptor.post_quantum_address().ok()?;
                Some(
                    Button::new(format!("pq-receiver-{index}"))
                        .label(format!(
                            "Use saved post-quantum account {} as receiver",
                            index + 1
                        ))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.send_receiver.update(cx, |input, cx| {
                                input.set_value(receiver.clone(), window, cx)
                            });
                            view.status = "Post-quantum receiver copied into the transfer planner. Confirm its recovery backup before sending.".into();
                            cx.notify();
                        }))
                        .into_any_element(),
                )
            })
            .collect::<Vec<_>>();

        let mut ckb = vec![
            hint(
                "Plans one exact-amount or send-all transfer from one address. It never broadcasts.",
            ),
            h_flex()
                .gap_2()
                .child(Label::new(format!("Sender branch: {:?}", self.send_branch)).text_xs())
                .child(
                    Button::new("send-branch")
                        .label("Switch branch")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.send_branch = match view.send_branch {
                                Branch::Receiving => Branch::Change,
                                Branch::Change => Branch::Receiving,
                            };
                            view.plan_review = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            field(
                "Sender address index",
                Input::new(&self.send_index).id("send-index"),
            ),
            field(
                "Receiver address",
                Input::new(&self.send_receiver).id("send-receiver"),
            ),
            field(
                "Amount in shannons (100,000,000 = 1 CKB)",
                Input::new(&self.send_amount).id("send-amount"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Label::new(format!(
                        "Send all mature plain cells: {}",
                        if self.send_all { "On" } else { "Off" }
                    ))
                    .text_xs(),
                )
                .child(
                    Button::new("send-all-toggle")
                        .label("Toggle send all")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.send_all = !view.send_all;
                            view.plan_review = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            field(
                "Fee rate in shannons per 1,000 bytes",
                Input::new(&self.send_fee_rate).id("send-fee-rate"),
            ),
            field(
                "New unsigned package file (absolute path)",
                Input::new(&self.send_package_path).id("send-package-path"),
            ),
        ];
        if !post_quantum_receiver_buttons.is_empty() {
            ckb.push(
                Label::new("Saved post-quantum receivers")
                    .text_xs()
                    .into_any_element(),
            );
            ckb.push(
                v_flex()
                    .gap_1()
                    .children(post_quantum_receiver_buttons)
                    .into_any_element(),
            );
        }
        ckb.push(
            h_flex()
                .gap_2()
                .child(
                    Button::new("plan-plain-send")
                        .primary()
                        .label("Save unsigned CKB package")
                        .on_click(cx.listener(|view, _, _, cx| view.plan_plain_send(cx))),
                )
                .child(
                    Button::new("plan-pq-send")
                        .label("Save post-quantum package")
                        .on_click(cx.listener(|view, _, _, cx| view.plan_post_quantum_send(cx))),
                )
                .into_any_element(),
        );

        let token = vec![
            hint("Moves basic sUDT or xUDT units from one standard address into a portable package."),
            h_flex()
                .gap_2()
                .child(
                    Label::new(format!(
                        "Token standard: {}",
                        if self.token_sudt { "sUDT" } else { "basic xUDT" }
                    ))
                    .text_xs(),
                )
                .child(
                    Button::new("token-standard")
                        .label("Switch standard")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.token_sudt = !view.token_sudt;
                            view.token_review = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
            field(
                "Token type args in hex",
                Input::new(&self.token_type_args).id("token-type-args"),
            ),
            field(
                "Receiver address",
                Input::new(&self.token_receiver).id("token-receiver"),
            ),
            Button::new("token-receiver-from-scan")
                .label("Use next scanned receiving address")
                .on_click(cx.listener(|view, _, window, cx| {
                    let next = view
                        .discovery
                        .as_ref()
                        .and_then(|report| report.next_receiving_index())
                        .and_then(|index| {
                            view.descriptor.as_ref().and_then(|descriptor| {
                                descriptor.address(Branch::Receiving, index).ok()
                            })
                        });
                    match next {
                        Some(address) => {
                            view.token_receiver
                                .update(cx, |input, cx| input.set_value(address, window, cx));
                            view.status = "Copied the scan-derived receiving address. Confirm it is unused for this token.".into();
                        }
                        None => {
                            view.status = "Run a complete account scan before using a scan-derived receiving address.".into();
                        }
                    }
                    cx.notify();
                }))
                .into_any_element(),
            field(
                "Token units (unsigned decimal, no leading zeros)",
                Input::new(&self.token_amount).id("token-amount"),
            ),
            field(
                "Sender address index",
                Input::new(&self.token_index).id("token-index"),
            ),
            field(
                "Fee rate in shannons per 1,000 bytes",
                Input::new(&self.token_fee_rate).id("token-fee-rate"),
            ),
            field(
                "New unsigned token package file",
                Input::new(&self.token_package_path).id("token-package-path"),
            ),
            Button::new("plan-token-send")
                .primary()
                .label("Save unsigned token package")
                .on_click(cx.listener(|view, _, _, cx| view.plan_token_send(cx)))
                .into_any_element(),
        ];

        let mut sign_ckb = vec![
            hint(
                "Verify the package file, inspect it with the CLI, then type SIGN. Nothing is broadcast.",
            ),
            field(
                "Unsigned package file",
                Input::new(&self.offline_unsigned_path).id("offline-unsigned-path"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("load-unsigned-package")
                        .label("Verify CKB package")
                        .on_click(cx.listener(|view, _, _, cx| view.load_unsigned_package(cx))),
                )
                .child(
                    Button::new("load-pq-unsigned-package")
                        .label("Verify post-quantum package")
                        .on_click(
                            cx.listener(|view, _, _, cx| view.load_post_quantum_unsigned(cx)),
                        ),
                )
                .into_any_element(),
            field(
                "Signer vault file",
                Input::new(&self.offline_vault_path).id("offline-vault-path"),
            ),
            field(
                "New signed package file",
                Input::new(&self.offline_signed_path).id("offline-signed-path"),
            ),
            field(
                "Vault password",
                Input::new(&self.offline_password).id("offline-password"),
            ),
            field(
                "Type SIGN after reviewing the package",
                Input::new(&self.offline_confirm).id("offline-confirm"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("sign-loaded-package")
                        .primary()
                        .label("Sign CKB package")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.sign_loaded_package(window, cx)),
                        ),
                )
                .child(
                    Button::new("sign-loaded-pq-package")
                        .label("Sign post-quantum package")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.sign_loaded_post_quantum(window, cx)
                        })),
                )
                .into_any_element(),
        ];

        let sign_token = vec![
            hint("Token packages use their own vault and output file; nothing is broadcast here."),
            field(
                "Unsigned token package file",
                Input::new(&self.token_load_path).id("token-load-path"),
            ),
            Button::new("load-token-package")
                .label("Verify token package")
                .on_click(cx.listener(|view, _, _, cx| view.load_token_package(cx)))
                .into_any_element(),
            field(
                "Token signer vault file",
                Input::new(&self.token_vault_path).id("token-vault-path"),
            ),
            field(
                "Token signed package file",
                Input::new(&self.token_signed_path).id("token-signed-path"),
            ),
            field(
                "Token vault password",
                Input::new(&self.token_password).id("token-password"),
            ),
            field(
                "Type SIGN after reviewing the token package",
                Input::new(&self.token_confirm).id("token-confirm"),
            ),
            Button::new("sign-loaded-token")
                .primary()
                .label("Sign token package")
                .on_click(cx.listener(|view, _, window, cx| view.sign_loaded_token(window, cx)))
                .into_any_element(),
        ];

        let submit_ckb = vec![
            hint(
                "Re-verifies the signed package, validates it on the node, records the hash, then broadcasts.",
            ),
            field(
                "Signed package file",
                Input::new(&self.submit_signed_path).id("submit-signed-path"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("load-signed-package")
                        .label("Verify CKB package")
                        .on_click(cx.listener(|view, _, _, cx| view.load_signed_package(cx))),
                )
                .child(
                    Button::new("load-signed-pq-package")
                        .label("Verify post-quantum package")
                        .on_click(cx.listener(|view, _, _, cx| view.load_post_quantum_signed(cx))),
                )
                .into_any_element(),
            field(
                "Type SEND to submit to the selected testnet node",
                Input::new(&self.submit_confirm).id("submit-confirm"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("submit-loaded-package")
                        .primary()
                        .label("Submit CKB transaction")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.submit_loaded_package(window, cx)
                        })),
                )
                .child(
                    Button::new("submit-loaded-pq-package")
                        .label("Submit post-quantum transaction")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.submit_loaded_post_quantum(window, cx)
                        })),
                )
                .into_any_element(),
        ];

        let submit_token = vec![
            hint("Uses the signed token file from the token signing card above."),
            Button::new("load-signed-token")
                .label("Verify signed token package")
                .on_click(cx.listener(|view, _, _, cx| view.load_signed_token(cx)))
                .into_any_element(),
            field(
                "Type SEND to submit the token transaction",
                Input::new(&self.token_submit_confirm).id("token-submit-confirm"),
            ),
            Button::new("submit-loaded-token")
                .primary()
                .label("Submit token transaction")
                .on_click(cx.listener(|view, _, window, cx| view.submit_loaded_token(window, cx)))
                .into_any_element(),
        ];

        let lines = self.package_lines();
        if !lines.is_empty() {
            sign_ckb.insert(0, info_lines(lines));
        }

        v_flex()
            .gap_4()
            .child(card("send-plan-ckb", "Plan a CKB transfer", ckb))
            .child(card("send-plan-token", "Plan a token transfer", token))
            .child(card(
                "send-sign-ckb",
                "Review and sign · CKB and post-quantum",
                sign_ckb,
            ))
            .child(card(
                "send-sign-token",
                "Review and sign · token",
                sign_token,
            ))
            .child(card(
                "send-submit-ckb",
                "Submit · CKB and post-quantum",
                submit_ckb,
            ))
            .child(card("send-submit-token", "Submit · token", submit_token))
            .into_any_element()
    }

    fn package_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some((review, path)) = &self.plan_review {
            lines.push(format!("Unsigned package: {path}"));
            lines.push(format!(
                "Sender: {} · {:?} #{} · receiver: {}",
                review.sender, review.sender_branch, review.sender_index, review.receiver
            ));
            lines.push(format!(
                "Amount {} shannons · fee {} shannons · {} inputs · {} outputs · hash {:#x}",
                review.amount_shannons,
                review.fee_shannons,
                review.input_count,
                review.output_count,
                review.transaction_hash
            ));
        }
        if let Some((review, path)) = &self.pq_plan_review {
            lines.push(format!("Unsigned post-quantum package: {path}"));
            lines.push(format!(
                "Sender: {} · receiver: {} · amount {} shannons · fee {} shannons · {} inputs · hash {:#x}",
                review.sender,
                review.receiver,
                review.amount_shannons,
                review.fee_shannons,
                review.input_count,
                review.transaction_hash
            ));
        }
        if let Some((review, path)) = &self.token_review {
            lines.push(format!(
                "Unsigned {} token package: {path}",
                review.standard.label()
            ));
            lines.push(format!(
                "Token sender: {} · {:?} #{} · receiver: {}",
                review.sender, review.sender_branch, review.sender_index, review.receiver
            ));
            lines.push(format!(
                "Token amount {} · type args 0x{} · fee {} shannons · {} token inputs · {} outputs · hash {:#x}",
                review.amount,
                review.type_args,
                review.fee_shannons,
                review.token_input_count,
                review.output_count,
                review.transaction_hash
            ));
        }
        if let Some((_, review)) = &self.loaded_package {
            lines.push(format!(
                "Loaded CKB package: {} → {} · {} shannons · fee {} · {} inputs · hash {:#x}",
                review.sender,
                review.receiver,
                review.amount_shannons,
                review.fee_shannons,
                review.input_count,
                review.transaction_hash
            ));
        }
        if let Some((_, review)) = &self.loaded_pq_unsigned {
            lines.push(format!(
                "Loaded post-quantum package: {} → {} · {} shannons · fee {} · hash {:#x}",
                review.sender,
                review.receiver,
                review.amount_shannons,
                review.fee_shannons,
                review.transaction_hash
            ));
        }
        if let Some((_, review)) = &self.token_loaded {
            lines.push(format!(
                "Loaded {} token package: {} → {} · {} units · fee {} · {} token inputs · hash {:#x}",
                review.standard.label(),
                review.sender,
                review.receiver,
                review.amount,
                review.fee_shannons,
                review.token_input_count,
                review.transaction_hash
            ));
        }
        if let Some((hash, path)) = &self.signed_result {
            lines.push(format!("Signed package: {path} · transaction hash {hash}"));
        }
        if let Some((hash, path)) = &self.token_signed_result {
            lines.push(format!(
                "Signed token package: {path} · transaction hash {hash}"
            ));
        }
        if let Some((_, review)) = &self.loaded_signed {
            lines.push(format!(
                "Ready to submit: {} → {} · {} shannons · fee {} · {} inputs · {} outputs · hash {:#x}",
                review.sender,
                review.receiver,
                review.amount_shannons,
                review.fee_shannons,
                review.input_count,
                review.output_count,
                review.transaction_hash
            ));
        }
        if let Some((_, review)) = &self.loaded_pq_signed {
            lines.push(format!(
                "Ready to submit post-quantum package: {} → {} · {} shannons · fee {} · hash {:#x}",
                review.sender,
                review.receiver,
                review.amount_shannons,
                review.fee_shannons,
                review.transaction_hash
            ));
        }
        if let Some((_, review)) = &self.token_loaded_signed {
            lines.push(format!(
                "Ready to submit token package: {} → {} · {} units · fee {} · hash {:#x}",
                review.sender,
                review.receiver,
                review.amount,
                review.fee_shannons,
                review.transaction_hash
            ));
        }
        if let Some(hash) = &self.submitted_hash {
            lines.push(format!("Submitted testnet transaction: {hash}"));
        }
        if let Some(hash) = &self.token_submitted_hash {
            lines.push(format!("Submitted token transaction: {hash}"));
        }
        lines
    }

    fn render_assets(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current_address = self.address.read(cx).value().to_string();
        let owns_current_address = self
            .descriptor
            .as_ref()
            .and_then(|descriptor| watch_address(descriptor).ok())
            .is_some_and(|address| address == current_address);
        let cell_buttons = if owns_current_address {
            self.assets
                .as_ref()
                .map(|assets| {
                    assets
                        .cells
                        .iter()
                        .enumerate()
                        .flat_map(|(position, cell)| {
                            let hash = cell.out_point.tx_hash.clone();
                            let index = cell.out_point.index.value();
                            let protected = self
                                .protected_cells
                                .iter()
                                .any(|entry| entry.tx_hash == hash && entry.index == index);
                            let mut actions = vec![
                                Button::new(format!("cell-protection-{position}"))
                                    .label(format!(
                                        "{} {:#x}:{}",
                                        if protected { "Unprotect" } else { "Protect" },
                                        hash,
                                        index
                                    ))
                                    .on_click(cx.listener(move |view, _, _, cx| {
                                        view.update_cell_protection(
                                            hash.clone(),
                                            index,
                                            !protected,
                                            cx,
                                        )
                                    }))
                                    .into_any_element(),
                            ];
                            if matches!(cell.category, neuron_core::CellKind::Plain) && !protected {
                                let point = OutPoint::from(cell.out_point.clone());
                                let selected = self.selected_cells.contains(&point);
                                actions.push(
                                    Button::new(format!("cell-selection-{position}"))
                                        .label(format!(
                                            "{} {:#x}:{} for next plan",
                                            if selected { "Remove" } else { "Select" },
                                            cell.out_point.tx_hash,
                                            index
                                        ))
                                        .on_click(cx.listener(move |view, _, _, cx| {
                                            view.toggle_selected_cell(point.clone(), cx)
                                        }))
                                        .into_any_element(),
                                );
                            }
                            actions
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        let mut read = vec![
            hint("Reads the address above for the asset views, or the whole saved account below."),
            h_flex()
                .gap_2()
                .child(
                    Button::new("check-assets")
                        .primary()
                        .label("Check assets and cells")
                        .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Assets, cx))),
                )
                .child(
                    Button::new("check-acp")
                        .label("Check Anyone-Can-Pay cells")
                        .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Acp, cx))),
                )
                .child(
                    Button::new("check-account-assets")
                        .label("Check saved account assets")
                        .on_click(cx.listener(|view, _, _, cx| view.check_account_assets(cx))),
                )
                .into_any_element(),
        ];
        let mut lines = Vec::new();
        if let Some(assets) = &self.assets {
            lines.push(format!(
                "Recognized token types: {} · unknown typed cells: {} · live cells: {} · indexer block {}",
                assets.tokens.len(),
                assets.unrecognized_typed_cells,
                assets.balance.live_cells,
                assets.balance.indexer_tip
            ));
            for token in &assets.tokens {
                lines.push(format!(
                    "{:?}: {} units in {} cells · type args {:?}",
                    token.kind, token.amount, token.live_cells, token.type_script.args
                ));
            }
            for cell in &assets.cells {
                let protection = self.protected_cells.iter().find(|entry| {
                    entry.tx_hash == cell.out_point.tx_hash
                        && entry.index == cell.out_point.index.value()
                });
                lines.push(format!(
                    "{:?}: {} shannons · {:#x}:{} · token units {} · {}{}",
                    cell.category,
                    cell.capacity_shannons,
                    cell.out_point.tx_hash,
                    cell.out_point.index.value(),
                    cell.token_amount.as_deref().unwrap_or("—"),
                    if protection.is_some() {
                        "Protected"
                    } else {
                        "Available"
                    },
                    protection.map_or(String::new(), |entry| format!(" · {}", entry.note))
                ));
            }
        }
        if let Some((address, assets)) = &self.acp_assets {
            lines.push(format!(
                "Anyone-Can-Pay address: {address} · {} shannons in {} cells (indexer block {})",
                assets.balance.total_shannons,
                assets.balance.live_cells,
                assets.balance.indexer_tip
            ));
            for token in &assets.tokens {
                lines.push(format!(
                    "ACP {:?}: {} units in {} cells · type args {:?}",
                    token.kind, token.amount, token.live_cells, token.type_script.args
                ));
            }
            for cell in &assets.cells {
                lines.push(format!(
                    "ACP {:?}: {} shannons · {:#x}:{} · token units {}",
                    cell.category,
                    cell.capacity_shannons,
                    cell.out_point.tx_hash,
                    cell.out_point.index.value(),
                    cell.token_amount.as_deref().unwrap_or("—")
                ));
            }
        }
        if let Some(assets) = &self.account_inventory {
            lines.push(format!(
                "Account assets: {} shannons across {} used addresses · {} token types (tips {:?}–{:?}; non-atomic)",
                assets.live_capacity_shannons,
                assets.queried_addresses,
                assets.tokens.len(),
                assets.indexer_tip_min,
                assets.indexer_tip_max,
            ));
            for token in &assets.tokens {
                lines.push(format!(
                    "{:?}: {} units in {} cells · type args {:?}",
                    token.kind, token.amount, token.live_cells, token.type_script.args,
                ));
            }
        }
        if !lines.is_empty() {
            read.push(info_lines(lines));
        }

        let mut cells = vec![
            hint("Protection is a local spending preference, not an on-chain lock."),
            field(
                "Cell note for local protection",
                Input::new(&self.cell_note).id("cell-note"),
            ),
            Label::new(format!(
                "Selected plain cells for next plan: {} (none means automatic selection)",
                self.selected_cells.len()
            ))
            .text_sm()
            .into_any_element(),
        ];
        if cell_buttons.is_empty() {
            cells.push(hint(
                "Check assets for the saved account's first address to manage its cells.",
            ));
        } else {
            cells.push(v_flex().gap_1().children(cell_buttons).into_any_element());
        }

        v_flex()
            .gap_4()
            .child(card("assets-checks", "Asset checks", read))
            .child(card("assets-cells", "Live cells", cells))
            .into_any_element()
    }

    fn render_dao(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut read = vec![
            hint("Nominal capacity only. The 180-epoch claim remains a CLI-only flow."),
            h_flex()
                .gap_2()
                .child(
                    Button::new("check-dao")
                        .primary()
                        .label("Check DAO positions")
                        .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Dao, cx))),
                )
                .child(
                    Button::new("check-account-dao")
                        .label("Check saved account DAO positions")
                        .on_click(cx.listener(|view, _, _, cx| view.check_account_dao(cx))),
                )
                .into_any_element(),
        ];
        let mut lines = Vec::new();
        if let Some(dao) = &self.dao {
            lines.push(format!("DAO positions: {}", dao.positions.len()));
            for position in &dao.positions {
                let phase = match position.phase {
                    DaoPhase::Deposited => "Deposited",
                    DaoPhase::PreparingWithdrawal => "Withdrawal in progress",
                };
                lines.push(format!(
                    "{} · {} shannons · block {}",
                    phase, position.capacity_shannons, position.block_number
                ));
            }
        }
        if let Some(dao) = &self.account_dao {
            lines.push(format!(
                "Account DAO: {} positions · {} nominal shannons across {} used addresses (tips {:?}–{:?}; non-atomic)",
                dao.positions.len(),
                dao.nominal_capacity_shannons,
                dao.queried_addresses,
                dao.oldest_indexer_tip,
                dao.newest_indexer_tip,
            ));
            for entry in &dao.positions {
                lines.push(format!(
                    "{:?} · {} shannons · {} · block {}",
                    entry.position.phase,
                    entry.position.capacity_shannons,
                    entry.address,
                    entry.position.block_number,
                ));
            }
        }
        if !lines.is_empty() {
            read.push(info_lines(lines));
        }
        v_flex()
            .gap_4()
            .child(card("dao-positions", "DAO positions", read))
            .into_any_element()
    }

    fn render_history(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let journal_buttons = self
            .journal
            .iter()
            .enumerate()
            .map(|(index, record)| {
                let hash = format!("{:#x}", record.tx_hash);
                let short_hash = format!("{}…{}", &hash[..10], &hash[hash.len() - 8..]);
                let chain_status = record
                    .chain_status
                    .as_ref()
                    .map_or("Not checked".into(), |status| format!("{status:?}"));
                Button::new(format!("refresh-tx-{index}"))
                    .label(format!("Refresh {short_hash} · {chain_status}"))
                    .on_click(
                        cx.listener(move |view, _, _, cx| view.refresh_transaction(index, cx)),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        let mut history = vec![
            hint(
                "Reads committed transactions for the address above, or for the whole saved account.",
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("check-history")
                        .primary()
                        .label("Check address history")
                        .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::History, cx))),
                )
                .child(
                    Button::new("check-account-history")
                        .label("Check saved account history")
                        .on_click(cx.listener(|view, _, _, cx| view.check_account_history(cx))),
                )
                .into_any_element(),
        ];
        let mut lines = Vec::new();
        if let Some(history) = &self.history {
            lines.push(format!(
                "Committed transactions: {}{} (through block {})",
                history.entries.len(),
                if history.complete { "" } else { "+" },
                history.indexer_tip
            ));
            for entry in &history.entries {
                lines.push(format!(
                    "{:#x} · block {} · {} inputs · {} outputs",
                    entry.tx_hash,
                    entry.block_number,
                    entry.input_indices.len(),
                    entry.output_indices.len()
                ));
            }
        }
        if let Some(history) = &self.account_history {
            lines.push(format!(
                "Account transactions: {}{} across {} used addresses (indexer tips {:?}–{:?}; non-atomic)",
                history.entries.len(),
                if history.complete { "" } else { "+" },
                history.queried_addresses,
                history.oldest_indexer_tip,
                history.newest_indexer_tip,
            ));
            for entry in &history.entries {
                lines.push(format!(
                    "{:#x} · block {} · {} account inputs · {} account outputs",
                    entry.tx_hash,
                    entry.block_number,
                    entry.input_indices.len(),
                    entry.output_indices.len(),
                ));
            }
        }
        if !lines.is_empty() {
            history.push(info_lines(lines));
        }

        let mut journal = vec![
            hint("Locally submitted hashes. Unknown does not prove a send failed."),
            h_flex()
                .gap_2()
                .child(
                    Button::new("load-journal")
                        .primary()
                        .label("Load local transactions")
                        .on_click(cx.listener(|view, _, _, cx| view.load_journal(cx))),
                )
                .child(
                    Button::new("refresh-all-journal")
                        .label("Refresh all statuses")
                        .on_click(cx.listener(|view, _, _, cx| view.refresh_all_transactions(cx))),
                )
                .into_any_element(),
        ];
        if journal_buttons.is_empty() {
            journal.push(hint("No local submissions loaded."));
        } else {
            journal.push(
                v_flex()
                    .gap_1()
                    .children(journal_buttons)
                    .into_any_element(),
            );
        }

        v_flex()
            .gap_4()
            .child(card("history-committed", "Committed history", history))
            .child(card("history-journal", "Local transactions", journal))
            .into_any_element()
    }

    fn render_messages(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let mut verify = vec![
            hint("Accepts Neuron's current hex signature and the earlier base64 form."),
            Label::new("Message text").text_xs().into_any_element(),
            Textarea::new(&self.message_text)
                .h(px(110.0))
                .aria_label("Message text")
                .into_any_element(),
            field(
                "Address",
                Input::new(&self.message_address).id("message-address"),
            ),
            field(
                "Signature",
                Input::new(&self.message_signature).id("message-signature"),
            ),
        ];
        if let Some(result) = &self.message_result {
            verify.push(info_lines(vec![format!("Message check: {result}")]));
        }
        verify.push(
            Button::new("verify-message")
                .primary()
                .label("Verify signature")
                .on_click(cx.listener(|view, _, _, cx| view.verify_personal_message(cx)))
                .into_any_element(),
        );

        let sign = vec![
            hint("Signs the message text above with the selected testnet account."),
            h_flex()
                .gap_2()
                .child(Label::new(format!("Signing branch: {:?}", self.message_branch)).text_xs())
                .child(
                    Button::new("message-branch")
                        .label("Switch branch")
                        .on_click(cx.listener(|view, _, _, cx| {
                            view.message_branch = match view.message_branch {
                                Branch::Receiving => Branch::Change,
                                Branch::Change => Branch::Receiving,
                            };
                            cx.notify();
                        })),
                )
                .into_any_element(),
            field(
                "Signing address index",
                Input::new(&self.message_index).id("message-index"),
            ),
            field(
                "Signer vault file",
                Input::new(&self.message_vault_path).id("message-vault-path"),
            ),
            field(
                "Vault password",
                Input::new(&self.message_password).id("message-password"),
            ),
            field(
                "Type SIGN after reviewing the message",
                Input::new(&self.message_confirm).id("message-confirm"),
            ),
            Button::new("sign-message")
                .primary()
                .label("Sign testnet message")
                .on_click(cx.listener(|view, _, window, cx| view.sign_personal_message(window, cx)))
                .into_any_element(),
        ];

        v_flex()
            .gap_4()
            .child(card("messages-verify", "Verify", verify))
            .child(card("messages-sign", "Sign", sign))
            .into_any_element()
    }

    fn render_settings(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let network_label = match self.network {
            ckb_sdk::types::NetworkType::Mainnet => "Mainnet",
            _ => "Testnet",
        };
        let network = vec![
            hint("This preview signs and submits on testnet only."),
            h_flex()
                .gap_2()
                .child(Label::new(format!("Network: {network_label}")).text_xs())
                .child(
                    Button::new("toggle-network")
                        .label("Switch network")
                        .on_click(cx.listener(|view, _, window, cx| {
                            if view.wallet_import_busy {
                                view.status = "Wait for the wallet import to finish before switching networks.".into();
                                cx.notify();
                                return;
                            }
                            if view.descriptor.is_some() {
                                view.status = "A saved public account is bound to one network. Load a descriptor for the other network to switch.".into();
                                cx.notify();
                                return;
                            }
                            view.network = match view.network {
                                ckb_sdk::types::NetworkType::Mainnet => ckb_sdk::types::NetworkType::Testnet,
                                _ => ckb_sdk::types::NetworkType::Mainnet,
                            };
                            view.show_saved_node_url(window, cx);
                            view.clear_results();
                            view.status = "Check the RPC URL and address for the selected network.".into();
                            cx.notify();
                        })),
                )
                .into_any_element(),
        ];
        let node = vec![
            hint(
                "Address checks and account discovery need a synced full node. The node can see every address you query.",
            ),
            field(
                "Full-node RPC URL",
                Input::new(&self.node_url).id("node-url"),
            ),
            h_flex()
                .gap_2()
                .child(
                    Button::new("save-node-url")
                        .primary()
                        .label("Save URL for this network")
                        .on_click(cx.listener(|view, _, _, cx| view.save_node_url(cx))),
                )
                .child(
                    Button::new("reset-node-url")
                        .label("Reset to default URL")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.reset_node_url(window, cx)),
                        ),
                )
                .into_any_element(),
        ];
        let mut fees = vec![
            hint("Historical rates cannot guarantee inclusion."),
            h_flex()
                .gap_2()
                .child(
                    Button::new("check-fees")
                        .primary()
                        .label("Read node fee rates")
                        .on_click(cx.listener(|view, _, _, cx| view.check_fee_quote(cx))),
                )
                .child(
                    Button::new("apply-fee-baseline")
                        .label("Use baseline in the transfer planner")
                        .on_click(cx.listener(|view, _, window, cx| {
                            let Some(quote) = &view.fee_quote else {
                                view.status = "Check this node's fee rates first.".into();
                                cx.notify();
                                return;
                            };
                            view.send_fee_rate.update(cx, |input, cx| {
                                input.set_value(
                                    quote.baseline_shannons_per_kilo.to_string(),
                                    window,
                                    cx,
                                );
                            });
                            view.status =
                                "Checked fee baseline copied into the unsigned transfer planner."
                                    .into();
                            cx.notify();
                        })),
                )
                .into_any_element(),
        ];
        if let Some(quote) = &self.fee_quote {
            fees.push(info_lines(vec![format!(
                "Baseline {} shannons/kilo · node minimum {} · recent median {} (pool block {})",
                quote.baseline_shannons_per_kilo,
                quote.node_minimum_shannons_per_kilo,
                quote
                    .recent_median_shannons_per_kilo
                    .map_or("unavailable".into(), |rate| rate.to_string()),
                quote.pool_tip
            )]));
        }
        v_flex()
            .gap_4()
            .child(card("settings-network", "Network", network))
            .child(card("settings-node", "Full node", node))
            .child(card("settings-fees", "Fee rates", fees))
            .into_any_element()
    }
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sidebar = self.render_sidebar(cx);
        let content = match self.section {
            Section::Overview => self.render_overview(cx),
            Section::Accounts => self.render_accounts(cx),
            Section::Keys => self.render_keys(cx),
            Section::Send => self.render_send(cx),
            Section::Assets => self.render_assets(cx),
            Section::Dao => self.render_dao(cx),
            Section::History => self.render_history(cx),
            Section::Messages => self.render_messages(cx),
            Section::Settings => self.render_settings(cx),
        };
        let header = v_flex()
            .gap_1()
            .p_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(Label::new(self.section.label()).text_lg())
            .child(
                Label::new(self.section.heading())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground),
            )
            .child(Label::new(self.status.clone()).text_sm());
        div().h_flex().size_full().child(sidebar).child(
            v_flex().flex_1().h_full().child(header).child(
                div()
                    .id("content-scroll")
                    .flex_1()
                    .p_5()
                    .overflow_y_scrollbar()
                    .child(content),
            ),
        )
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let saved = WatchStore::default().and_then(|store| store.load());
            gpui_kit::open_window(WindowOptions::default(), cx, move |window, cx| {
                cx.new(|cx| {
                    let (portfolio, status) = match saved {
                        Ok(portfolio) if portfolio.selected_descriptor().is_some() => {
                            (portfolio, "Saved public accounts loaded.".to_owned())
                        }
                        Ok(portfolio) => (
                            portfolio,
                            "Enter a watch-only address or load a public account.".to_owned(),
                        ),
                        Err(error) => (
                            WatchPortfolio::default(),
                            format!("Could not read saved public accounts: {error}"),
                        ),
                    };
                    let descriptor = portfolio.selected_descriptor().cloned();
                    let network = descriptor
                        .as_ref()
                        .map(|descriptor| descriptor.network().into())
                        .unwrap_or(ckb_sdk::types::NetworkType::Testnet);
                    let initial_address = descriptor
                        .as_ref()
                        .and_then(|descriptor| watch_address(descriptor).ok())
                        .unwrap_or_default();
                    let initial_url = portfolio.node_url(network).to_owned();
                    let node_url = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(initial_url.clone())
                            .default_value(initial_url)
                    });
                    let address = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("ckt1...")
                            .default_value(initial_address)
                    });
                    let descriptor_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/public-account.json")
                    });
                    let import_vault_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/new-encrypted-vault.json")
                    });
                    let import_phrase = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Recovery phrase")
                            .masked(true)
                    });
                    let import_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("New password")
                            .masked(true)
                    });
                    let import_password_confirm = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Confirm password")
                            .masked(true)
                    });
                    let legacy_source_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/original-keystore.json")
                    });
                    let legacy_source_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Original keystore password")
                            .masked(true)
                    });
                    let legacy_vault_path = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("/path/to/new-master-key-vault.json")
                    });
                    let legacy_new_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("New vault password")
                            .masked(true)
                    });
                    let legacy_new_password_confirm = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Confirm new vault password")
                            .masked(true)
                    });
                    let pq_vault_path = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("/path/to/new-post-quantum-vault.json")
                    });
                    let pq_recovery_key = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Offline recovery key")
                            .masked(true)
                    });
                    let pq_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("New password")
                            .masked(true)
                    });
                    let pq_password_confirm = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Confirm password")
                            .masked(true)
                    });
                    let recovery_vault_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/independent-backup.json")
                    });
                    let recovery_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Backup password")
                            .masked(true)
                    });
                    let send_receiver =
                        cx.new(|cx| InputState::new(window, cx).placeholder("ckt1..."));
                    let send_amount =
                        cx.new(|cx| InputState::new(window, cx).placeholder("10000000000"));
                    let send_index = cx.new(|cx| InputState::new(window, cx).default_value("0"));
                    let send_fee_rate =
                        cx.new(|cx| InputState::new(window, cx).default_value("1000"));
                    let send_package_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/unsigned-package.json")
                    });
                    let offline_unsigned_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/unsigned-package.json")
                    });
                    let offline_vault_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/encrypted-vault.json")
                    });
                    let offline_signed_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/signed-package.json")
                    });
                    let offline_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Vault password")
                            .masked(true)
                    });
                    let offline_confirm =
                        cx.new(|cx| InputState::new(window, cx).placeholder("SIGN"));
                    let submit_signed_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/signed-package.json")
                    });
                    let submit_confirm =
                        cx.new(|cx| InputState::new(window, cx).placeholder("SEND"));
                    let token_type_args = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("32-byte sUDT args or 36-byte basic xUDT args")
                    });
                    let token_receiver =
                        cx.new(|cx| InputState::new(window, cx).placeholder("ckt1..."));
                    let token_amount = cx.new(|cx| InputState::new(window, cx).placeholder("15"));
                    let token_index = cx.new(|cx| InputState::new(window, cx).default_value("0"));
                    let token_fee_rate =
                        cx.new(|cx| InputState::new(window, cx).default_value("1000"));
                    let token_package_path = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("/path/to/unsigned-token-package.json")
                    });
                    let token_load_path = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("/path/to/unsigned-token-package.json")
                    });
                    let token_vault_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/encrypted-vault.json")
                    });
                    let token_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Vault password")
                            .masked(true)
                    });
                    let token_confirm =
                        cx.new(|cx| InputState::new(window, cx).placeholder("SIGN"));
                    let token_signed_path = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("/path/to/signed-token-package.json")
                    });
                    let token_submit_confirm =
                        cx.new(|cx| InputState::new(window, cx).placeholder("SEND"));
                    let message_address =
                        cx.new(|cx| InputState::new(window, cx).placeholder("ckt1... or ckb1..."));
                    let message_text = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .placeholder("Message")
                            .auto_grow(3, 8)
                    });
                    let message_signature = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("0x... or legacy base64")
                    });
                    let message_vault_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/encrypted-vault.json")
                    });
                    let message_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Vault password")
                            .masked(true)
                    });
                    let message_confirm =
                        cx.new(|cx| InputState::new(window, cx).placeholder("SIGN"));
                    let message_index = cx.new(|cx| InputState::new(window, cx).default_value("0"));
                    let cell_note = cx
                        .new(|cx| InputState::new(window, cx).placeholder("Cell note (optional)"));
                    let on_node_change =
                        |view: &mut AppView,
                         _: Entity<InputState>,
                         event: &InputEvent,
                         cx: &mut Context<AppView>| {
                            if matches!(event, InputEvent::Change) {
                                view.request_id = view.request_id.wrapping_add(1);
                                view.balance = None;
                                view.assets = None;
                                view.acp_assets = None;
                                view.protected_cells.clear();
                                view.selected_cells.clear();
                                view.account_inventory = None;
                                view.history = None;
                                view.account_history = None;
                                view.fee_quote = None;
                                view.dao = None;
                                view.account_dao = None;
                                view.discovery = None;
                                view.status = "Inputs changed. Run a new check.".into();
                                cx.notify();
                            }
                        };
                    let subscriptions = vec![
                        cx.subscribe(&node_url, on_node_change),
                        cx.subscribe(
                            &address,
                            |view: &mut AppView,
                             _: Entity<InputState>,
                             event: &InputEvent,
                             cx: &mut Context<AppView>| {
                                if matches!(event, InputEvent::Change) {
                                    view.request_id = view.request_id.wrapping_add(1);
                                    view.balance = None;
                                    view.assets = None;
                                    view.acp_assets = None;
                                    view.protected_cells.clear();
                                    view.selected_cells.clear();
                                    view.history = None;
                                    view.dao = None;
                                    view.status = "Address changed. Run a new check.".into();
                                    cx.notify();
                                }
                            },
                        ),
                    ];
                    AppView {
                        section: Section::Overview,
                        node_url,
                        address,
                        descriptor_path,
                        import_vault_path,
                        import_phrase,
                        import_password,
                        import_password_confirm,
                        legacy_source_path,
                        legacy_source_password,
                        legacy_vault_path,
                        legacy_new_password,
                        legacy_new_password_confirm,
                        pq_vault_path,
                        pq_recovery_key,
                        pq_password,
                        pq_password_confirm,
                        wallet_import_busy: false,
                        recovery_vault_path,
                        recovery_password,
                        recovery_busy: false,
                        send_receiver,
                        send_amount,
                        send_index,
                        send_fee_rate,
                        send_package_path,
                        send_branch: Branch::Receiving,
                        send_all: false,
                        plan_busy: false,
                        plan_review: None,
                        pq_plan_review: None,
                        token_sudt: true,
                        token_type_args,
                        token_receiver,
                        token_amount,
                        token_index,
                        token_fee_rate,
                        token_package_path,
                        token_load_path,
                        token_vault_path,
                        token_password,
                        token_confirm,
                        token_signed_path,
                        token_submit_confirm,
                        token_busy: false,
                        token_review: None,
                        token_loaded: None,
                        token_signed_result: None,
                        token_loaded_signed: None,
                        token_submitted_hash: None,
                        offline_unsigned_path,
                        offline_vault_path,
                        offline_signed_path,
                        offline_password,
                        offline_confirm,
                        loaded_package: None,
                        loaded_pq_unsigned: None,
                        offline_busy: false,
                        signed_result: None,
                        submit_signed_path,
                        submit_confirm,
                        loaded_signed: None,
                        loaded_pq_signed: None,
                        submit_busy: false,
                        submitted_hash: None,
                        message_address,
                        message_text,
                        message_signature,
                        message_vault_path,
                        message_password,
                        message_confirm,
                        message_index,
                        message_branch: Branch::Receiving,
                        message_busy: false,
                        message_result: None,
                        portfolio,
                        descriptor,
                        network,
                        status,
                        balance: None,
                        assets: None,
                        acp_assets: None,
                        protected_cells: Vec::new(),
                        cell_note,
                        cell_busy: false,
                        selected_cells: Vec::new(),
                        account_inventory: None,
                        history: None,
                        account_history: None,
                        fee_quote: None,
                        dao: None,
                        account_dao: None,
                        discovery: None,
                        journal: Vec::new(),
                        journal_request_id: 0,
                        request_id: 0,
                        _subscriptions: subscriptions,
                    }
                })
            })
            .detach_and_log_err(cx);
        });
}
