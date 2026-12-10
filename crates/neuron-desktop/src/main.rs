use ckb_types::prelude::Pack;
use ckb_types::{H256, packed::OutPoint};
use gpui_kit::assets::IconName as AssetIcon;
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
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
    OfflineTokenStandard, OfflineTokenTransferPackage, RecoveryRequirement, SyncError,
    SyncProgress, TransactionStatusSource, acp_address_for_standard, fee_quote, merge_account_dao,
    merge_account_history, merge_account_inventories, node_sync_progress, parse_token_amount,
    transaction_status,
};
use neuron_journal::{CellProtection, Journal, JournalRecord, ProtectedCell};
use zeroize::Zeroizing;

mod message_actions;
mod offline_plan;
mod offline_pq;
mod offline_sign;
mod offline_submit;
mod offline_token;
mod quick_send;
mod recovery;
mod wallet_import;
mod watch_store;
mod wizard_rules;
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
use quick_send::{
    QuickSendPlan, QuickSendRequest, parse_ckb_amount, plan_quick_send, send_quick_plan,
};
use recovery::verify_recovery;
use wallet_import::{
    generate_testnet_post_quantum_key, import_testnet_legacy_keystore, import_testnet_mnemonic,
    import_testnet_post_quantum_key,
};
use watch_store::{WatchPortfolio, WatchStore};
use wizard_rules::{
    password_complexity_ok, wallet_name_available, wizard_vault_path, wizard_words_match,
};

fn watch_address(
    descriptor: &AccountDescriptor,
    network: ckb_sdk::types::NetworkType,
) -> Result<String, String> {
    descriptor
        .primary_address_on(network)
        .map_err(|error| error.to_string())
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
    address_network: ckb_sdk::types::NetworkType,
    pending_balance_check: bool,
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
    quick_receiver: Entity<InputState>,
    quick_amount: Entity<InputState>,
    quick_fee_rate: Entity<InputState>,
    quick_vault_path: Entity<InputState>,
    quick_password: Entity<InputState>,
    quick_all: bool,
    quick_busy: bool,
    quick_plan: Option<QuickSendPlan>,
    quick_result: Option<String>,
    send_advanced: bool,
    settings_add_wallet: bool,
    wizard_step: WizardStep,
    wizard_phrase: Option<String>,
    wizard_blank_indexes: Vec<usize>,
    wizard_word_inputs: Vec<Entity<InputState>>,
    wizard_name: Entity<InputState>,
    wizard_password: Entity<InputState>,
    wizard_password_confirm: Entity<InputState>,
    wizard_busy: bool,
    settings_add_network: bool,
    sync_banner_dismissed: bool,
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
    sync_progress: Option<SyncProgress>,
    sync_error: Option<String>,
    sync_polling: bool,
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
        let address = watch_address(&descriptor, descriptor.network().into())?;
        let mut portfolio = self.portfolio.clone();
        portfolio.add(descriptor.clone())?;
        WatchStore::default()?.save(&portfolio)?;
        self.portfolio = portfolio;
        self.network = descriptor.network().into();
        self.descriptor = Some(descriptor);
        self.show_saved_node_url(window, cx);
        self.address
            .update(cx, |input, cx| input.set_value(address, window, cx));
        self.address_network = self.network;
        self.clear_results();
        self.pending_balance_check = true;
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

    fn open_wallet_wizard(&mut self, cx: &mut Context<Self>) {
        self.section = Section::WalletWizard;
        self.wizard_step = WizardStep::Welcome;
        self.wizard_phrase = None;
        self.wizard_blank_indexes.clear();
        self.settings_add_wallet = false;
        self.status = "Create a new testnet wallet.".into();
        cx.notify();
    }

    fn wizard_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match neuron_vault::generate_phrase() {
            Ok(phrase) => {
                let count = phrase.split_whitespace().count();
                let mut blanks = Vec::new();
                let mut seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.subsec_nanos() as usize)
                    .unwrap_or(7);
                while blanks.len() < 3 && count > 3 {
                    seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
                    let candidate = (seed >> 8) % count;
                    if !blanks.contains(&candidate) {
                        blanks.push(candidate);
                    }
                }
                blanks.sort_unstable();
                self.wizard_blank_indexes = blanks;
                for input in &self.wizard_word_inputs {
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.wizard_phrase = Some(phrase.to_string());
                self.wizard_step = WizardStep::Mnemonic;
                self.status = "Write the seed words down before continuing.".into();
            }
            Err(error) => self.status = format!("Could not generate a phrase: {error}"),
        }
        cx.notify();
    }

    fn wizard_advance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.wizard_step {
            WizardStep::Welcome => self.wizard_generate(window, cx),
            WizardStep::Mnemonic => {
                self.wizard_step = WizardStep::Verify;
                self.status = "Fill in the missing seed words.".into();
                cx.notify();
            }
            WizardStep::Verify => {
                let Some(phrase) = self.wizard_phrase.clone() else {
                    self.status = "Generate a phrase first.".into();
                    cx.notify();
                    return;
                };
                let words = self
                    .wizard_word_inputs
                    .iter()
                    .map(|input| input.read(cx).value().to_string())
                    .collect::<Vec<_>>();
                if !wizard_words_match(&phrase, &self.wizard_blank_indexes, &words) {
                    self.status = "The missing words do not match the generated seed.".into();
                    cx.notify();
                    return;
                }
                let default_name = format!("Wallet {}", self.portfolio.accounts().len() + 1);
                self.wizard_name
                    .update(cx, |input, cx| input.set_value(default_name, window, cx));
                self.wizard_step = WizardStep::Submission;
                self.status = "Set a wallet name and password.".into();
                cx.notify();
            }
            WizardStep::Submission => {
                if self.wizard_busy {
                    return;
                }
                let Some(phrase) = self.wizard_phrase.clone() else {
                    self.status = "Generate a phrase first.".into();
                    cx.notify();
                    return;
                };
                let name = self.wizard_name.read(cx).value().trim().to_owned();
                let password = Zeroizing::new(self.wizard_password.read(cx).value().to_string());
                let confirm = self.wizard_password_confirm.read(cx).value().to_string();
                self.wizard_password
                    .update(cx, |input, cx| input.set_value("", window, cx));
                self.wizard_password_confirm
                    .update(cx, |input, cx| input.set_value("", window, cx));
                if !wallet_name_available(&name, self.portfolio.accounts().len()) {
                    self.status = "Choose a new wallet name (max 20 characters).".into();
                    cx.notify();
                    return;
                }
                if !password_complexity_ok(&password) {
                    self.status = "Use at least 8 characters with three of: digits, lowercase, uppercase, symbols.".into();
                    cx.notify();
                    return;
                }
                if password.as_str() != confirm {
                    self.status = "The passwords do not match.".into();
                    cx.notify();
                    return;
                }
                let path = wizard_vault_path(&name);
                if let Some(parent) = path.parent()
                    && let Err(error) = std::fs::create_dir_all(parent)
                {
                    self.status = format!("Could not create the vault directory: {error}");
                    cx.notify();
                    return;
                }
                self.wizard_busy = true;
                self.status = "Creating the encrypted wallet...".into();
                cx.notify();
                let created =
                    crate::wallet_import::import_testnet_mnemonic(&path, &phrase, &password);
                self.wizard_busy = false;
                match created {
                    Ok(descriptor) => {
                        let address =
                            watch_address(&descriptor, ckb_sdk::types::NetworkType::Testnet)
                                .unwrap_or_default();
                        let mut portfolio = self.portfolio.clone();
                        match portfolio.add(descriptor.clone()) {
                            Ok(()) => {
                                if let Err(error) =
                                    WatchStore::default().and_then(|store| store.save(&portfolio))
                                {
                                    self.status = format!("Wallet created but not saved: {error}");
                                    cx.notify();
                                    return;
                                }
                                self.portfolio = portfolio;
                                self.descriptor = Some(descriptor);
                                self.network = ckb_sdk::types::NetworkType::Testnet;
                                self.address
                                    .update(cx, |input, cx| input.set_value(address, window, cx));
                                self.wizard_phrase = None;
                                self.wizard_step = WizardStep::Welcome;
                                self.section = Section::Overview;
                                self.show_saved_node_url(window, cx);
                                self.clear_results();
                                self.pending_balance_check = true;
                                self.status = format!(
                                    "Wallet '{name}' created and encrypted at {}. Back up the vault file and its password.",
                                    path.display()
                                );
                            }
                            Err(error) => self.status = format!("Could not add wallet: {error}"),
                        }
                    }
                    Err(error) => self.status = format!("Could not create wallet: {error}"),
                }
                cx.notify();
            }
        }
    }

    fn wizard_back(&mut self, cx: &mut Context<Self>) {
        self.wizard_step = match self.wizard_step {
            WizardStep::Welcome | WizardStep::Mnemonic => WizardStep::Welcome,
            WizardStep::Verify => WizardStep::Mnemonic,
            WizardStep::Submission => WizardStep::Verify,
        };
        if self.wizard_step == WizardStep::Welcome {
            self.wizard_phrase = None;
        }
        cx.notify();
    }

    fn refresh_sync_now(&mut self, cx: &mut Context<Self>) {
        let node_url = self.node_url.read(cx).value().to_string();
        if node_url.trim().is_empty() {
            self.status = "Enter a full-node RPC URL first.".into();
            cx.notify();
            return;
        }
        let network = self.network;
        let work = cx
            .background_executor()
            .spawn(async move { node_sync_progress(&node_url, network) });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                match result {
                    Ok(progress) => {
                        view.status = if progress.synced {
                            format!(
                                "Node is synced at block {} (indexer tip {}).",
                                progress.tip_number,
                                progress
                                    .indexer_tip
                                    .map(|tip| tip.to_string())
                                    .unwrap_or_else(|| "unavailable".into())
                            )
                        } else {
                            format!(
                                "Node is syncing: {}% · {} blocks behind · indexer {}.",
                                progress.percent,
                                progress.blocks_behind,
                                progress
                                    .indexer_tip
                                    .map(|tip| tip.to_string())
                                    .unwrap_or_else(|| "unavailable".into())
                            )
                        };
                        view.sync_progress = Some(progress);
                    }
                    Err(error) => view.status = format!("Could not read node sync state: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn plan_quick_ckb_send(&mut self, cx: &mut Context<Self>) {
        if self.quick_busy {
            return;
        }
        let Some(descriptor) = self.descriptor.clone() else {
            self.status = "Select a saved testnet account before sending CKB.".into();
            cx.notify();
            return;
        };
        if !matches!(
            descriptor.recovery_requirement(),
            RecoveryRequirement::NeuronMnemonicOrMasterKey
        ) {
            self.status = "Quick sending supports a standard Neuron account only.".into();
            cx.notify();
            return;
        }
        let receiver = self.quick_receiver.read(cx).value().to_string();
        if receiver.trim().is_empty() {
            self.status = "Enter the recipient CKB address.".into();
            cx.notify();
            return;
        }
        let amount_shannons = if self.quick_all {
            None
        } else {
            match parse_ckb_amount(self.quick_amount.read(cx).value().as_ref()) {
                Ok(0) | Err(_) => {
                    self.status = "Enter the amount in CKB, for example 100 or 100.5.".into();
                    cx.notify();
                    return;
                }
                Ok(amount) => Some(amount),
            }
        };
        let index = self.send_index.read(cx).value().parse::<u32>();
        let fee_rate = self.quick_fee_rate.read(cx).value().parse::<u64>();
        let (Ok(index), Ok(fee_rate)) = (index, fee_rate) else {
            self.status = "Enter a whole-number sender index and fee rate.".into();
            cx.notify();
            return;
        };
        let branch = self.send_branch;
        let node_url = self.node_url.read(cx).value().to_string();
        let requested_url = node_url.clone();
        let requested_descriptor = descriptor.to_json().unwrap_or_default();
        self.quick_busy = true;
        self.quick_plan = None;
        self.status = "Building the transfer and checking the selected cells...".into();
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            plan_quick_send(QuickSendRequest {
                descriptor: &descriptor,
                node_url: &node_url,
                receiver: &receiver,
                branch,
                index,
                amount_shannons,
                fee_rate,
            })
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.quick_busy = false;
                match result {
                    Ok(plan) => {
                        if view.node_url.read(cx).value().as_ref() != requested_url
                            || view
                                .descriptor
                                .as_ref()
                                .and_then(|account| account.to_json().ok())
                                .as_deref()
                                != Some(requested_descriptor.as_str())
                        {
                            view.status = "Inputs changed while planning. Review the transfer again.".into();
                        } else {
                            view.status = "Transfer ready. Review the amounts, then confirm with the vault password.".into();
                            view.quick_plan = Some(plan);
                        }
                    }
                    Err(error) => view.status = format!("Could not prepare the transfer: {error}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_quick_ckb_send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick_busy {
            return;
        }
        let password = Zeroizing::new(self.quick_password.read(cx).value().to_string());
        self.quick_password
            .update(cx, |input, cx| input.set_value("", window, cx));
        let Some(plan) = self.quick_plan.clone() else {
            self.status = "Review a transfer before confirming it.".into();
            cx.notify();
            return;
        };
        if password.is_empty() {
            self.status = "Enter the vault password to sign this transfer.".into();
            cx.notify();
            return;
        }
        let vault = self.quick_vault_path.read(cx).value().to_string();
        if !std::path::Path::new(&vault).is_absolute() {
            self.status = "Enter an absolute vault file path.".into();
            cx.notify();
            return;
        }
        let node_url = self.node_url.read(cx).value().to_string();
        self.quick_busy = true;
        self.quick_result = None;
        self.status = format!(
            "Signing and broadcasting {:#x} to the selected testnet node...",
            plan.transaction_hash
        );
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            send_quick_plan(&plan, std::path::Path::new(&vault), &password, &node_url)
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                view.quick_busy = false;
                match result {
                    Ok(hash) => {
                        view.quick_plan = None;
                        view.quick_result = Some(hash.clone());
                        view.status = format!(
                            "Transaction {hash} submitted and recorded in the local journal. Refresh its status after a block is mined."
                        );
                        view.load_journal(cx);
                    }
                    Err(error) => view.status = format!("Could not send the transfer: {error}"),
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
            let network = if descriptor.supports_network(self.network) {
                self.network
            } else {
                descriptor.network().into()
            };
            let address = watch_address(&descriptor, network)?;
            let mut portfolio = self.portfolio.clone();
            portfolio.add(descriptor.clone())?;
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>((descriptor, address, portfolio))
        })();
        match loaded {
            Ok((descriptor, address, portfolio)) => {
                self.portfolio = portfolio;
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
            let network = if descriptor.supports_network(self.network) {
                self.network
            } else {
                descriptor.network().into()
            };
            let address = watch_address(descriptor, network)?;
            WatchStore::default()?.save(&portfolio)?;
            Ok::<_, String>((portfolio, address))
        })();
        match selected {
            Ok((portfolio, address)) => {
                self.descriptor = portfolio.selected_descriptor().cloned();
                self.portfolio = portfolio;
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.show_saved_node_url(window, cx);
                self.clear_results();
                self.pending_balance_check = true;
                self.status = "Saved public account selected.".into();
            }
            Err(error) => self.status = format!("Could not select account: {error}"),
        }
        cx.notify();
    }

    fn save_node_url(&mut self, cx: &mut Context<Self>) {
        let url = self.node_url.read(cx).value().to_string();
        self.check_and_store_node_url(url, false, cx);
    }

    /// Validate a node URL against the pinned genesis hash before storing it.
    /// A preset may switch the wallet network when no account is bound yet, so
    /// selecting `ckb.dev (mainnet)` cannot silently become a testnet URL.
    fn check_and_store_node_url(
        &mut self,
        url: String,
        allow_network_switch: bool,
        cx: &mut Context<Self>,
    ) {
        let url = url.trim().to_owned();
        if url.is_empty() {
            self.status = "Enter a full-node RPC URL.".into();
            cx.notify();
            return;
        }
        let primary = self.network;
        let other = match primary {
            ckb_sdk::types::NetworkType::Mainnet => ckb_sdk::types::NetworkType::Testnet,
            _ => ckb_sdk::types::NetworkType::Mainnet,
        };
        self.status = "Checking the node's genesis block...".into();
        cx.notify();
        let check_url = url.clone();
        let work = cx.background_executor().spawn(async move {
            match node_sync_progress(&check_url, primary) {
                Ok(progress) => Ok((primary, progress)),
                Err(SyncError::WrongNetwork) if allow_network_switch => {
                    match node_sync_progress(&check_url, other) {
                        Ok(progress) => Ok((other, progress)),
                        Err(error) => Err(format!("The node reports a different network: {error}")),
                    }
                }
                Err(SyncError::WrongNetwork) => {
                    Err("The node reports a different network; switch the network first".to_owned())
                }
                Err(error) => Err(format!("Could not reach the node: {error}")),
            }
        });
        cx.spawn(async move |view, cx| {
            let result = work.await;
            let _ = view.update(cx, |view, cx| {
                match result {
                    Ok((network, progress)) => {
                        if network != view.network {
                            if view
                                .descriptor
                                .as_ref()
                                .is_some_and(|descriptor| !descriptor.supports_network(network))
                            {
                                view.status = "This post-quantum account is tied to the network it was created for. Select a different account first.".into();
                                cx.notify();
                                return;
                            }
                            view.network = network;
                            view.pending_balance_check = true;
                        }
                        let stored = (|| {
                            let mut portfolio = view.portfolio.clone();
                            portfolio.set_node_url(network, url.clone())?;
                            WatchStore::default()?.save(&portfolio)?;
                            Ok::<_, String>(portfolio)
                        })();
                        match stored {
                            Ok(portfolio) => {
                                view.portfolio = portfolio;
                                view.clear_results();
                                view.sync_progress = Some(progress.clone());
                                view.sync_error = None;
                                view.status = format!(
                                    "Node saved for {:?}: {} · synced {}%.",
                                    network,
                                    url,
                                    progress.percent
                                );
                            }
                            Err(error) => view.status = format!("Could not save node URL: {error}"),
                        }
                    }
                    Err(error) => view.status = error,
                }
                cx.notify();
            });
        })
        .detach();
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
        self.quick_plan = None;
        self.quick_result = None;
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
            .and_then(|descriptor| watch_address(descriptor, self.network).ok())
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
        match watch_address(descriptor, self.network) {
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
                    .and_then(|d| watch_address(d, self.network).ok())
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
    History,
    Dao,
    Settings,
    Assets,
    Tokens,
    Send,
    Keys,
    Messages,
    Accounts,
    WalletWizard,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tone {
    Neutral,
    Success,
    Warning,
    Danger,
    Info,
    Accent,
}

impl Section {
    /// Mirrors the reference navigation: Overview, History, Nervos DAO,
    /// Settings, then the Experimental group. Send, keys, messages, and account
    /// management are reached from inside those pages.
    const GROUPS: [(&'static str, &'static [Section]); 2] = [
        (
            "",
            &[
                Section::Overview,
                Section::History,
                Section::Dao,
                Section::Settings,
            ],
        ),
        ("Experimental", &[Section::Assets, Section::Tokens]),
    ];

    fn in_nav(self) -> bool {
        matches!(
            self,
            Self::Overview
                | Self::History
                | Self::Dao
                | Self::Settings
                | Self::Assets
                | Self::Tokens
        )
    }

    fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::History => "History",
            Self::Dao => "Nervos DAO",
            Self::Settings => "Settings",
            Self::Assets => "Special Assets",
            Self::Tokens => "sUDT",
            Self::Send => "Send",
            Self::Keys => "Keys & recovery",
            Self::Messages => "Messages",
            Self::Accounts => "Accounts",
            Self::WalletWizard => "Create a Wallet",
        }
    }

    fn icon(self) -> AssetIcon {
        match self {
            Self::Overview => AssetIcon::LayoutDashboard,
            Self::History => AssetIcon::ScrollText,
            Self::Dao => AssetIcon::Landmark,
            Self::Settings => AssetIcon::Settings,
            Self::Assets => AssetIcon::Layers,
            Self::Tokens => AssetIcon::Coins,
            Self::Send => AssetIcon::Send,
            Self::Keys => AssetIcon::Key,
            Self::Messages => AssetIcon::Mail,
            Self::Accounts => AssetIcon::Wallet,
            Self::WalletWizard => AssetIcon::Plus,
        }
    }
}

fn group_thousands(digits: &str) -> String {
    let mut grouped = String::new();
    for (position, ch) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    grouped
}

fn format_ckb(shannons: u64) -> String {
    let whole = group_thousands(&(shannons / 100_000_000).to_string());
    let mut fraction = format!("{:08}", shannons % 100_000_000);
    while fraction.len() > 2 && fraction.ends_with('0') {
        fraction.pop();
    }
    format!("{whole}.{fraction}")
}

fn format_shannons(shannons: u64) -> String {
    group_thousands(&shannons.to_string())
}

fn format_units(units: &str) -> String {
    if units.is_empty() || !units.bytes().all(|byte| byte.is_ascii_digit()) {
        return units.to_owned();
    }
    group_thousands(units)
}

fn short_middle(text: &str, head: usize, tail: usize) -> String {
    let count = text.chars().count();
    if count <= head + tail + 1 {
        return text.to_owned();
    }
    let head_text = text.chars().take(head).collect::<String>();
    let tail_text = text.chars().skip(count - tail).collect::<String>();
    format!("{head_text}…{tail_text}")
}

fn mono(text: impl Into<SharedString>) -> Label {
    Label::new(text).text_xs()
}

fn mono_value(text: impl Into<SharedString>, cx: &App) -> Label {
    Label::new(text)
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
}

fn tone_colors(tone: Tone, cx: &App) -> (Hsla, Hsla) {
    match tone {
        Tone::Neutral => (cx.theme().secondary, cx.theme().muted_foreground),
        Tone::Success => (cx.theme().success.opacity(0.16), cx.theme().success),
        Tone::Warning => (cx.theme().warning.opacity(0.16), cx.theme().warning),
        Tone::Danger => (cx.theme().danger.opacity(0.16), cx.theme().danger),
        Tone::Info => (cx.theme().info.opacity(0.16), cx.theme().info),
        Tone::Accent => (cx.theme().primary.opacity(0.14), cx.theme().primary),
    }
}

fn pill(text: impl Into<SharedString>, tone: Tone, cx: &App) -> AnyElement {
    let (background, foreground) = tone_colors(tone, cx);
    div()
        .px_2()
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(background)
        .child(
            Label::new(text)
                .text_xs()
                .text_color(foreground)
                .font_family(cx.theme().mono_font_family.clone()),
        )
        .into_any_element()
}

fn status_tone(status: &str) -> Tone {
    let lower = status.to_ascii_lowercase();
    if [
        "could not",
        "failed",
        "error",
        "invalid",
        "cancelled",
        "canceled",
        "refused",
        "exceeds",
        "missing",
        "unavailable",
        "must ",
        "cannot",
        "not ",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        Tone::Danger
    } else if [
        "committed",
        "submitted",
        "verified",
        "loaded",
        "saved",
        "signed",
        "ready",
        "copied",
        "checked",
        "restored",
        "created",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
    {
        Tone::Success
    } else {
        Tone::Info
    }
}

fn actions(children: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .children(children)
        .into_any_element()
}

fn field(cx: &App, label: impl Into<SharedString>, input: impl IntoElement) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            Label::new(label)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(input)
        .into_any_element()
}

fn muted(cx: &App, text: impl Into<SharedString>) -> AnyElement {
    Label::new(text)
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .into_any_element()
}

fn card(
    id: &'static str,
    title: impl Into<SharedString>,
    subtitle: Option<&'static str>,
    cx: &App,
    children: Vec<AnyElement>,
) -> AnyElement {
    let mut header: Vec<AnyElement> = vec![
        Label::new(title)
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .into_any_element(),
    ];
    if let Some(subtitle) = subtitle {
        header.push(muted(cx, subtitle));
    }
    v_flex()
        .id(id)
        .w_full()
        .gap_2()
        .p_3()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(cx.theme().border)
        .children(header)
        .children(children)
        .into_any_element()
}

fn step_card(
    id: &'static str,
    step: u8,
    title: &'static str,
    subtitle: &'static str,
    cx: &App,
    children: Vec<AnyElement>,
) -> AnyElement {
    v_flex()
        .id(id)
        .w_full()
        .gap_2()
        .p_3()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .size(px(22.0))
                        .flex_shrink_0()
                        .rounded(px(999.0))
                        .bg(cx.theme().primary.opacity(0.16))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Label::new(step.to_string())
                                .text_xs()
                                .text_color(cx.theme().primary),
                        ),
                )
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .child(
                            Label::new(title)
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD),
                        )
                        .child(muted(cx, subtitle)),
                ),
        )
        .children(children)
        .into_any_element()
}

fn stat_tile(
    id: &'static str,
    label: &'static str,
    value: String,
    unit: &'static str,
    tone: Tone,
    cx: &App,
) -> AnyElement {
    let (_, foreground) = tone_colors(tone, cx);
    v_flex()
        .id(id)
        .flex_1()
        .min_w_0()
        .gap(px(2.0))
        .p_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .child(muted(cx, label))
        .child(
            Label::new(value)
                .text_base()
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(match tone {
                    Tone::Neutral => cx.theme().foreground,
                    _ => foreground,
                }),
        )
        .child(muted(cx, unit))
        .into_any_element()
}

fn kv_row(id: &'static str, label: impl Into<SharedString>, value: String, cx: &App) -> AnyElement {
    h_flex()
        .id(id)
        .justify_between()
        .gap_3()
        .child(
            Label::new(label)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(mono_value(value, cx))
        .into_any_element()
}

fn inset(id: &'static str, cx: &App, children: Vec<AnyElement>) -> AnyElement {
    v_flex()
        .id(id)
        .w_full()
        .gap_1()
        .p_3()
        .rounded(cx.theme().radius)
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .children(children)
        .into_any_element()
}

fn column(label: &'static str, width: Option<Pixels>, cx: &App) -> AnyElement {
    let mut element = div().child(
        Label::new(label)
            .text_xs()
            .text_color(cx.theme().muted_foreground),
    );
    element = match width {
        Some(width) => element.w(width).flex_shrink_0(),
        None => element.flex_1().min_w_0(),
    };
    element.into_any_element()
}

fn table_header(cells: Vec<AnyElement>, cx: &App) -> AnyElement {
    h_flex()
        .gap_3()
        .pb_1()
        .border_b_1()
        .border_color(cx.theme().border)
        .children(cells)
        .into_any_element()
}

fn empty_state(id: &'static str, text: &'static str, cx: &App) -> AnyElement {
    v_flex()
        .id(id)
        .w_full()
        .items_center()
        .justify_center()
        .gap_1()
        .py_6()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            Label::new(text)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .into_any_element()
}

fn token_label(kind: neuron_core::TokenKind) -> &'static str {
    match kind {
        neuron_core::TokenKind::Sudt => "sUDT",
        neuron_core::TokenKind::Xudt => "xUDT",
    }
}

fn token_tone(kind: neuron_core::TokenKind) -> Tone {
    match kind {
        neuron_core::TokenKind::Sudt => Tone::Info,
        neuron_core::TokenKind::Xudt => Tone::Accent,
    }
}

fn cell_tone(kind: neuron_core::CellKind) -> Tone {
    match kind {
        neuron_core::CellKind::Plain => Tone::Neutral,
        neuron_core::CellKind::Dao => Tone::Success,
        neuron_core::CellKind::Typed => Tone::Warning,
        neuron_core::CellKind::Data => Tone::Info,
    }
}

fn dao_tone(phase: DaoPhase) -> Tone {
    match phase {
        DaoPhase::Deposited => Tone::Success,
        DaoPhase::PreparingWithdrawal => Tone::Warning,
    }
}

fn dao_label(phase: DaoPhase) -> &'static str {
    match phase {
        DaoPhase::Deposited => "Deposited",
        DaoPhase::PreparingWithdrawal => "Withdrawing",
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WizardStep {
    Welcome,
    Mnemonic,
    Verify,
    Submission,
}

impl AppView {
    /// Re-derive the watch address for the current network when the network
    /// changes. Called from render, which has a window to update the input.
    fn sync_address_network(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.address_network == self.network {
            return;
        }
        let Some(descriptor) = self.descriptor.clone() else {
            self.address_network = self.network;
            return;
        };
        match watch_address(&descriptor, self.network) {
            Ok(address) => {
                self.address
                    .update(cx, |input, cx| input.set_value(address, window, cx));
                self.address_network = self.network;
                self.clear_results();
            }
            Err(error) => {
                self.status = format!("This account cannot be used on {:?}: {error}", self.network);
                self.address_network = self.network;
            }
        }
    }

    fn account_kind(&self) -> Option<&'static str> {
        self.descriptor
            .as_ref()
            .map(|descriptor| match descriptor.recovery_requirement() {
                RecoveryRequirement::NeuronMnemonicOrMasterKey => "Neuron mnemonic",
                RecoveryRequirement::SeparatePostQuantumSecretKey => "Post-quantum key",
                RecoveryRequirement::MultisigSignerKeysAndPolicy => "Multisig policy",
                RecoveryRequirement::LedgerDeviceOrRecoveryPhrase => "Ledger device",
            })
    }

    fn network_name(&self) -> &'static str {
        match self.network {
            ckb_sdk::types::NetworkType::Mainnet => "Mainnet",
            _ => "Testnet",
        }
    }

    fn network_tone(&self) -> Tone {
        match self.network {
            ckb_sdk::types::NetworkType::Mainnet => Tone::Danger,
            _ => Tone::Success,
        }
    }
}

impl Render for AppView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_address_network(window, cx);
        if self.pending_balance_check {
            self.pending_balance_check = false;
            if !self.address.read(cx).value().trim().is_empty() {
                self.status = "Account or network changed; reloading the balance.".into();
                self.check(ReadMode::Balance, cx);
            }
        }
        if !self.sync_polling {
            self.sync_polling = true;
            cx.spawn(async move |view, cx| {
                loop {
                    let target = view
                        .update(cx, |view, cx| {
                            (view.node_url.read(cx).value().to_string(), view.network)
                        })
                        .ok();
                    let Some((node_url, network)) = target else {
                        break;
                    };
                    if !node_url.trim().is_empty() {
                        let result = cx
                            .background_executor()
                            .spawn(async move { node_sync_progress(&node_url, network) })
                            .await;
                        if view
                            .update(cx, |view, cx| {
                                match result {
                                    Ok(progress) => {
                                        view.sync_progress = Some(progress);
                                        view.sync_error = None;
                                    }
                                    Err(error) => {
                                        view.sync_progress = None;
                                        view.sync_error = Some(match error {
                                            SyncError::WrongNetwork => {
                                                "Node is on a different network".to_owned()
                                            }
                                            other => format!("Node unreachable: {other}"),
                                        });
                                    }
                                }
                                cx.notify();
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(20))
                        .await;
                }
            })
            .detach();
        }
        let sidebar = render_sidebar(self, cx);
        let content = match self.section {
            Section::Overview => render_overview(self, cx),
            Section::Accounts => render_accounts(self, cx),
            Section::Keys => render_keys(self, cx),
            Section::Send => render_send(self, cx),
            Section::Assets => render_assets(self, cx),
            Section::Tokens => render_tokens(self, cx),
            Section::Dao => render_dao(self, cx),
            Section::History => render_history(self, cx),
            Section::Messages => render_messages(self, cx),
            Section::WalletWizard => render_wallet_wizard(self, cx),
            Section::Settings => render_settings(self, cx),
        };
        let tone = status_tone(&self.status);
        let (_, status_foreground) = tone_colors(tone, cx);
        let node_name = self.node_url.read(cx).value().to_string();
        let node_name = node_name
            .split("//")
            .nth(1)
            .unwrap_or(&node_name)
            .split('/')
            .next()
            .unwrap_or(&node_name)
            .to_owned();
        let header = h_flex()
            .justify_between()
            .items_center()
            .gap_4()
            .px_5()
            .py_3()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .children(if self.section.in_nav() {
                        Vec::new()
                    } else {
                        vec![
                            Button::new("header-back")
                                .ghost()
                                .icon(AssetIcon::ArrowLeft)
                                .label("Back")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.section = Section::Overview;
                                    cx.notify();
                                }))
                                .into_any_element(),
                        ]
                    })
                    .child(
                        Label::new(self.section.label())
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        Button::new("header-theme")
                            .ghost()
                            .icon(if cx.theme().is_dark() {
                                AssetIcon::Sun
                            } else {
                                AssetIcon::Moon
                            })
                            .on_click(cx.listener(|view, _, window, cx| {
                                let next = if cx.theme().is_dark() {
                                    gpui_kit::component::ThemeMode::Light
                                } else {
                                    gpui_kit::component::ThemeMode::Dark
                                };
                                gpui_kit::component::Theme::change(next, Some(window), &mut *cx);
                                view.status = "Theme changed.".into();
                                cx.notify();
                            })),
                    )
                    .child(
                        Label::new(format!("{} {}", self.network_name(), node_name))
                            .text_sm()
                            .text_color(cx.theme().foreground),
                    )
                    .child(sync_pill(self, cx)),
            );
        let status = h_flex()
            .gap_2()
            .px_5()
            .py_1()
            .bg(cx.theme().background)
            .child(
                Label::new(self.status.clone())
                    .text_xs()
                    .text_color(status_foreground),
            );
        let show_sync_banner = !self.sync_banner_dismissed
            && (self.sync_error.is_some()
                || self
                    .sync_progress
                    .as_ref()
                    .is_some_and(|progress| !progress.synced));
        let mut banner = Vec::new();
        if show_sync_banner {
            banner.push(
                h_flex()
                    .id("sync-warning-banner")
                    .gap_2()
                    .items_center()
                    .px_5()
                    .py_1()
                    .bg(cx.theme().warning.opacity(0.12))
                    .child(
                        div()
                            .text_color(cx.theme().warning)
                            .child(AssetIcon::TriangleAlert),
                    )
                    .child(
                        Label::new(
                            "Please make sure the sync has finalized before you do any transaction related operation.",
                        )
                        .text_xs()
                        .text_color(cx.theme().warning)
                        .flex_1(),
                    )
                    .child(
                        Button::new("dismiss-sync-warning")
                            .ghost()
                            .icon(AssetIcon::Close)
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.sync_banner_dismissed = true;
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .h_flex()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(sidebar)
            .child(
                v_flex()
                    .flex_1()
                    .h_full()
                    .min_w_0()
                    .child(header)
                    .child(status)
                    .children(banner)
                    .child(
                        div()
                            .id("content-scroll")
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p_5()
                            .child(v_flex().w_full().max_w(px(900.0)).gap_3().child(content)),
                    ),
            )
    }
}

fn sync_pill(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let (label, tone) = match &view.sync_progress {
        Some(progress) if progress.synced => {
            (format!("Synced {}%", progress.percent), Tone::Success)
        }
        Some(progress) => (
            format!(
                "Syncing {}% · {} behind",
                progress.percent,
                format_shannons(progress.blocks_behind)
            ),
            Tone::Warning,
        ),
        None => match &view.sync_error {
            Some(error) => (error.clone(), Tone::Danger),
            None => ("Sync unknown".to_owned(), Tone::Neutral),
        },
    };
    let (background, foreground) = tone_colors(tone, cx);
    h_flex()
        .id("header-sync")
        .gap_2()
        .items_center()
        .px_3()
        .py_1()
        .rounded(px(999.0))
        .bg(background)
        .cursor_pointer()
        .on_click(cx.listener(|view, _, _, cx| view.refresh_sync_now(cx)))
        .child(div().size(px(7.0)).rounded(px(999.0)).bg(foreground))
        .child(
            Label::new(label)
                .text_xs()
                .text_color(foreground)
                .font_family(cx.theme().mono_font_family.clone()),
        )
        .into_any_element()
}

fn render_sidebar(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut groups: Vec<AnyElement> = Vec::new();
    for (title, sections) in Section::GROUPS {
        let mut items: Vec<AnyElement> = Vec::new();
        for section in sections {
            let section = *section;
            let selected = view.section == section;
            let button = Button::new(format!("section-{section:?}"))
                .w_full()
                .icon(section.icon())
                .label(section.label())
                .on_click(cx.listener(move |view, _, _, cx| {
                    view.section = section;
                    cx.notify();
                }));
            items.push(if selected {
                button.primary().into_any_element()
            } else {
                button.ghost().into_any_element()
            });
        }
        let mut group = v_flex().gap_1();
        if !title.is_empty() {
            group = group.child(
                Label::new(title.to_uppercase())
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .pt_1(),
            );
        }
        groups.push(group.children(items).into_any_element());
    }

    let account_chip = match view.descriptor.as_ref() {
        Some(descriptor) => {
            let address = watch_address(descriptor, view.network).unwrap_or_default();
            let kind = view.account_kind().unwrap_or("Account");
            let network = format!("{:?}", view.network);
            v_flex()
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .size(px(22.0))
                                .rounded(px(999.0))
                                .bg(cx.theme().primary.opacity(0.18))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(cx.theme().primary)
                                .child(AssetIcon::CircleUser),
                        )
                        .child(
                            Label::new(kind)
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM),
                        ),
                )
                .child(mono_value(short_middle(&address, 8, 6), cx))
                .child(pill(network, view.network_tone(), cx))
                .into_any_element()
        }
        None => v_flex()
            .gap_1()
            .p_3()
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .child(Label::new("No account yet").text_xs())
            .child(muted(cx, "Load a descriptor in Accounts"))
            .into_any_element(),
    };

    v_flex()
        .w(px(200.0))
        .h_full()
        .flex_shrink_0()
        .gap_3()
        .px_2()
        .py_3()
        .bg(cx.theme().sidebar)
        .border_r_1()
        .border_color(cx.theme().sidebar_border)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .px_1()
                .child(
                    div()
                        .size(px(26.0))
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().primary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Label::new("N")
                                .text_sm()
                                .text_color(cx.theme().primary_foreground)
                                .font_weight(gpui::FontWeight::BOLD),
                        ),
                )
                .child(
                    v_flex()
                        .gap(px(1.0))
                        .child(
                            Label::new("Neuron")
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD),
                        )
                        .child(muted(cx, "Rust preview")),
                ),
        )
        .children(groups)
        .child(div().flex_1())
        .child(account_chip)
        .into_any_element()
}

fn render_overview(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let balance = view.balance;
    let total = balance.map(|balance| balance.total_shannons).unwrap_or(0);
    let hero = v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .justify_between()
                .items_start()
                .gap_4()
                .child(
                    v_flex()
                        .gap_1()
                        .child(muted(cx, "Total balance"))
                        .child(
                            h_flex()
                                .gap_2()
                                .items_end()
                                .child(
                                    Label::new(match balance {
                                        Some(_) => format_ckb(total),
                                        None => "—".to_owned(),
                                    })
                                    .text_2xl()
                                    .font_family(cx.theme().mono_font_family.clone())
                                    .font_weight(gpui::FontWeight::SEMIBOLD),
                                )
                                .child(
                                    Label::new("CKB")
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .child(muted(
                            cx,
                            match balance {
                                Some(_) => format!("{} shannons", format_shannons(total)),
                                None => "Run Refresh to load this address".to_owned(),
                            },
                        )),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("hero-send")
                                .primary()
                                .icon(AssetIcon::Send)
                                .label("Send")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.section = Section::Send;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("hero-receive")
                                .icon(AssetIcon::ArrowDown)
                                .label("Receive")
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.section = Section::Accounts;
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("check-balance")
                                .icon(AssetIcon::RefreshCw)
                                .label("Refresh")
                                .on_click(
                                    cx.listener(|view, _, _, cx| view.check(ReadMode::Balance, cx)),
                                ),
                        ),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .child(stat_tile(
                    "stat-plain",
                    "Plain CKB",
                    balance
                        .map(|balance| format_ckb(balance.plain_shannons))
                        .unwrap_or_else(|| "—".into()),
                    "spendable",
                    Tone::Neutral,
                    cx,
                ))
                .child(stat_tile(
                    "stat-dao",
                    "Nervos DAO",
                    balance
                        .map(|balance| format_ckb(balance.dao_shannons))
                        .unwrap_or_else(|| "—".into()),
                    "locked",
                    Tone::Success,
                    cx,
                ))
                .child(stat_tile(
                    "stat-typed",
                    "Typed cells",
                    balance
                        .map(|balance| format_ckb(balance.typed_shannons))
                        .unwrap_or_else(|| "—".into()),
                    "tokens",
                    Tone::Accent,
                    cx,
                ))
                .child(stat_tile(
                    "stat-data",
                    "Data cells",
                    balance
                        .map(|balance| format_ckb(balance.data_shannons))
                        .unwrap_or_else(|| "—".into()),
                    "data",
                    Tone::Warning,
                    cx,
                )),
        )
        .into_any_element();

    let mut account_rows: Vec<AnyElement> = vec![
        field(cx, "Address", Input::new(&view.address).id("address")),
        muted(cx, "Checks in Assets, DAO, and History read this address."),
        kv_row(
            "overview-indexer",
            "Indexer block",
            balance
                .map(|balance| balance.indexer_tip.to_string())
                .unwrap_or_else(|| "not checked".into()),
            cx,
        ),
        kv_row(
            "overview-live-cells",
            "Live cells",
            balance
                .map(|balance| balance.live_cells.to_string())
                .unwrap_or_else(|| "—".into()),
            cx,
        ),
    ];
    if let Some(kind) = view.account_kind() {
        account_rows.push(kv_row("overview-kind", "Account type", kind.into(), cx));
    }
    if let Some(discovery) = &view.discovery {
        account_rows.push(kv_row(
            "overview-used",
            "Used addresses",
            format!(
                "{} receiving · {} change",
                discovery.receiving.used.len(),
                discovery.change.used.len()
            ),
            cx,
        ));
    }

    let node_value = view.node_url.read(cx).value().to_string();
    let node_host = node_value
        .split("//")
        .nth(1)
        .unwrap_or_default()
        .split('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    let mut network_rows: Vec<AnyElement> = vec![
        kv_row("overview-node", "Full node", node_host, cx),
        kv_row(
            "overview-network",
            "Network",
            view.network_name().into(),
            cx,
        ),
    ];
    match &view.fee_quote {
        Some(quote) => {
            network_rows.push(kv_row(
                "overview-fee",
                "Fee baseline",
                format!(
                    "{} shannons/kB",
                    format_shannons(quote.baseline_shannons_per_kilo)
                ),
                cx,
            ));
            network_rows.push(kv_row(
                "overview-fee-median",
                "21-block median",
                quote
                    .recent_median_shannons_per_kilo
                    .map(format_shannons)
                    .unwrap_or_else(|| "unavailable".into()),
                cx,
            ));
        }
        None => network_rows.push(actions(vec![
            Button::new("overview-fees")
                .icon(AssetIcon::RefreshCw)
                .label("Read fee rates")
                .on_click(cx.listener(|view, _, _, cx| view.check_fee_quote(cx)))
                .into_any_element(),
        ])),
    }

    let mut positions: Vec<AnyElement> = vec![
        h_flex()
            .gap_2()
            .child(
                Button::new("overview-check-assets")
                    .icon(AssetIcon::Coins)
                    .label("Account assets")
                    .on_click(cx.listener(|view, _, _, cx| view.check_account_assets(cx))),
            )
            .child(
                Button::new("overview-check-history")
                    .icon(AssetIcon::ScrollText)
                    .label("Account history")
                    .on_click(cx.listener(|view, _, _, cx| view.check_account_history(cx))),
            )
            .child(
                Button::new("overview-check-dao")
                    .icon(AssetIcon::Landmark)
                    .label("DAO positions")
                    .on_click(cx.listener(|view, _, _, cx| view.check_account_dao(cx))),
            )
            .into_any_element(),
        muted(
            cx,
            "Account-wide reads scan both HD branches and report non-atomic tips.",
        ),
    ];
    if let Some(assets) = &view.account_inventory {
        positions.push(inset(
            "overview-account-assets",
            cx,
            vec![
                kv_row(
                    "overview-account-total",
                    "Live capacity",
                    format!("{} CKB", format_ckb(assets.live_capacity_shannons)),
                    cx,
                ),
                muted(
                    cx,
                    format!(
                        "{} addresses · {} token types · tips {:?}–{:?}",
                        assets.queried_addresses,
                        assets.tokens.len(),
                        assets.indexer_tip_min,
                        assets.indexer_tip_max
                    ),
                ),
            ],
        ));
    }

    let mut wallets: Vec<AnyElement> = Vec::new();
    for (index, descriptor) in view.portfolio.accounts().iter().enumerate() {
        let address = watch_address(descriptor, view.network).unwrap_or_default();
        let selected = view.portfolio.selected_index() == Some(index);
        let balance_text = if selected {
            view.balance
                .map(|balance| format!("{} CKB", format_ckb(balance.total_shannons)))
                .unwrap_or_else(|| "not checked".to_owned())
        } else {
            "switch to read".to_owned()
        };
        wallets.push(
            h_flex()
                .id(("overview-wallet", index))
                .gap_3()
                .items_center()
                .p_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().background)
                .border_1()
                .border_color(if selected {
                    cx.theme().primary.opacity(0.35)
                } else {
                    cx.theme().border
                })
                .child(
                    div()
                        .size(px(28.0))
                        .rounded(px(999.0))
                        .bg(cx.theme().secondary)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(AssetIcon::Wallet),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.0))
                        .child(
                            Label::new(format!("Wallet {}", index + 1))
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM),
                        )
                        .child(mono_value(short_middle(&address, 14, 8), cx)),
                )
                .child(mono_value(balance_text, cx))
                .child(pill(format!("{:?}", view.network), view.network_tone(), cx))
                .child(if selected {
                    Button::new(format!("overview-wallet-{index}"))
                        .label("Selected")
                        .into_any_element()
                } else {
                    Button::new(format!("overview-wallet-{index}"))
                        .label("Switch")
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.select_account(index, window, cx)
                        }))
                        .into_any_element()
                })
                .into_any_element(),
        );
    }
    if wallets.is_empty() {
        wallets.push(empty_state(
            "overview-wallet-empty",
            "No wallet yet. Add one in Settings → Wallets.",
            cx,
        ));
    }
    wallets.push(
        h_flex()
            .gap_2()
            .child(
                Button::new("overview-send")
                    .primary()
                    .icon(AssetIcon::Send)
                    .label("Send")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.section = Section::Send;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("overview-receive")
                    .icon(AssetIcon::ArrowDown)
                    .label("Receive")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.section = Section::Accounts;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("overview-manage-accounts")
                    .icon(AssetIcon::Wallet)
                    .label("Manage accounts")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.section = Section::Accounts;
                        cx.notify();
                    })),
            )
            .into_any_element(),
    );
    v_flex()
        .gap_4()
        .child(hero)
        .child(card(
            "overview-wallets",
            "Wallets",
            Some("The selected wallet drives every balance and send below."),
            cx,
            wallets,
        ))
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(v_flex().flex_1().min_w_0().child(card(
                    "overview-account",
                    "Account",
                    Some("Every read below uses this exact address."),
                    cx,
                    account_rows,
                )))
                .child(v_flex().flex_1().min_w_0().child(card(
                    "overview-network",
                    "Network & fees",
                    Some("The node can see every address you query."),
                    cx,
                    network_rows,
                ))),
        )
        .child(card(
            "overview-account-checks",
            "Account-wide checks",
            None,
            cx,
            positions,
        ))
        .into_any_element()
}

fn render_accounts(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut account_rows: Vec<AnyElement> = Vec::new();
    for (index, descriptor) in view.portfolio.accounts().iter().enumerate() {
        let address = watch_address(descriptor, view.network).unwrap_or_default();
        let selected = view.portfolio.selected_index() == Some(index);
        let row = h_flex()
            .id(("account-row", index))
            .gap_3()
            .items_center()
            .p_2()
            .rounded(cx.theme().radius)
            .bg(if selected {
                cx.theme().primary.opacity(0.10)
            } else {
                cx.theme().background
            })
            .border_1()
            .border_color(if selected {
                cx.theme().primary.opacity(0.35)
            } else {
                cx.theme().border
            })
            .child(
                div()
                    .size(px(28.0))
                    .rounded(px(999.0))
                    .bg(cx.theme().secondary)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(AssetIcon::Wallet),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                Label::new(format!("Account {}", index + 1))
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::MEDIUM),
                            )
                            .child(pill(format!("{:?}", view.network), view.network_tone(), cx))
                            .child(if selected {
                                pill("active", Tone::Accent, cx)
                            } else {
                                div().into_any_element()
                            }),
                    )
                    .child(mono_value(short_middle(&address, 14, 8), cx)),
            )
            .child(
                Button::new(format!("select-account-{index}"))
                    .icon(AssetIcon::ArrowRight)
                    .label(if selected { "Selected" } else { "Switch" })
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.select_account(index, window, cx)
                    })),
            );
        account_rows.push(row.into_any_element());
    }
    if account_rows.is_empty() {
        account_rows.push(empty_state(
            "accounts-empty",
            "No saved public accounts yet. Load a descriptor below.",
            cx,
        ));
    }
    account_rows.push(
        h_flex()
            .gap_2()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Public account descriptor file",
                Input::new(&view.descriptor_path).id("descriptor-path"),
            )))
            .child(
                Button::new("load-descriptor")
                    .primary()
                    .icon(AssetIcon::FolderOpen)
                    .label("Load")
                    .on_click(cx.listener(|view, _, window, cx| view.load_descriptor(window, cx))),
            )
            .into_any_element(),
    );
    account_rows.push(
        h_flex()
            .gap_2()
            .child(
                Button::new("saved-account-address")
                    .icon(AssetIcon::Copy)
                    .label("Show address")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.restore_descriptor_address(window, cx)
                    })),
            )
            .child(
                Button::new("scan-account")
                    .icon(AssetIcon::Search)
                    .label("Scan account")
                    .on_click(cx.listener(|view, _, _, cx| view.scan_account(cx))),
            )
            .child(
                Button::new("next-receive-address")
                    .icon(AssetIcon::ArrowDown)
                    .label("Next receiving address")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.show_next_receive_address(window, cx)
                    })),
            )
            .child(
                Button::new("forget-descriptor")
                    .icon(AssetIcon::Delete)
                    .label("Forget account")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.forget_descriptor(window, cx)),
                    ),
            )
            .into_any_element(),
    );

    let mut discovery_rows: Vec<AnyElement> = Vec::new();
    match &view.discovery {
        Some(discovery) => {
            discovery_rows.push(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(pill(
                        if discovery.complete() {
                            "complete"
                        } else {
                            "incomplete"
                        },
                        if discovery.complete() {
                            Tone::Success
                        } else {
                            Tone::Warning
                        },
                        cx,
                    ))
                    .child(mono_value(
                        format!(
                            "{} CKB live · {} scanned",
                            format_ckb(discovery.live_capacity_shannons),
                            discovery.receiving.scanned_addresses
                                + discovery.change.scanned_addresses
                        ),
                        cx,
                    ))
                    .into_any_element(),
            );
            discovery_rows.push(table_header(
                vec![
                    column("Branch", Some(px(84.0)), cx),
                    column("#", Some(px(40.0)), cx),
                    column("Address", None, cx),
                    column("Capacity", Some(px(110.0)), cx),
                ],
                cx,
            ));
            for (position, address) in discovery
                .receiving
                .used
                .iter()
                .chain(&discovery.change.used)
                .enumerate()
            {
                discovery_rows.push(
                    h_flex()
                        .id(("discovered-address", position))
                        .gap_3()
                        .items_center()
                        .py_1()
                        .child(div().w(px(84.0)).flex_shrink_0().child(pill(
                            format!("{:?}", address.branch),
                            Tone::Neutral,
                            cx,
                        )))
                        .child(
                            div()
                                .w(px(40.0))
                                .flex_shrink_0()
                                .child(mono_value(address.index.to_string(), cx)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(mono_value(short_middle(&address.address, 16, 10), cx)),
                        )
                        .child(div().w(px(110.0)).flex_shrink_0().child(mono_value(
                            format!("{} CKB", format_ckb(address.live_capacity_shannons)),
                            cx,
                        )))
                        .into_any_element(),
                );
            }
        }
        None => discovery_rows.push(empty_state(
            "accounts-discovery-empty",
            "Scan the saved account to list used addresses.",
            cx,
        )),
    }

    v_flex()
        .gap_4()
        .child(card(
            "accounts-saved",
            "Saved accounts",
            Some("Public descriptors only; switching never unlocks a vault."),
            cx,
            account_rows,
        ))
        .child(card(
            "accounts-scan",
            "Discovery",
            Some("A scan needs a synced full node and reports completeness."),
            cx,
            discovery_rows,
        ))
        .into_any_element()
}

fn render_keys(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let warning = h_flex()
        .gap_3()
        .items_start()
        .p_3()
        .rounded(cx.theme().radius)
        .bg(cx.theme().danger.opacity(0.10))
        .border_1()
        .border_color(cx.theme().danger.opacity(0.35))
        .child(
            div()
                .text_color(cx.theme().danger)
                .child(AssetIcon::TriangleAlert),
        )
        .child(
            v_flex()
                .gap(px(2.0))
                .child(
                    Label::new("Development preview")
                        .text_sm()
                        .text_color(cx.theme().danger)
                        .font_weight(gpui::FontWeight::MEDIUM),
                )
                .child(muted(
                    cx,
                    "Desktop secret input has not had an independent memory review. Use disposable testnet funds and keep a separate backup of every vault and password.",
                )),
        )
        .into_any_element();

    let mnemonic = vec![
        field(
            cx,
            "New vault file",
            Input::new(&view.import_vault_path).id("import-vault-path"),
        ),
        field(
            cx,
            "Recovery phrase",
            Input::new(&view.import_phrase).id("import-phrase"),
        ),
        h_flex()
            .gap_2()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "New password",
                Input::new(&view.import_password).id("import-password"),
            )))
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Confirm password",
                Input::new(&view.import_password_confirm).id("import-password-confirm"),
            )))
            .into_any_element(),
        h_flex()
            .gap_2()
            .child(
                Button::new("import-mnemonic")
                    .primary()
                    .icon(AssetIcon::Key)
                    .label("Import phrase")
                    .on_click(cx.listener(|view, _, window, cx| view.import_mnemonic(window, cx))),
            )
            .child(
                Button::new("generate-mnemonic")
                    .icon(AssetIcon::Plus)
                    .label("Create a wallet")
                    .on_click(cx.listener(|view, _, _, cx| view.open_wallet_wizard(cx))),
            )
            .into_any_element(),
    ];

    let keystore = vec![
        field(
            cx,
            "Original keystore file",
            Input::new(&view.legacy_source_path).id("legacy-source-path"),
        ),
        field(
            cx,
            "Original keystore password",
            Input::new(&view.legacy_source_password).id("legacy-source-password"),
        ),
        field(
            cx,
            "New master-key vault file",
            Input::new(&view.legacy_vault_path).id("legacy-vault-path"),
        ),
        h_flex()
            .gap_2()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "New vault password",
                Input::new(&view.legacy_new_password).id("legacy-new-password"),
            )))
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Confirm password",
                Input::new(&view.legacy_new_password_confirm).id("legacy-new-password-confirm"),
            )))
            .into_any_element(),
        actions(vec![
            Button::new("import-legacy-keystore")
                .primary()
                .icon(AssetIcon::FileText)
                .label("Import keystore")
                .on_click(
                    cx.listener(|view, _, window, cx| view.import_legacy_keystore(window, cx)),
                )
                .into_any_element(),
        ]),
    ];

    let post_quantum = vec![
        field(
            cx,
            "New post-quantum vault file",
            Input::new(&view.pq_vault_path).id("pq-vault-path"),
        ),
        field(
            cx,
            "Offline recovery key",
            Input::new(&view.pq_recovery_key).id("pq-recovery-key"),
        ),
        h_flex()
            .gap_2()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "New password",
                Input::new(&view.pq_password).id("pq-password"),
            )))
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Confirm password",
                Input::new(&view.pq_password_confirm).id("pq-password-confirm"),
            )))
            .into_any_element(),
        h_flex()
            .gap_2()
            .child(
                Button::new("import-pq-key")
                    .primary()
                    .icon(AssetIcon::Key)
                    .label("Restore key")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.import_post_quantum_key(window, cx)),
                    ),
            )
            .child(
                Button::new("generate-pq-key")
                    .icon(AssetIcon::Plus)
                    .label("Create key")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.generate_post_quantum_key(window, cx)
                    })),
            )
            .into_any_element(),
    ];

    let backup = vec![
        field(
            cx,
            "Backup vault file",
            Input::new(&view.recovery_vault_path).id("recovery-vault-path"),
        ),
        field(
            cx,
            "Backup vault password",
            Input::new(&view.recovery_password).id("recovery-password"),
        ),
        muted(
            cx,
            "Unlocks the copied vault and compares it with the selected account.",
        ),
        actions(vec![
            Button::new("check-backup-recovery")
                .primary()
                .icon(AssetIcon::CircleCheck)
                .label("Check backup recovery")
                .on_click(cx.listener(|view, _, window, cx| view.check_backup_recovery(window, cx)))
                .into_any_element(),
        ]),
    ];

    v_flex()
        .gap_4()
        .child(warning)
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(v_flex().flex_1().min_w_0().child(card(
                    "keys-mnemonic",
                    "Mnemonic vault",
                    Some("BIP-39 phrase on the Neuron account path."),
                    cx,
                    mnemonic,
                )))
                .child(v_flex().flex_1().min_w_0().child(card(
                    "keys-keystore",
                    "Neuron keystore",
                    Some("Converts a Lumos v3 keystore into a separate vault."),
                    cx,
                    keystore,
                ))),
        )
        .child(
            h_flex()
                .gap_4()
                .items_start()
                .child(v_flex().flex_1().min_w_0().child(card(
                    "keys-pq",
                    "Post-quantum key",
                    Some("Separate SLH-DSA key; a mnemonic cannot recover it."),
                    cx,
                    post_quantum,
                )))
                .child(v_flex().flex_1().min_w_0().child(card(
                    "keys-backup",
                    "Backup check",
                    Some("Verify a copied vault before funding its address."),
                    cx,
                    backup,
                ))),
        )
        .into_any_element()
}

fn render_send(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut pq_buttons: Vec<AnyElement> = Vec::new();
    for (index, descriptor) in view.portfolio.accounts().iter().enumerate() {
        if !matches!(
            descriptor.recovery_requirement(),
            RecoveryRequirement::SeparatePostQuantumSecretKey
        ) || descriptor.network() != neuron_core::DescriptorNetwork::Testnet
        {
            continue;
        }
        let Ok(receiver) = descriptor.post_quantum_address() else {
            continue;
        };
        pq_buttons.push(
            Button::new(format!("pq-receiver-{index}"))
                .icon(AssetIcon::Bot)
                .label(format!("Post-quantum account {}", index + 1))
                .on_click(cx.listener(move |view, _, window, cx| {
                    view.send_receiver
                        .update(cx, |input, cx| input.set_value(receiver.clone(), window, cx));
                    view.status = "Post-quantum receiver copied into the transfer planner. Confirm its recovery backup before sending.".into();
                    cx.notify();
                }))
                .into_any_element(),
        );
    }

    let ckb = vec![
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Receiver address",
                Input::new(&view.send_receiver).id("send-receiver"),
            )))
            .child(v_flex().w(px(190.0)).flex_shrink_0().child(field(
                cx,
                "Amount in shannons",
                Input::new(&view.send_amount).id("send-amount"),
            )))
            .into_any_element(),
        muted(
            cx,
            "Uses the sender address chosen in Send CKB, with its index and branch.",
        ),
        h_flex()
            .gap_3()
            .items_end()
            .child(
                Button::new("send-branch-advanced")
                    .icon(AssetIcon::ChevronsUpDown)
                    .label(format!("{:?}", view.send_branch))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.send_branch = match view.send_branch {
                            Branch::Receiving => Branch::Change,
                            Branch::Change => Branch::Receiving,
                        };
                        view.plan_review = None;
                        cx.notify();
                    })),
            )
            .child(v_flex().w(px(170.0)).flex_shrink_0().child(field(
                cx,
                "Fee rate (shannons/kB)",
                Input::new(&view.send_fee_rate).id("send-fee-rate-advanced"),
            )))
            .child(div().flex_1())
            .child(
                Button::new("send-all-toggle")
                    .icon(AssetIcon::Layers)
                    .label(if view.send_all {
                        "Send all: on"
                    } else {
                        "Send all: off"
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.send_all = !view.send_all;
                        view.plan_review = None;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        field(
            cx,
            "New unsigned package file",
            Input::new(&view.send_package_path).id("send-package-path"),
        ),
        v_flex()
            .items_start()
            .gap_1()
            .children(pq_buttons)
            .into_any_element(),
        h_flex()
            .gap_2()
            .child(
                Button::new("plan-plain-send")
                    .primary()
                    .icon(AssetIcon::ArrowUp)
                    .label("Save unsigned CKB package")
                    .on_click(cx.listener(|view, _, _, cx| view.plan_plain_send(cx))),
            )
            .child(
                Button::new("plan-pq-send")
                    .icon(AssetIcon::Bot)
                    .label("Save post-quantum package")
                    .on_click(cx.listener(|view, _, _, cx| view.plan_post_quantum_send(cx))),
            )
            .into_any_element(),
    ];

    let token = vec![
        h_flex()
            .gap_2()
            .items_center()
            .child(pill(
                if view.token_sudt { "sUDT" } else { "xUDT" },
                Tone::Accent,
                cx,
            ))
            .child(
                Button::new("token-standard")
                    .icon(AssetIcon::RefreshCw)
                    .label("Switch standard")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.token_sudt = !view.token_sudt;
                        view.token_review = None;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("token-receiver-from-scan")
                    .icon(AssetIcon::ArrowDown)
                    .label("Use next scanned address")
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
                                view.token_receiver.update(cx, |input, cx| {
                                    input.set_value(address, window, cx)
                                });
                                view.status = "Copied the scan-derived receiving address. Confirm it is unused for this token.".into();
                            }
                            None => {
                                view.status = "Run a complete account scan before using a scan-derived receiving address.".into();
                            }
                        }
                        cx.notify();
                    })),
            )
            .into_any_element(),
        field(
            cx,
            "Type args in hex",
            Input::new(&view.token_type_args).id("token-type-args"),
        ),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Receiver address",
                Input::new(&view.token_receiver).id("token-receiver"),
            )))
            .child(v_flex().w(px(150.0)).flex_shrink_0().child(field(
                cx,
                "Token units",
                Input::new(&view.token_amount).id("token-amount"),
            )))
            .child(v_flex().w(px(120.0)).flex_shrink_0().child(field(
                cx,
                "Index",
                Input::new(&view.token_index).id("token-index"),
            )))
            .child(v_flex().w(px(170.0)).flex_shrink_0().child(field(
                cx,
                "Fee rate (shannons/kB)",
                Input::new(&view.token_fee_rate).id("token-fee-rate"),
            )))
            .into_any_element(),
        field(
            cx,
            "New unsigned token package file",
            Input::new(&view.token_package_path).id("token-package-path"),
        ),
        actions(vec![
            Button::new("plan-token-send")
                .primary()
                .icon(AssetIcon::Coins)
                .label("Save unsigned token package")
                .on_click(cx.listener(|view, _, _, cx| view.plan_token_send(cx)))
                .into_any_element(),
        ]),
    ];

    let mut sign_ckb: Vec<AnyElement> = Vec::new();
    let lines = package_lines(view);
    if !lines.is_empty() {
        sign_ckb.push(inset(
            "send-review-lines",
            cx,
            lines
                .into_iter()
                .map(|line| mono(line).into_any_element())
                .collect(),
        ));
    }
    sign_ckb.push(field(
        cx,
        "Unsigned package file",
        Input::new(&view.offline_unsigned_path).id("offline-unsigned-path"),
    ));
    sign_ckb.push(
        h_flex()
            .gap_2()
            .child(
                Button::new("load-unsigned-package")
                    .icon(AssetIcon::Search)
                    .label("Verify CKB")
                    .on_click(cx.listener(|view, _, _, cx| view.load_unsigned_package(cx))),
            )
            .child(
                Button::new("load-pq-unsigned-package")
                    .icon(AssetIcon::Search)
                    .label("Verify post-quantum")
                    .on_click(cx.listener(|view, _, _, cx| view.load_post_quantum_unsigned(cx))),
            )
            .into_any_element(),
    );
    sign_ckb.push(
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Signer vault file",
                Input::new(&view.offline_vault_path).id("offline-vault-path"),
            )))
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "New signed package file",
                Input::new(&view.offline_signed_path).id("offline-signed-path"),
            )))
            .into_any_element(),
    );
    sign_ckb.push(
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Vault password",
                Input::new(&view.offline_password).id("offline-password"),
            )))
            .child(v_flex().w(px(140.0)).flex_shrink_0().child(field(
                cx,
                "Type SIGN",
                Input::new(&view.offline_confirm).id("offline-confirm"),
            )))
            .into_any_element(),
    );
    sign_ckb.push(
        h_flex()
            .gap_2()
            .child(
                Button::new("sign-loaded-package")
                    .primary()
                    .icon(AssetIcon::Key)
                    .label("Sign CKB package")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.sign_loaded_package(window, cx)),
                    ),
            )
            .child(
                Button::new("sign-loaded-pq-package")
                    .icon(AssetIcon::Key)
                    .label("Sign post-quantum package")
                    .on_click(
                        cx.listener(|view, _, window, cx| {
                            view.sign_loaded_post_quantum(window, cx)
                        }),
                    ),
            )
            .into_any_element(),
    );

    let sign_token = vec![
        field(
            cx,
            "Unsigned token package file",
            Input::new(&view.token_load_path).id("token-load-path"),
        ),
        actions(vec![
            Button::new("load-token-package")
                .icon(AssetIcon::Search)
                .label("Verify token package")
                .on_click(cx.listener(|view, _, _, cx| view.load_token_package(cx)))
                .into_any_element(),
        ]),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Token signer vault file",
                Input::new(&view.token_vault_path).id("token-vault-path"),
            )))
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "New signed token package file",
                Input::new(&view.token_signed_path).id("token-signed-path"),
            )))
            .into_any_element(),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Token vault password",
                Input::new(&view.token_password).id("token-password"),
            )))
            .child(v_flex().w(px(140.0)).flex_shrink_0().child(field(
                cx,
                "Type SIGN",
                Input::new(&view.token_confirm).id("token-confirm"),
            )))
            .into_any_element(),
        actions(vec![
            Button::new("sign-loaded-token")
                .primary()
                .icon(AssetIcon::Key)
                .label("Sign token package")
                .on_click(cx.listener(|view, _, window, cx| view.sign_loaded_token(window, cx)))
                .into_any_element(),
        ]),
    ];

    let submit_ckb = vec![
        field(
            cx,
            "Signed package file",
            Input::new(&view.submit_signed_path).id("submit-signed-path"),
        ),
        h_flex()
            .gap_2()
            .child(
                Button::new("load-signed-package")
                    .icon(AssetIcon::Search)
                    .label("Verify CKB")
                    .on_click(cx.listener(|view, _, _, cx| view.load_signed_package(cx))),
            )
            .child(
                Button::new("load-signed-pq-package")
                    .icon(AssetIcon::Search)
                    .label("Verify post-quantum")
                    .on_click(cx.listener(|view, _, _, cx| view.load_post_quantum_signed(cx))),
            )
            .into_any_element(),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().w(px(160.0)).flex_shrink_0().child(field(
                cx,
                "Type SEND",
                Input::new(&view.submit_confirm).id("submit-confirm"),
            )))
            .child(div().flex_1())
            .child(
                Button::new("submit-loaded-package")
                    .primary()
                    .icon(AssetIcon::Send)
                    .label("Submit CKB transaction")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.submit_loaded_package(window, cx)),
                    ),
            )
            .child(
                Button::new("submit-loaded-pq-package")
                    .icon(AssetIcon::Send)
                    .label("Submit post-quantum transaction")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.submit_loaded_post_quantum(window, cx)
                    })),
            )
            .into_any_element(),
    ];

    let submit_token = vec![
        muted(
            cx,
            "Uses the signed token file from the token signing card above.",
        ),
        actions(vec![
            Button::new("load-signed-token")
                .icon(AssetIcon::Search)
                .label("Verify signed token package")
                .on_click(cx.listener(|view, _, _, cx| view.load_signed_token(cx)))
                .into_any_element(),
        ]),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().w(px(160.0)).flex_shrink_0().child(field(
                cx,
                "Type SEND",
                Input::new(&view.token_submit_confirm).id("token-submit-confirm"),
            )))
            .child(div().flex_1())
            .child(
                Button::new("submit-loaded-token")
                    .primary()
                    .icon(AssetIcon::Send)
                    .label("Submit token transaction")
                    .on_click(
                        cx.listener(|view, _, window, cx| view.submit_loaded_token(window, cx)),
                    ),
            )
            .into_any_element(),
    ];

    let from_address = view
        .descriptor
        .as_ref()
        .and_then(|descriptor| {
            view.send_index
                .read(cx)
                .value()
                .parse::<u32>()
                .ok()
                .and_then(|index| descriptor.address(view.send_branch, index).ok())
        })
        .unwrap_or_else(|| "Enter a valid sender index".into());
    let mut quick: Vec<AnyElement> = vec![
        h_flex()
            .gap_3()
            .items_end()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(muted(cx, "From · selected account address"))
                    .child(mono_value(from_address, cx)),
            )
            .child(v_flex().w(px(110.0)).flex_shrink_0().child(field(
                cx,
                "Index",
                Input::new(&view.send_index).id("send-index"),
            )))
            .child(
                Button::new("send-branch")
                    .icon(AssetIcon::ChevronsUpDown)
                    .label(format!("{:?}", view.send_branch))
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.send_branch = match view.send_branch {
                            Branch::Receiving => Branch::Change,
                            Branch::Change => Branch::Receiving,
                        };
                        view.quick_plan = None;
                        cx.notify();
                    })),
            )
            .into_any_element(),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "To · CKB address",
                Input::new(&view.quick_receiver).id("quick-receiver"),
            )))
            .child(v_flex().w(px(170.0)).flex_shrink_0().child(field(
                cx,
                "Amount (CKB)",
                Input::new(&view.quick_amount).id("quick-amount"),
            )))
            .child(
                Button::new("quick-send-all")
                    .icon(AssetIcon::Layers)
                    .label(if view.quick_all {
                        "All: on"
                    } else {
                        "All: off"
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.quick_all = !view.quick_all;
                        view.quick_plan = None;
                        cx.notify();
                    })),
            )
            .child(
                v_flex()
                    .w(px(200.0))
                    .flex_shrink_0()
                    .gap_1()
                    .child(field(
                        cx,
                        "Fee (shannons/kB)",
                        Input::new(&view.quick_fee_rate).id("quick-fee-rate"),
                    ))
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("quick-read-fees")
                                    .xsmall()
                                    .label("Read node rates")
                                    .on_click(
                                        cx.listener(|view, _, _, cx| view.check_fee_quote(cx)),
                                    ),
                            )
                            .children(view.fee_quote.as_ref().map(|quote| {
                                let baseline = quote.baseline_shannons_per_kilo;
                                Button::new("quick-use-fees")
                                    .xsmall()
                                    .label(format!("Use {}", format_shannons(baseline)))
                                    .on_click(cx.listener(move |view, _, window, cx| {
                                        view.quick_fee_rate.update(cx, |input, cx| {
                                            input.set_value(baseline.to_string(), window, cx)
                                        });
                                        view.status =
                                            "Checked fee baseline copied into the send form."
                                                .into();
                                        cx.notify();
                                    }))
                                    .into_any_element()
                            })),
                    ),
            )
            .into_any_element(),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Vault file",
                Input::new(&view.quick_vault_path).id("quick-vault-path"),
            )))
            .child(actions(vec![
                Button::new("plan-quick-send")
                    .primary()
                    .icon(AssetIcon::ArrowUp)
                    .label(if view.quick_all {
                        "Review send-all"
                    } else {
                        "Review transfer"
                    })
                    .on_click(cx.listener(|view, _, _, cx| view.plan_quick_ckb_send(cx)))
                    .into_any_element(),
            ]))
            .into_any_element(),
    ];
    if let Some(progress) = view
        .sync_progress
        .as_ref()
        .filter(|progress| !progress.synced)
    {
        {
            quick.insert(
                0,
                h_flex()
                    .gap_3()
                    .items_center()
                    .p_3()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().warning.opacity(0.12))
                    .border_1()
                    .border_color(cx.theme().warning.opacity(0.35))
                    .child(
                        div()
                            .text_color(cx.theme().warning)
                            .child(AssetIcon::TriangleAlert),
                    )
                    .child(muted(
                        cx,
                        format!(
                            "The selected node is still syncing ({}%, {} blocks behind). Balances, cell selection, and sends may be incomplete.",
                            progress.percent,
                            format_shannons(progress.blocks_behind)
                        ),
                    ))
                    .into_any_element(),
            );
        }
    }
    if let Some(plan) = &view.quick_plan {
        quick.push(inset(
            "quick-send-review",
            cx,
            vec![
                kv_row(
                    "quick-review-to",
                    "Recipient",
                    short_middle(&plan.receiver, 14, 10),
                    cx,
                ),
                kv_row(
                    "quick-review-amount",
                    "Amount",
                    format!("{} CKB", format_ckb(plan.amount_shannons)),
                    cx,
                ),
                kv_row(
                    "quick-review-fee",
                    "Network fee",
                    format!("{} shannons", format_shannons(plan.fee_shannons)),
                    cx,
                ),
                kv_row(
                    "quick-review-total",
                    "Total",
                    format!(
                        "{} CKB",
                        format_ckb(plan.amount_shannons + plan.fee_shannons)
                    ),
                    cx,
                ),
                kv_row(
                    "quick-review-shape",
                    "Inputs / outputs",
                    format!("{} / {}", plan.input_count, plan.output_count),
                    cx,
                ),
                kv_row(
                    "quick-review-hash",
                    "Unsigned hash",
                    format!("{:#x}", plan.transaction_hash),
                    cx,
                ),
            ],
        ));
        quick.push(
            h_flex()
                .gap_3()
                .items_end()
                .child(v_flex().flex_1().min_w_0().child(field(
                    cx,
                    "Vault password",
                    Input::new(&view.quick_password).id("quick-password"),
                )))
                .child(actions(vec![
                    Button::new("confirm-quick-send")
                        .primary()
                        .icon(AssetIcon::Send)
                        .label("Confirm and send")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.confirm_quick_ckb_send(window, cx)
                        }))
                        .into_any_element(),
                ]))
                .into_any_element(),
        );
        quick.push(muted(
            cx,
            "The password unlocks the vault in this process only; it is not written anywhere.",
        ));
    }
    if let Some(hash) = &view.quick_result {
        quick.push(
            h_flex()
                .gap_2()
                .items_center()
                .child(pill("submitted", Tone::Success, cx))
                .child(mono_value(hash.clone(), cx))
                .into_any_element(),
        );
    }

    let mut advanced: Vec<AnyElement> = vec![
        h_flex()
            .gap_2()
            .items_center()
            .child(
                Button::new("toggle-advanced-send")
                    .icon(if view.send_advanced {
                        AssetIcon::ChevronUp
                    } else {
                        AssetIcon::ChevronDown
                    })
                    .label(if view.send_advanced {
                        "Hide portable packages"
                    } else {
                        "Show portable packages"
                    })
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.send_advanced = !view.send_advanced;
                        cx.notify();
                    })),
            )
            .child(muted(
                cx,
                "Plan → sign → submit files for offline review, tokens, and post-quantum transfers.",
            ))
            .into_any_element(),
    ];
    if view.send_advanced {
        advanced.push(step_card(
            "send-plan-ckb",
            1,
            "Plan a CKB transfer",
            "Builds an unsigned package from one address. Nothing is broadcast.",
            cx,
            ckb,
        ));
        advanced.push(step_card(
            "send-plan-token",
            2,
            "Plan a token transfer",
            "Moves basic sUDT or xUDT units into the same portable package.",
            cx,
            token,
        ));
        advanced.push(step_card(
            "send-sign-ckb",
            3,
            "Review and sign · CKB and post-quantum",
            "Verify the file, inspect it with the CLI, then type SIGN.",
            cx,
            sign_ckb,
        ));
        advanced.push(step_card(
            "send-sign-token",
            3,
            "Review and sign · token",
            "Token packages use their own vault and output file.",
            cx,
            sign_token,
        ));
        advanced.push(step_card(
            "send-submit-ckb",
            4,
            "Submit · CKB and post-quantum",
            "Validates on the node, records the hash, then broadcasts.",
            cx,
            submit_ckb,
        ));
        advanced.push(step_card(
            "send-submit-token",
            4,
            "Submit · token",
            "Broadcasts the reviewed token transaction on testnet.",
            cx,
            submit_token,
        ));
    }

    v_flex()
        .gap_4()
        .child(card(
            "send-quick",
            "Send CKB",
            Some("Address and amount are enough: review, unlock, broadcast."),
            cx,
            quick,
        ))
        .child(card(
            "send-advanced",
            "Advanced · portable packages",
            None,
            cx,
            advanced,
        ))
        .into_any_element()
}

#[allow(dead_code)]
fn unused_step_cards_removed() {
    unreachable!();
}

fn package_lines(view: &AppView) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some((review, path)) = &view.plan_review {
        lines.push(format!("unsigned CKB  {path}"));
        lines.push(format!(
            "  {} → {} · {} shannons · fee {}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.amount_shannons),
            format_shannons(review.fee_shannons)
        ));
        lines.push(format!(
            "  {:?} #{} · {} inputs · {} outputs · {:#x}",
            review.sender_branch,
            review.sender_index,
            review.input_count,
            review.output_count,
            review.transaction_hash
        ));
    }
    if let Some((review, path)) = &view.pq_plan_review {
        lines.push(format!("unsigned PQ   {path}"));
        lines.push(format!(
            "  {} → {} · {} shannons · fee {} · {:#x}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.amount_shannons),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some((review, path)) = &view.token_review {
        lines.push(format!("unsigned {}  {path}", review.standard.label()));
        lines.push(format!(
            "  {} → {} · {} units · fee {}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_units(&review.amount),
            format_shannons(review.fee_shannons)
        ));
        lines.push(format!(
            "  {:?} #{} · {} token inputs · {} outputs · {:#x}",
            review.sender_branch,
            review.sender_index,
            review.token_input_count,
            review.output_count,
            review.transaction_hash
        ));
    }
    if let Some((_, review)) = &view.loaded_package {
        lines.push(format!(
            "loaded CKB    {} → {} · fee {} · {:#x}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some((_, review)) = &view.loaded_pq_unsigned {
        lines.push(format!(
            "loaded PQ     {} → {} · fee {} · {:#x}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some((_, review)) = &view.token_loaded {
        lines.push(format!(
            "loaded {}    {} → {} · fee {} · {:#x}",
            review.standard.label(),
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some((hash, path)) = &view.signed_result {
        lines.push(format!("signed CKB    {path}"));
        lines.push(format!("  {hash}"));
    }
    if let Some((hash, path)) = &view.token_signed_result {
        lines.push(format!("signed token  {path}"));
        lines.push(format!("  {hash}"));
    }
    if let Some((_, review)) = &view.loaded_signed {
        lines.push(format!(
            "ready CKB     {} → {} · fee {} · {:#x}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some((_, review)) = &view.loaded_pq_signed {
        lines.push(format!(
            "ready PQ      {} → {} · fee {} · {:#x}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some((_, review)) = &view.token_loaded_signed {
        lines.push(format!(
            "ready token   {} → {} · fee {} · {:#x}",
            short_middle(&review.sender, 10, 8),
            short_middle(&review.receiver, 10, 8),
            format_shannons(review.fee_shannons),
            review.transaction_hash
        ));
    }
    if let Some(hash) = &view.submitted_hash {
        lines.push(format!("submitted     {hash}"));
    }
    if let Some(hash) = &view.token_submitted_hash {
        lines.push(format!("submitted     {hash}"));
    }
    lines
}

fn render_assets(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut overview: Vec<AnyElement> = vec![
        h_flex()
            .gap_2()
            .child(
                Button::new("check-assets")
                    .primary()
                    .icon(AssetIcon::Coins)
                    .label("Address assets")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Assets, cx))),
            )
            .child(
                Button::new("check-acp")
                    .icon(AssetIcon::HandCoins)
                    .label("ACP cells")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Acp, cx))),
            )
            .child(
                Button::new("check-account-assets")
                    .icon(AssetIcon::Layers)
                    .label("Account assets")
                    .on_click(cx.listener(|view, _, _, cx| view.check_account_assets(cx))),
            )
            .into_any_element(),
    ];
    if let Some(assets) = &view.assets {
        overview.push(
            h_flex()
                .gap_2()
                .child(stat_tile(
                    "assets-total",
                    "Live capacity",
                    format_ckb(assets.balance.total_shannons),
                    "CKB",
                    Tone::Neutral,
                    cx,
                ))
                .child(stat_tile(
                    "assets-live-cells",
                    "Live cells",
                    assets.balance.live_cells.to_string(),
                    "cells",
                    Tone::Accent,
                    cx,
                ))
                .child(stat_tile(
                    "assets-token-types",
                    "Token types",
                    assets.tokens.len().to_string(),
                    "recognized",
                    Tone::Info,
                    cx,
                ))
                .child(stat_tile(
                    "assets-unknown",
                    "Unknown typed",
                    assets.unrecognized_typed_cells.to_string(),
                    "cells",
                    Tone::Warning,
                    cx,
                ))
                .into_any_element(),
        );
        overview.push(muted(
            cx,
            format!(
                "Indexer block {} · {} plain · {} DAO",
                assets.balance.indexer_tip,
                format_shannons(assets.balance.plain_shannons),
                format_shannons(assets.balance.dao_shannons)
            ),
        ));
    }

    let mut token_rows: Vec<AnyElement> = Vec::new();
    match &view.assets {
        Some(assets) if !assets.tokens.is_empty() => {
            token_rows.push(table_header(
                vec![
                    column("Token", Some(px(84.0)), cx),
                    column("Amount", Some(px(160.0)), cx),
                    column("Cells", Some(px(60.0)), cx),
                    column("Type args", None, cx),
                ],
                cx,
            ));
            for (position, token) in assets.tokens.iter().enumerate() {
                token_rows.push(
                    h_flex()
                        .id(("token-row", position))
                        .gap_3()
                        .items_center()
                        .py_1()
                        .child(div().w(px(84.0)).flex_shrink_0().child(pill(
                            token_label(token.kind),
                            token_tone(token.kind),
                            cx,
                        )))
                        .child(
                            div().w(px(160.0)).flex_shrink_0().child(
                                Label::new(format_units(&token.amount))
                                    .text_sm()
                                    .font_family(cx.theme().mono_font_family.clone()),
                            ),
                        )
                        .child(
                            div()
                                .w(px(60.0))
                                .flex_shrink_0()
                                .child(mono_value(token.live_cells.to_string(), cx)),
                        )
                        .child(div().flex_1().min_w_0().child(mono_value(
                            short_middle(&format!("{:?}", token.type_script.args), 18, 8),
                            cx,
                        )))
                        .into_any_element(),
                );
            }
        }
        Some(_) => token_rows.push(empty_state(
            "tokens-empty",
            "No recognized sUDT or xUDT at this address.",
            cx,
        )),
        None => token_rows.push(empty_state(
            "tokens-idle",
            "Check address assets to list tokens.",
            cx,
        )),
    }

    let mut acp_card: Option<AnyElement> = None;
    if let Some((address, assets)) = &view.acp_assets {
        let mut rows: Vec<AnyElement> = vec![
            h_flex()
                .gap_2()
                .items_center()
                .child(pill("ACP", Tone::Info, cx))
                .child(mono_value(short_middle(address, 16, 10), cx))
                .child(mono_value(
                    format!(
                        "{} CKB · {} cells",
                        format_ckb(assets.balance.total_shannons),
                        assets.balance.live_cells
                    ),
                    cx,
                ))
                .into_any_element(),
        ];
        if assets.tokens.is_empty() {
            rows.push(muted(cx, "No recognized token cells at this lock."));
        }
        for (position, token) in assets.tokens.iter().enumerate() {
            rows.push(
                h_flex()
                    .id(("acp-token-row", position))
                    .gap_3()
                    .items_center()
                    .child(pill(token_label(token.kind), token_tone(token.kind), cx))
                    .child(
                        Label::new(format_units(&token.amount))
                            .text_sm()
                            .font_family(cx.theme().mono_font_family.clone()),
                    )
                    .child(mono_value(
                        short_middle(&format!("{:?}", token.type_script.args), 18, 8),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
        acp_card = Some(card("assets-acp", "Anyone-Can-Pay", None, cx, rows));
    }

    let mut account_card: Option<AnyElement> = None;
    if let Some(assets) = &view.account_inventory {
        let mut rows: Vec<AnyElement> = vec![
            h_flex()
                .gap_2()
                .child(stat_tile(
                    "account-assets-total",
                    "Account capacity",
                    format_ckb(assets.live_capacity_shannons),
                    "CKB",
                    Tone::Neutral,
                    cx,
                ))
                .child(stat_tile(
                    "account-assets-addresses",
                    "Used addresses",
                    assets.queried_addresses.to_string(),
                    "scanned",
                    Tone::Accent,
                    cx,
                ))
                .into_any_element(),
            muted(
                cx,
                format!(
                    "Indexer tips {:?}–{:?}; per-address reads are sequential.",
                    assets.indexer_tip_min, assets.indexer_tip_max
                ),
            ),
        ];
        for (position, token) in assets.tokens.iter().enumerate() {
            rows.push(
                h_flex()
                    .id(("account-token-row", position))
                    .gap_3()
                    .items_center()
                    .child(pill(token_label(token.kind), token_tone(token.kind), cx))
                    .child(
                        Label::new(format_units(&token.amount))
                            .text_sm()
                            .font_family(cx.theme().mono_font_family.clone()),
                    )
                    .child(mono_value(format!("{} cells", token.live_cells), cx))
                    .into_any_element(),
            );
        }
        account_card = Some(card(
            "assets-account",
            "Account-wide assets",
            None,
            cx,
            rows,
        ));
    }

    let current_address = view.address.read(cx).value().to_string();
    let owns_current_address = view
        .descriptor
        .as_ref()
        .and_then(|descriptor| watch_address(descriptor, view.network).ok())
        .is_some_and(|address| address == current_address);
    let mut cells: Vec<AnyElement> = vec![
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Cell note for local protection",
                Input::new(&view.cell_note).id("cell-note"),
            )))
            .child(pill(
                format!("{} selected for next plan", view.selected_cells.len()),
                if view.selected_cells.is_empty() {
                    Tone::Neutral
                } else {
                    Tone::Accent
                },
                cx,
            ))
            .into_any_element(),
    ];
    if let Some(assets) = &view.assets {
        if assets.cells.is_empty() {
            cells.push(empty_state("assets-cells-empty", "No live cells.", cx));
        } else {
            cells.push(table_header(
                vec![
                    column("Kind", Some(px(74.0)), cx),
                    column("Capacity", Some(px(120.0)), cx),
                    column("Outpoint", None, cx),
                    column("Token", Some(px(90.0)), cx),
                    column("State", Some(px(96.0)), cx),
                    column("Actions", Some(px(300.0)), cx),
                ],
                cx,
            ));
            for (position, cell) in assets.cells.iter().enumerate() {
                let hash = cell.out_point.tx_hash.clone();
                let index = cell.out_point.index.value();
                let protected = view
                    .protected_cells
                    .iter()
                    .any(|entry| entry.tx_hash == hash && entry.index == index);
                let protection_hash = hash.clone();
                let mut actions: Vec<AnyElement> = vec![
                    Button::new(format!("cell-protection-{position}"))
                        .icon(if protected {
                            AssetIcon::Lock
                        } else {
                            AssetIcon::Shield
                        })
                        .label(if protected { "Unprotect" } else { "Protect" })
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.update_cell_protection(
                                protection_hash.clone(),
                                index,
                                !protected,
                                cx,
                            )
                        }))
                        .into_any_element(),
                ];
                if matches!(cell.category, neuron_core::CellKind::Plain) && !protected {
                    let point = OutPoint::from(cell.out_point.clone());
                    let selected = view.selected_cells.contains(&point);
                    actions.push(
                        Button::new(format!("cell-selection-{position}"))
                            .icon(if selected {
                                AssetIcon::Minus
                            } else {
                                AssetIcon::Plus
                            })
                            .label(if selected { "Unselect" } else { "Select" })
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.toggle_selected_cell(point.clone(), cx)
                            }))
                            .into_any_element(),
                    );
                }
                cells.push(
                    h_flex()
                        .id(("cell-row", position))
                        .gap_3()
                        .items_center()
                        .py_1()
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .child(div().w(px(74.0)).flex_shrink_0().child(pill(
                            format!("{:?}", cell.category),
                            cell_tone(cell.category),
                            cx,
                        )))
                        .child(div().w(px(120.0)).flex_shrink_0().child(mono_value(
                            format!("{} CKB", format_ckb(cell.capacity_shannons)),
                            cx,
                        )))
                        .child(div().flex_1().min_w_0().child(mono_value(
                            format!("{}:{}", short_middle(&format!("{hash:#x}"), 10, 6), index),
                            cx,
                        )))
                        .child(
                            div().w(px(90.0)).flex_shrink_0().child(mono_value(
                                cell.token_amount
                                    .as_deref()
                                    .map(format_units)
                                    .unwrap_or_else(|| "—".into()),
                                cx,
                            )),
                        )
                        .child(div().w(px(96.0)).flex_shrink_0().child(pill(
                            if protected { "Protected" } else { "Available" },
                            if protected {
                                Tone::Warning
                            } else {
                                Tone::Neutral
                            },
                            cx,
                        )))
                        .child(
                            div()
                                .w(px(300.0))
                                .flex_shrink_0()
                                .child(h_flex().gap_2().children(actions)),
                        )
                        .into_any_element(),
                );
            }
            if !owns_current_address {
                cells.push(muted(
                    cx,
                    "These cells belong to a different address than the saved account.",
                ));
            }
        }
    } else {
        cells.push(empty_state(
            "assets-cells-idle",
            "Check address assets to list live cells.",
            cx,
        ));
    }

    let mut layout = v_flex()
        .gap_4()
        .child(card(
            "assets-overview",
            "Address assets",
            Some("Reads the address shown in Overview."),
            cx,
            overview,
        ))
        .child(card("assets-tokens", "Tokens", None, cx, token_rows));
    if let Some(acp) = acp_card {
        layout = layout.child(acp);
    }
    if let Some(account) = account_card {
        layout = layout.child(account);
    }
    layout
        .child(card(
            "assets-cells",
            "Live cells",
            Some("Protection is a local spending preference, not an on-chain lock."),
            cx,
            cells,
        ))
        .into_any_element()
}

fn render_tokens(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let checks = h_flex()
        .gap_2()
        .child(
            Button::new("s-udt-check-assets")
                .primary()
                .icon(AssetIcon::Coins)
                .label("Read tokens")
                .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Assets, cx))),
        )
        .child(
            Button::new("s-udt-check-acp")
                .icon(AssetIcon::HandCoins)
                .label("ACP cells")
                .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Acp, cx))),
        )
        .child(
            Button::new("s-udt-check-account")
                .icon(AssetIcon::Layers)
                .label("Account tokens")
                .on_click(cx.listener(|view, _, _, cx| view.check_account_assets(cx))),
        )
        .into_any_element();

    let mut address_tokens: Vec<AnyElement> = Vec::new();
    match &view.assets {
        Some(assets) if !assets.tokens.is_empty() => {
            address_tokens.push(table_header(
                vec![
                    column("Token", Some(px(84.0)), cx),
                    column("Amount", Some(px(160.0)), cx),
                    column("Cells", Some(px(60.0)), cx),
                    column("Type args", None, cx),
                ],
                cx,
            ));
            for (position, token) in assets.tokens.iter().enumerate() {
                address_tokens.push(
                    h_flex()
                        .id(("s-udt-row", position))
                        .gap_3()
                        .items_center()
                        .py_1()
                        .child(div().w(px(84.0)).flex_shrink_0().child(pill(
                            token_label(token.kind),
                            token_tone(token.kind),
                            cx,
                        )))
                        .child(
                            div().w(px(160.0)).flex_shrink_0().child(
                                Label::new(format_units(&token.amount))
                                    .text_sm()
                                    .font_family(cx.theme().mono_font_family.clone()),
                            ),
                        )
                        .child(
                            div()
                                .w(px(60.0))
                                .flex_shrink_0()
                                .child(mono_value(token.live_cells.to_string(), cx)),
                        )
                        .child(div().flex_1().min_w_0().child(mono_value(
                            short_middle(&format!("{:?}", token.type_script.args), 18, 8),
                            cx,
                        )))
                        .into_any_element(),
                );
            }
        }
        Some(_) => address_tokens.push(empty_state(
            "s-udt-empty",
            "No recognized sUDT or xUDT at this address.",
            cx,
        )),
        None => address_tokens.push(empty_state(
            "s-udt-idle",
            "Read tokens to list balances at the selected address.",
            cx,
        )),
    }

    let mut account_tokens: Vec<AnyElement> = Vec::new();
    match &view.account_inventory {
        Some(assets) => {
            account_tokens.push(muted(
                cx,
                format!(
                    "{} CKB across {} used addresses · tips {:?}–{:?}",
                    format_ckb(assets.live_capacity_shannons),
                    assets.queried_addresses,
                    assets.indexer_tip_min,
                    assets.indexer_tip_max
                ),
            ));
            for (position, token) in assets.tokens.iter().enumerate() {
                account_tokens.push(
                    h_flex()
                        .id(("s-udt-account-row", position))
                        .gap_3()
                        .items_center()
                        .py_1()
                        .child(pill(token_label(token.kind), token_tone(token.kind), cx))
                        .child(
                            Label::new(format_units(&token.amount))
                                .text_sm()
                                .font_family(cx.theme().mono_font_family.clone()),
                        )
                        .child(mono_value(format!("{} cells", token.live_cells), cx))
                        .into_any_element(),
                );
            }
        }
        None => account_tokens.push(empty_state(
            "s-udt-account-idle",
            "Read account tokens to aggregate the saved account.",
            cx,
        )),
    }

    v_flex()
        .gap_4()
        .child(card(
            "s-udt",
            "sUDT and xUDT",
            Some("Balances by exact type script for the selected address."),
            cx,
            {
                let mut rows = vec![checks];
                rows.extend(address_tokens);
                rows
            },
        ))
        .child(card(
            "s-udt-account",
            "Account-wide tokens",
            Some("Merged across the saved account's used addresses."),
            cx,
            account_tokens,
        ))
        .into_any_element()
}

fn render_dao(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut rows: Vec<AnyElement> = vec![
        h_flex()
            .gap_2()
            .child(
                Button::new("check-dao")
                    .primary()
                    .icon(AssetIcon::Landmark)
                    .label("Address DAO positions")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Dao, cx))),
            )
            .child(
                Button::new("check-account-dao")
                    .icon(AssetIcon::Layers)
                    .label("Account DAO positions")
                    .on_click(cx.listener(|view, _, _, cx| view.check_account_dao(cx))),
            )
            .into_any_element(),
        muted(
            cx,
            "Nominal capacity only; the 180-epoch claim stays a CLI flow.",
        ),
    ];
    if let Some(dao) = &view.dao {
        rows.push(muted(
            cx,
            format!(
                "{} positions at indexer block {}",
                dao.positions.len(),
                dao.indexer_tip
            ),
        ));
        for (position, entry) in dao.positions.iter().enumerate() {
            rows.push(
                h_flex()
                    .id(("dao-position", position))
                    .gap_3()
                    .items_center()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(pill(dao_label(entry.phase), dao_tone(entry.phase), cx))
                    .child(mono_value(
                        format!("{} CKB", format_ckb(entry.capacity_shannons)),
                        cx,
                    ))
                    .child(mono_value(
                        format!(
                            "{}:{}",
                            short_middle(&format!("{:#x}", entry.out_point.tx_hash), 10, 6),
                            entry.out_point.index.value()
                        ),
                        cx,
                    ))
                    .child(mono_value(format!("block {}", entry.block_number), cx))
                    .into_any_element(),
            );
        }
    }
    if let Some(dao) = &view.account_dao {
        rows.push(inset(
            "dao-account-summary",
            cx,
            vec![
                kv_row(
                    "dao-account-count",
                    "Account positions",
                    dao.positions.len().to_string(),
                    cx,
                ),
                kv_row(
                    "dao-account-capacity",
                    "Nominal capacity",
                    format!("{} CKB", format_ckb(dao.nominal_capacity_shannons)),
                    cx,
                ),
                muted(
                    cx,
                    format!(
                        "{} addresses · tips {:?}–{:?} · non-atomic",
                        dao.queried_addresses, dao.oldest_indexer_tip, dao.newest_indexer_tip
                    ),
                ),
            ],
        ));
        for (position, entry) in dao.positions.iter().enumerate() {
            rows.push(
                h_flex()
                    .id(("account-dao-position", position))
                    .gap_3()
                    .items_center()
                    .py_1()
                    .child(pill(
                        dao_label(entry.position.phase),
                        dao_tone(entry.position.phase),
                        cx,
                    ))
                    .child(mono_value(
                        format!("{} CKB", format_ckb(entry.position.capacity_shannons)),
                        cx,
                    ))
                    .child(mono_value(short_middle(&entry.address, 14, 8), cx))
                    .child(mono_value(
                        format!("block {}", entry.position.block_number),
                        cx,
                    ))
                    .into_any_element(),
            );
        }
    }
    if view.dao.is_none() && view.account_dao.is_none() {
        rows.push(empty_state(
            "dao-empty",
            "Run a DAO check to list deposit and withdrawal cells.",
            cx,
        ));
    }
    v_flex()
        .gap_4()
        .child(card("dao-positions", "DAO positions", None, cx, rows))
        .into_any_element()
}

fn render_history(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut committed: Vec<AnyElement> = vec![
        h_flex()
            .gap_2()
            .child(
                Button::new("check-history")
                    .primary()
                    .icon(AssetIcon::RefreshCw)
                    .label("Address history")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::History, cx))),
            )
            .child(
                Button::new("check-account-history")
                    .icon(AssetIcon::Layers)
                    .label("Account history")
                    .on_click(cx.listener(|view, _, _, cx| view.check_account_history(cx))),
            )
            .into_any_element(),
    ];
    let mut entries: Vec<(H256, u64, usize, usize, &'static str)> = Vec::new();
    if let Some(history) = &view.history {
        for entry in &history.entries {
            entries.push((
                entry.tx_hash.clone(),
                entry.block_number,
                entry.input_indices.len(),
                entry.output_indices.len(),
                "address",
            ));
        }
        committed.push(muted(
            cx,
            format!(
                "{}{} transactions through block {}",
                history.entries.len(),
                if history.complete { "" } else { "+" },
                history.indexer_tip
            ),
        ));
    }
    if let Some(history) = &view.account_history {
        for entry in &history.entries {
            entries.push((
                entry.tx_hash.clone(),
                entry.block_number,
                entry.input_indices.len(),
                entry.output_indices.len(),
                "account",
            ));
        }
        committed.push(muted(
            cx,
            format!(
                "{}{} account transactions · {} addresses · tips {:?}–{:?}",
                history.entries.len(),
                if history.complete { "" } else { "+" },
                history.queried_addresses,
                history.oldest_indexer_tip,
                history.newest_indexer_tip
            ),
        ));
    }
    if entries.is_empty() {
        committed.push(empty_state(
            "history-empty",
            "Run a history check to list committed transactions.",
            cx,
        ));
    } else {
        committed.push(table_header(
            vec![
                column("Transaction", None, cx),
                column("Block", Some(px(90.0)), cx),
                column("In", Some(px(50.0)), cx),
                column("Out", Some(px(50.0)), cx),
                column("Scope", Some(px(84.0)), cx),
            ],
            cx,
        ));
        for (position, (hash, block_number, inputs, outputs, scope)) in entries.iter().enumerate() {
            committed.push(
                h_flex()
                    .id(("history-row", position))
                    .gap_3()
                    .items_center()
                    .py_1()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(mono_value(short_middle(&format!("{hash:#x}"), 20, 10), cx)),
                    )
                    .child(
                        div()
                            .w(px(90.0))
                            .flex_shrink_0()
                            .child(mono_value(block_number.to_string(), cx)),
                    )
                    .child(
                        div()
                            .w(px(50.0))
                            .flex_shrink_0()
                            .child(mono_value(inputs.to_string(), cx)),
                    )
                    .child(
                        div()
                            .w(px(50.0))
                            .flex_shrink_0()
                            .child(mono_value(outputs.to_string(), cx)),
                    )
                    .child(
                        div()
                            .w(px(84.0))
                            .flex_shrink_0()
                            .child(pill(*scope, Tone::Accent, cx)),
                    )
                    .into_any_element(),
            );
        }
    }

    let mut journal: Vec<AnyElement> = vec![
        h_flex()
            .gap_2()
            .child(
                Button::new("load-journal")
                    .primary()
                    .icon(AssetIcon::RefreshCw)
                    .label("Load local transactions")
                    .on_click(cx.listener(|view, _, _, cx| view.load_journal(cx))),
            )
            .child(
                Button::new("refresh-all-journal")
                    .icon(AssetIcon::RotateCw)
                    .label("Refresh all")
                    .on_click(cx.listener(|view, _, _, cx| view.refresh_all_transactions(cx))),
            )
            .into_any_element(),
    ];
    if view.journal.is_empty() {
        journal.push(empty_state(
            "journal-empty",
            "No local submissions loaded. Unknown does not prove a send failed.",
            cx,
        ));
    } else {
        for (index, record) in view.journal.iter().enumerate() {
            let hash = format!("{:#x}", record.tx_hash);
            let status = record
                .chain_status
                .as_ref()
                .map(|status| format!("{status:?}").to_ascii_lowercase());
            let tone = match status.as_deref() {
                Some("committed") => Tone::Success,
                Some("rejected") => Tone::Danger,
                Some("pending") | Some("proposed") => Tone::Warning,
                _ => Tone::Neutral,
            };
            journal.push(
                h_flex()
                    .id(("journal-row", index))
                    .gap_3()
                    .items_center()
                    .py_1()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(mono_value(short_middle(&hash, 20, 10), cx)),
                    )
                    .child(pill(
                        status.unwrap_or_else(|| "not checked".into()),
                        tone,
                        cx,
                    ))
                    .child(mono_value(
                        match record.submission {
                            neuron_journal::Submission::Requested => "requested",
                            neuron_journal::Submission::Accepted => "accepted",
                        },
                        cx,
                    ))
                    .child(
                        Button::new(format!("refresh-tx-{index}"))
                            .icon(AssetIcon::RefreshCw)
                            .label("Refresh")
                            .on_click(cx.listener(move |view, _, _, cx| {
                                view.refresh_transaction(index, cx)
                            })),
                    )
                    .into_any_element(),
            );
        }
    }

    v_flex()
        .gap_4()
        .child(card(
            "history-committed",
            "Committed history",
            Some("Grouped by transaction through a recorded canonical block."),
            cx,
            committed,
        ))
        .child(card(
            "history-journal",
            "Local transactions",
            Some("Hashes recorded before broadcast; refresh to check the chain."),
            cx,
            journal,
        ))
        .into_any_element()
}

fn wizard_steps(step: WizardStep, cx: &App) -> AnyElement {
    let index = match step {
        WizardStep::Welcome => 0,
        WizardStep::Mnemonic => 0,
        WizardStep::Verify => 1,
        WizardStep::Submission => 2,
    };
    h_flex()
        .gap_2()
        .children((0..3).map(|step| {
            div()
                .w(px(48.0))
                .h(px(4.0))
                .rounded(px(999.0))
                .bg(if step <= index {
                    cx.theme().primary
                } else {
                    cx.theme().border
                })
                .into_any_element()
        }))
        .into_any_element()
}

fn seed_word_grid(
    phrase: &str,
    blanks: &[usize],
    words: Option<&[Entity<InputState>]>,
    cx: &App,
) -> AnyElement {
    let phrase_words = phrase.split_whitespace().collect::<Vec<_>>();
    let mut tiles: Vec<AnyElement> = Vec::new();
    for (index, word) in phrase_words.iter().enumerate() {
        let blank_position = blanks.iter().position(|blank| *blank == index);
        let mut tile = v_flex()
            .id(("seed-word", index))
            .gap_1()
            .p_2()
            .rounded(cx.theme().radius)
            .bg(cx.theme().background)
            .border_1()
            .border_color(cx.theme().border)
            .child(muted(cx, (index + 1).to_string()));
        match (blank_position, words) {
            (Some(position), Some(words)) if words.len() > position => {
                tile = tile.child(Input::new(&words[position]).id(("seed-word-input", position)));
            }
            _ => {
                tile = tile.child(
                    Label::new((*word).to_owned())
                        .text_sm()
                        .font_family(cx.theme().mono_font_family.clone()),
                );
            }
        }
        tiles.push(tile.into_any_element());
    }
    div()
        .grid()
        .grid_cols(4)
        .gap_2()
        .children(tiles)
        .into_any_element()
}

fn render_wallet_wizard(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let name = view.wizard_name.read(cx).value().trim().to_owned();
    let password = view.wizard_password.read(cx).value().to_string();
    let confirm = view.wizard_password_confirm.read(cx).value().to_string();
    let name_ok = wallet_name_available(&name, view.portfolio.accounts().len());
    let password_ok = password_complexity_ok(&password);
    let confirm_ok = !confirm.is_empty() && password == confirm;

    let content = match view.wizard_step {
        WizardStep::Welcome => {
            let mut actions: Vec<AnyElement> = vec![
                Button::new("wizard-import-seed")
                    .label("Import Wallet Seed")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.section = Section::Keys;
                        cx.notify();
                    }))
                    .into_any_element(),
                Button::new("wizard-import-keystore")
                    .label("Import Keystore")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.section = Section::Keys;
                        cx.notify();
                    }))
                    .into_any_element(),
                Button::new("wizard-import-hardware")
                    .label("Import Hardware Wallet")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.status = "Hardware wallet import is not implemented in this preview; the CLI can export a watch-only Ledger descriptor.".into();
                        cx.notify();
                    }))
                    .into_any_element(),
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().flex_1().h(px(1.0)).bg(cx.theme().border))
                    .child(muted(cx, "or"))
                    .child(div().flex_1().h(px(1.0)).bg(cx.theme().border))
                    .into_any_element(),
                Button::new("wizard-create")
                    .primary()
                    .label("Create a New Wallet")
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.wizard_generate(window, cx)
                    }))
                    .into_any_element(),
            ];
            actions.insert(
                0,
                v_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .size(px(58.0))
                            .rounded(cx.theme().radius_lg)
                            .bg(cx.theme().primary)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                Label::new("N")
                                    .text_lg()
                                    .text_color(cx.theme().primary_foreground)
                                    .font_weight(gpui::FontWeight::BOLD),
                            ),
                    )
                    .child(
                        Label::new("Welcome to Nervos Neuron")
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(muted(
                        cx,
                        "Testnet preview. Import an existing seed or create a new wallet.",
                    ))
                    .into_any_element(),
            );
            v_flex()
                .w(px(420.0))
                .gap_3()
                .p_6()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(cx.theme().border)
                .children(actions)
                .into_any_element()
        }
        WizardStep::Mnemonic | WizardStep::Verify => {
            let Some(phrase) = view.wizard_phrase.clone() else {
                return empty_state("wizard-no-phrase", "Generate a wallet seed first.", cx);
            };
            let verify = view.wizard_step == WizardStep::Verify;
            let mut rows: Vec<AnyElement> = vec![
                wizard_steps(view.wizard_step, cx),
                Label::new(if verify {
                    "Replenish your seed"
                } else {
                    "Your wallet seed is"
                })
                .text_lg()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .into_any_element(),
            ];
            if verify {
                rows.push(muted(cx, "Fill in the missing seed words in order."));
            } else {
                rows.push(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_color(cx.theme().success)
                                .child(AssetIcon::CircleCheck),
                        )
                        .child(muted(cx, "Write it down by hand and keep it offline."))
                        .into_any_element(),
                );
                rows.push(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_color(cx.theme().danger)
                                .child(AssetIcon::CircleX),
                        )
                        .child(muted(cx, "Do not copy it into a chat or a note."))
                        .into_any_element(),
                );
                rows.push(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_color(cx.theme().danger)
                                .child(AssetIcon::CircleX),
                        )
                        .child(muted(cx, "Do not save screenshots of the seed."))
                        .into_any_element(),
                );
            }
            rows.push(seed_word_grid(
                &phrase,
                &view.wizard_blank_indexes,
                if verify {
                    Some(&view.wizard_word_inputs)
                } else {
                    None
                },
                cx,
            ));
            rows.push(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("wizard-next")
                            .primary()
                            .label(if verify { "Next" } else { "I wrote it down" })
                            .on_click(
                                cx.listener(|view, _, window, cx| view.wizard_advance(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("wizard-back")
                            .label("Back")
                            .on_click(cx.listener(|view, _, _, cx| view.wizard_back(cx))),
                    )
                    .into_any_element(),
            );
            v_flex()
                .w(px(680.0))
                .gap_3()
                .p_5()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(cx.theme().border)
                .children(rows)
                .into_any_element()
        }
        WizardStep::Submission => {
            let alert = |label: &'static str, ok: bool, cx: &App| {
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .text_color(if ok {
                                cx.theme().success
                            } else {
                                cx.theme().muted_foreground
                            })
                            .child(if ok {
                                AssetIcon::CircleCheck
                            } else {
                                AssetIcon::Circle
                            }),
                    )
                    .child(muted(cx, label))
                    .into_any_element()
            };
            let vault_path = wizard_vault_path(if name.is_empty() { "wallet" } else { &name });
            v_flex()
                .w(px(520.0))
                .gap_3()
                .p_5()
                .rounded(cx.theme().radius_lg)
                .bg(cx.theme().group_box)
                .border_1()
                .border_color(cx.theme().border)
                .child(wizard_steps(view.wizard_step, cx))
                .child(
                    Label::new("Set wallet name and password")
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD),
                )
                .child(field(
                    cx,
                    "Wallet name",
                    Input::new(&view.wizard_name).id("wizard-name"),
                ))
                .child(field(
                    cx,
                    "Password",
                    Input::new(&view.wizard_password).id("wizard-password"),
                ))
                .child(field(
                    cx,
                    "Repeat password",
                    Input::new(&view.wizard_password_confirm).id("wizard-password-confirm"),
                ))
                .child(alert("New wallet name", name_ok, cx))
                .child(alert(
                    "At least 8 characters with three of: digits, lowercase, uppercase, symbols",
                    password_ok,
                    cx,
                ))
                .child(alert("Passwords match", confirm_ok, cx))
                .child(muted(
                    cx,
                    "The encrypted vault is written to the local data directory.",
                ))
                .child(mono_value(vault_path.display().to_string(), cx))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("wizard-finish")
                                .primary()
                                .label("Finish Create")
                                .on_click(cx.listener(|view, _, window, cx| {
                                    view.wizard_advance(window, cx)
                                })),
                        )
                        .child(
                            Button::new("wizard-back")
                                .label("Back")
                                .on_click(cx.listener(|view, _, _, cx| view.wizard_back(cx))),
                        )
                        .into_any_element(),
                )
                .into_any_element()
        }
    };

    v_flex()
        .w_full()
        .items_center()
        .py_6()
        .child(content)
        .into_any_element()
}

fn render_messages(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    let mut verify: Vec<AnyElement> = vec![
        Label::new("Message text").text_xs().into_any_element(),
        Textarea::new(&view.message_text)
            .h(px(120.0))
            .aria_label("Message text")
            .into_any_element(),
        field(
            cx,
            "Address",
            Input::new(&view.message_address).id("message-address"),
        ),
        field(
            cx,
            "Signature",
            Input::new(&view.message_signature).id("message-signature"),
        ),
    ];
    if let Some(result) = &view.message_result {
        verify.push(inset(
            "message-result",
            cx,
            vec![mono(result.clone()).into_any_element()],
        ));
    }
    verify.push(actions(vec![
        Button::new("verify-message")
            .primary()
            .icon(AssetIcon::CircleCheck)
            .label("Verify signature")
            .on_click(cx.listener(|view, _, _, cx| view.verify_personal_message(cx)))
            .into_any_element(),
    ]));

    let sign = vec![
        h_flex()
            .gap_2()
            .items_center()
            .child(pill(
                format!("{:?}", view.message_branch),
                Tone::Neutral,
                cx,
            ))
            .child(
                Button::new("message-branch")
                    .icon(AssetIcon::ChevronsUpDown)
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
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().w(px(120.0)).flex_shrink_0().child(field(
                cx,
                "Address index",
                Input::new(&view.message_index).id("message-index"),
            )))
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Signer vault file",
                Input::new(&view.message_vault_path).id("message-vault-path"),
            )))
            .into_any_element(),
        h_flex()
            .gap_3()
            .items_end()
            .child(v_flex().flex_1().min_w_0().child(field(
                cx,
                "Vault password",
                Input::new(&view.message_password).id("message-password"),
            )))
            .child(v_flex().w(px(140.0)).flex_shrink_0().child(field(
                cx,
                "Type SIGN",
                Input::new(&view.message_confirm).id("message-confirm"),
            )))
            .into_any_element(),
        actions(vec![
            Button::new("sign-message")
                .primary()
                .icon(AssetIcon::Key)
                .label("Sign testnet message")
                .on_click(cx.listener(|view, _, window, cx| view.sign_personal_message(window, cx)))
                .into_any_element(),
        ]),
    ];

    v_flex()
        .gap_4()
        .child(card(
            "messages-verify",
            "Verify a signature",
            Some("Accepts Neuron's hex form and the earlier base64 form."),
            cx,
            verify,
        ))
        .child(card(
            "messages-sign",
            "Sign the message above",
            Some("Signs with the selected testnet account; no transaction is created."),
            cx,
            sign,
        ))
        .into_any_element()
}

fn settings_row(id: &'static str, label: &'static str, children: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .id(id)
        .w_full()
        .items_start()
        .gap_5()
        .py_4()
        .child(
            div().w(px(120.0)).flex_shrink_0().child(
                Label::new(label)
                    .text_sm()
                    .font_weight(gpui::FontWeight::MEDIUM),
            ),
        )
        .child(v_flex().flex_1().min_w_0().gap_3().children(children))
        .into_any_element()
}

fn settings_divider(id: &'static str, cx: &App) -> AnyElement {
    div()
        .id(id)
        .w_full()
        .h(px(1.0))
        .bg(cx.theme().border)
        .into_any_element()
}

fn settings_tile(
    id: &'static str,
    title: &'static str,
    value: impl Into<SharedString>,
    note: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    v_flex()
        .id(id)
        .flex_1()
        .min_w_0()
        .gap(px(3.0))
        .p_3()
        .rounded(cx.theme().radius)
        .bg(cx.theme().background)
        .child(
            Label::new(title)
                .text_xs()
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            Label::new(value)
                .text_sm()
                .font_weight(gpui::FontWeight::MEDIUM),
        )
        .child(muted(cx, note))
        .into_any_element()
}

fn render_settings(view: &mut AppView, cx: &mut Context<AppView>) -> AnyElement {
    // (slug, label, url, kind)
    const PRESETS: [(&str, &str, &str, &str); 4] = [
        (
            "local-full",
            "Internal Node",
            "http://127.0.0.1:8114",
            "Full node",
        ),
        (
            "local-light",
            "Light Client",
            "http://127.0.0.1:9000",
            "Light",
        ),
        (
            "ckb-dev-testnet",
            "ckb.dev",
            "https://testnet.ckb.dev",
            "Testnet",
        ),
        (
            "ckb-dev-mainnet",
            "ckb.dev",
            "https://mainnet.ckb.dev",
            "Mainnet",
        ),
    ];
    let current_url = view.node_url.read(cx).value().to_string();
    let current_trimmed = current_url.trim().trim_end_matches('/').to_owned();

    let mut wallets: Vec<AnyElement> = Vec::new();
    for (index, descriptor) in view.portfolio.accounts().iter().enumerate() {
        let selected = view.portfolio.selected_index() == Some(index);
        let _ = descriptor;
        wallets.push(
            h_flex()
                .id(("settings-wallet", index))
                .gap_3()
                .items_center()
                .child(
                    div()
                        .w(px(20.0))
                        .flex_shrink_0()
                        .text_color(if selected {
                            cx.theme().success
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(if selected {
                            AssetIcon::CircleCheck
                        } else {
                            AssetIcon::Circle
                        }),
                )
                .child(
                    Button::new(format!("settings-wallet-{index}"))
                        .ghost()
                        .label(format!("Wallet {}", index + 1))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            if !selected {
                                view.select_account(index, window, cx);
                            } else {
                                cx.notify();
                            }
                        })),
                )
                .into_any_element(),
        );
    }
    if wallets.is_empty() {
        wallets.push(muted(cx, "No wallet yet."));
    }
    wallets.push(
        Button::new("settings-add-wallet")
            .ghost()
            .icon(AssetIcon::Plus)
            .label("Add One More")
            .on_click(cx.listener(|view, _, _, cx| {
                view.settings_add_wallet = !view.settings_add_wallet;
                cx.notify();
            }))
            .into_any_element(),
    );
    if view.settings_add_wallet {
        let menu_item = |id: &'static str, label: &'static str, cx: &mut Context<AppView>| {
            Button::new(id)
                .ghost()
                .w_full()
                .label(label)
                .on_click(cx.listener(|view, _, _, cx| {
                    view.section = Section::Keys;
                    view.settings_add_wallet = false;
                    cx.notify();
                }))
                .into_any_element()
        };
        let panel = vec![
            Button::new("add-wallet-create")
                .ghost()
                .w_full()
                .label("Create a Wallet")
                .on_click(cx.listener(|view, _, _, cx| view.open_wallet_wizard(cx)))
                .into_any_element(),
            menu_item("add-wallet-seed", "Import Wallet Seed", cx),
            menu_item("add-wallet-keystore", "Import from Keystore", cx),
            Button::new("add-wallet-hardware")
                .ghost()
                .w_full()
                .label("Import Hardware Wallet")
                .on_click(cx.listener(|view, _, _, cx| {
                    view.status =
                        "Hardware wallet import is not implemented in this preview; the CLI can export a watch-only Ledger descriptor."
                            .into();
                    view.settings_add_wallet = false;
                    cx.notify();
                }))
                .into_any_element(),
            muted(
                cx,
                "Watch-only accounts are loaded from a public descriptor.",
            ),
            h_flex()
                .gap_2()
                .items_end()
                .child(v_flex().flex_1().min_w_0().child(field(
                    cx,
                    "Public account descriptor",
                    Input::new(&view.descriptor_path).id("descriptor-path"),
                )))
                .child(actions(vec![
                    Button::new("load-descriptor")
                        .primary()
                        .icon(AssetIcon::FolderOpen)
                        .label("Load")
                        .on_click(cx.listener(|view, _, window, cx| {
                            view.load_descriptor(window, cx)
                        }))
                        .into_any_element(),
                ]))
                .into_any_element(),
        ];
        wallets.push(
            v_flex()
                .id("settings-add-wallet-panel")
                .w(px(360.0))
                .gap_1()
                .p_2()
                .rounded(cx.theme().radius)
                .bg(cx.theme().background)
                .border_1()
                .border_color(cx.theme().border)
                .children(panel)
                .into_any_element(),
        );
    }

    let dark = cx.theme().is_dark();
    let general = h_flex()
        .gap_2()
        .items_start()
        .child(settings_tile(
            "settings-version",
            "Version",
            format!("v{}", env!("CARGO_PKG_VERSION")),
            "Development preview",
            cx,
        ))
        .child(settings_tile(
            "settings-language",
            "Language",
            "English (United States)",
            "Only English ships today",
            cx,
        ))
        .child(
            v_flex()
                .id("settings-appearance-tile")
                .flex_1()
                .min_w_0()
                .gap(px(3.0))
                .p_3()
                .rounded(cx.theme().radius)
                .bg(cx.theme().background)
                .child(muted(cx, "Appearance"))
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            Label::new(if dark { "Dark" } else { "Light" })
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM),
                        )
                        .child(
                            Button::new("toggle-theme")
                                .icon(if dark {
                                    AssetIcon::Sun
                                } else {
                                    AssetIcon::Moon
                                })
                                .label(if dark { "Use light" } else { "Use dark" })
                                .on_click(cx.listener(|view, _, window, cx| {
                                    let next = if cx.theme().is_dark() {
                                        gpui_kit::component::ThemeMode::Light
                                    } else {
                                        gpui_kit::component::ThemeMode::Dark
                                    };
                                    gpui_kit::component::Theme::change(
                                        next,
                                        Some(window),
                                        &mut *cx,
                                    );
                                    view.status = "Theme changed.".into();
                                    cx.notify();
                                })),
                        ),
                )
                .into_any_element(),
        )
        .child(settings_tile(
            "settings-safety",
            "Signing scope",
            "Testnet only",
            "Mainnet signing stays disabled",
            cx,
        ))
        .into_any_element();

    let mut networks: Vec<AnyElement> = Vec::new();
    for (slug, label, url, kind) in PRESETS {
        let active = current_trimmed == url;
        networks.push(
            h_flex()
                .id(format!("settings-network-row-{slug}"))
                .gap_3()
                .items_center()
                .child(
                    div()
                        .w(px(20.0))
                        .flex_shrink_0()
                        .text_color(if active {
                            cx.theme().success
                        } else {
                            cx.theme().muted_foreground
                        })
                        .child(if active {
                            AssetIcon::CircleCheck
                        } else {
                            AssetIcon::Circle
                        }),
                )
                .child(
                    Button::new(format!("settings-network-{slug}"))
                        .ghost()
                        .label(format!("{label} ({url})"))
                        .on_click(cx.listener(move |view, _, window, cx| {
                            view.node_url
                                .update(cx, |input, cx| input.set_value(url, window, cx));
                            view.check_and_store_node_url(url.to_owned(), true, cx);
                        })),
                )
                .child(pill(kind, Tone::Neutral, cx))
                .into_any_element(),
        );
    }
    networks.push(
        Button::new("settings-add-network")
            .ghost()
            .icon(AssetIcon::Plus)
            .label("Add Network")
            .on_click(cx.listener(|view, _, _, cx| {
                view.settings_add_network = !view.settings_add_network;
                cx.notify();
            }))
            .into_any_element(),
    );
    if view.settings_add_network {
        networks.push(
            h_flex()
                .gap_2()
                .items_end()
                .child(v_flex().flex_1().min_w_0().child(field(
                    cx,
                    "Custom full-node RPC URL",
                    Input::new(&view.node_url).id("node-url"),
                )))
                .child(actions(vec![
                    Button::new("save-node-url")
                        .primary()
                        .icon(AssetIcon::Check)
                        .label("Add")
                        .on_click(cx.listener(|view, _, _, cx| view.save_node_url(cx)))
                        .into_any_element(),
                    Button::new("reset-node-url")
                        .icon(AssetIcon::RotateCw)
                        .label("Reset")
                        .on_click(
                            cx.listener(|view, _, window, cx| view.reset_node_url(window, cx)),
                        )
                        .into_any_element(),
                ]))
                .into_any_element(),
        );
    }

    let journal_path = Journal::open_local()
        .map(|journal| journal.root().display().to_string())
        .unwrap_or_else(|error| format!("unavailable: {error}"));
    let data = vec![
        h_flex()
            .gap_3()
            .items_center()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.0))
                    .child(muted(cx, "Cache · local transaction journal"))
                    .child(mono_value(journal_path, cx)),
            )
            .child(actions(vec![
                Button::new("settings-load-journal")
                    .icon(AssetIcon::RefreshCw)
                    .label("Refresh")
                    .on_click(cx.listener(|view, _, _, cx| view.load_journal(cx)))
                    .into_any_element(),
            ]))
            .into_any_element(),
    ];

    v_flex()
        .w_full()
        .rounded(cx.theme().radius_lg)
        .bg(cx.theme().group_box)
        .border_1()
        .border_color(cx.theme().border)
        .px_5()
        .py_2()
        .child(settings_row("settings-wallets", "Wallets", wallets))
        .child(settings_divider("settings-divider-1", cx))
        .child(settings_row(
            "settings-general",
            "General",
            vec![
                general,
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Button::new("settings-messages")
                            .ghost()
                            .icon(AssetIcon::Mail)
                            .label("Sign / verify message")
                            .on_click(cx.listener(|view, _, _, cx| {
                                view.section = Section::Messages;
                                cx.notify();
                            })),
                    )
                    .child(muted(
                        cx,
                        "Neuron personal messages, signed with the selected account.",
                    ))
                    .into_any_element(),
            ],
        ))
        .child(settings_divider("settings-divider-2", cx))
        .child(settings_row("settings-networks", "Network", networks))
        .child(settings_divider("settings-divider-3", cx))
        .child(settings_row("settings-data", "Data", data))
        .into_any_element()
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let saved = WatchStore::default().and_then(|store| store.load());
            let bounds = Bounds::new(point(px(160.0), px(120.0)), size(px(1000.0), px(700.0)));
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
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
                        .and_then(|descriptor| watch_address(descriptor, network).ok())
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
                    let quick_receiver =
                        cx.new(|cx| InputState::new(window, cx).placeholder("ckt1..."));
                    let quick_amount =
                        cx.new(|cx| InputState::new(window, cx).placeholder("100.5"));
                    let quick_fee_rate =
                        cx.new(|cx| InputState::new(window, cx).default_value("1000"));
                    let quick_vault_path = cx.new(|cx| {
                        InputState::new(window, cx).placeholder("/path/to/encrypted-vault.json")
                    });
                    let quick_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Vault password")
                            .masked(true)
                    });
                    let mut wizard_word_inputs = Vec::new();
                    for _ in 0..3 {
                        wizard_word_inputs
                            .push(cx.new(|cx| InputState::new(window, cx).placeholder("word")));
                    }
                    let wizard_name =
                        cx.new(|cx| InputState::new(window, cx).placeholder("Wallet name"));
                    let wizard_password = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Set a strong password to protect your wallet")
                            .masked(true)
                    });
                    let wizard_password_confirm = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("Repeat password")
                            .masked(true)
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
                        address_network: network,
                        pending_balance_check: false,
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
                        quick_receiver,
                        quick_amount,
                        quick_fee_rate,
                        quick_vault_path,
                        quick_password,
                        quick_all: false,
                        quick_busy: false,
                        quick_plan: None,
                        quick_result: None,
                        send_advanced: false,
                        settings_add_wallet: false,
                        wizard_step: WizardStep::Welcome,
                        wizard_phrase: None,
                        wizard_blank_indexes: Vec::new(),
                        wizard_word_inputs,
                        wizard_name,
                        wizard_password,
                        wizard_password_confirm,
                        wizard_busy: false,
                        settings_add_network: false,
                        sync_banner_dismissed: false,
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
                        sync_progress: None,
                        sync_error: None,
                        sync_polling: false,
                        journal_request_id: 0,
                        request_id: 0,
                        _subscriptions: subscriptions,
                    }
                })
            })
            .detach_and_log_err(cx);
        });
}
