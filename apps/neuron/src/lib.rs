//! Neuron Rust wallet UI, written in Rust on Native Shell.
//!
//! This slice keeps the shell and the reads the GPUI preview has: a navigation
//! rail, the selected watch address, its balance, committed history, and an
//! unsigned CKB transfer plan. Signing and broadcasting stay in the CLI until
//! this UI grows a review flow.

use neuron_core::{
    AccountDescriptor, Branch, DescriptorNetwork, IndexerAddressSource, NeuronAccount,
    PreparedTransfer, TransferRequest,
};
use neuron_journal::{Journal, Submission};
use neuron_vault::{VaultError, unlock, unlock_neuron_master_key};
use nsh_base::{button, theme};
use nsh_core::element::desktop::window as app_window;
use nsh_core::element::{AdaptiveColor, rgb};
use nsh_core::prelude::*;
use zeroize::Zeroizing;

const PAGES: [&str; 6] = [
    "Overview",
    "History",
    "Nervos DAO",
    "Settings",
    "Special Assets",
    "sUDT",
];
static NETWORK_KIND: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// The network the app reads and addresses derive for. Signing stays testnet
/// only, so a mainnet selection is read-only.
fn network() -> ckb_sdk::types::NetworkType {
    if NETWORK_KIND.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        ckb_sdk::types::NetworkType::Mainnet
    } else {
        ckb_sdk::types::NetworkType::Testnet
    }
}

fn set_network(kind: ckb_sdk::types::NetworkType) {
    let value = match kind {
        ckb_sdk::types::NetworkType::Mainnet => 0,
        _ => 1,
    };
    NETWORK_KIND.store(value, std::sync::atomic::Ordering::Relaxed);
}

fn signing_allowed() -> Result<(), String> {
    if network() == ckb_sdk::types::NetworkType::Testnet {
        Ok(())
    } else {
        Err("Mainnet signing is disabled in this preview; select a testnet node".to_owned())
    }
}

/// Pages in the navigation rail; the rest are reached from them and show Back.
fn in_nav(page: usize) -> bool {
    page < 6
}

/// Simplified Chinese for the chrome and the main labels. Keys are the
/// English source strings, so a missing entry falls back to English instead of
/// showing a blank or a key.
const ZH: &[(&str, &str)] = &[
    ("Overview", "总览"),
    ("History", "交易记录"),
    ("Nervos DAO", "Nervos DAO"),
    ("Settings", "设置"),
    ("Special Assets", "特殊资产"),
    ("sUDT", "sUDT"),
    ("Send", "发送"),
    ("Receive", "接收"),
    ("Refresh", "刷新"),
    ("Refreshing…", "刷新中…"),
    ("Back", "返回"),
    ("Create a Wallet", "创建钱包"),
    ("Accounts", "账户"),
    ("Import a Wallet", "导入钱包"),
    ("Messages", "消息"),
    ("Post-quantum", "抗量子"),
    ("Offline packages", "离线包"),
    ("sUDT accounts", "sUDT 账户"),
    ("Wallet", "钱包"),
    ("Balance", "余额"),
    ("Recent Activities", "最近活动"),
    ("Date", "日期"),
    ("Type", "类型"),
    ("Asset", "资产"),
    ("Status", "状态"),
    ("Transaction", "交易"),
    ("No Recent Activities", "暂无最近活动"),
    ("Committed", "已确认"),
    ("Locked Balance", "锁定余额"),
    ("Send to", "发送到"),
    ("Amount (CKB)", "金额（CKB）"),
    ("Description", "备注"),
    ("Transaction fee", "手续费"),
    ("Price", "费率"),
    ("Max", "最大"),
    ("Reset", "重置"),
    ("Review", "预览"),
    ("Advanced send", "高级发送"),
    ("Wallets", "钱包"),
    ("General", "通用"),
    ("Network", "网络"),
    ("Data", "数据"),
    ("Backup", "备份"),
    ("Experimental", "实验功能"),
    ("Rename", "重命名"),
    ("Tokens", "代币"),
    ("Version", "版本"),
    ("Language", "语言"),
    ("Appearance", "外观"),
    ("Signing scope", "签名范围"),
    ("Check for Updates", "检查更新"),
    ("Change", "更改"),
    ("Toggle", "切换"),
    ("Lock window password", "锁屏密码"),
    (
        "Keep the screen awake during synchronization",
        "同步时保持屏幕常亮",
    ),
    ("Testnet only", "仅测试网"),
    ("Mainnet read-only", "主网只读"),
    ("Save settings", "保存设置"),
    ("Reset URL", "重置 URL"),
    ("Read fee rates", "读取费率"),
    ("Use baseline", "使用基线"),
    ("Refresh journal", "刷新本地记录"),
    ("Create a Wallet", "创建钱包"),
    ("Manage accounts", "管理账户"),
    ("Import a Wallet Seed or Keystore", "导入助记词或 Keystore"),
    ("Create a New Wallet", "创建新钱包"),
    ("Next", "下一步"),
    ("Finish Create", "完成创建"),
    (
        "Your new wallet seed has been generated",
        "新的钱包助记词已生成",
    ),
    ("Replenish your seed", "补全助记词"),
    ("Copy address", "复制地址"),
    ("Close", "关闭"),
    ("Show / hide balance", "显示/隐藏余额"),
    ("Check balance", "查询余额"),
    ("Check history", "查询记录"),
    ("Read assets", "读取资产"),
    ("Account-wide", "账户级"),
    ("Anyone-Can-Pay", "任何人可支付"),
    ("Cheque (sUDT)", "支票（sUDT）"),
    ("Live cells", "活跃 cell"),
    ("Type args in hex", "类型参数（hex）"),
    ("Receiver address", "收款地址"),
    ("Token units", "代币数量"),
    ("Sign / verify message", "签名 / 验签"),
    ("Post-quantum account", "抗量子账户"),
    ("Backup vault file", "备份 vault 文件"),
    ("Backup password", "备份密码"),
    ("Check backup", "校验备份"),
];

fn tr(language: &str, text: &'static str) -> &'static str {
    if language.starts_with("zh") {
        ZH.iter()
            .find(|(english, _)| *english == text)
            .map(|(_, chinese)| *chinese)
            .unwrap_or(text)
    } else {
        text
    }
}

fn localized(language: Signal<String>, text: &'static str) -> impl Fn() -> String + Copy {
    move || tr(&language.get(), text).to_owned()
}

fn clear_signal(signal: &Signal<String>) {
    signal.set(String::new());
}

/// Re-encode an address in the legacy full format (the original wallet's
/// address-format toggle).
fn full_address(address: &str) -> String {
    let Ok(parsed) = <ckb_sdk::types::Address as std::str::FromStr>::from_str(address) else {
        return address.to_owned();
    };
    ckb_sdk::types::Address::new(parsed.network(), parsed.payload().clone(), false).to_string()
}

/// Neuron's default wallet name: start at the number of saved wallets plus
/// one (so the first is `Wallet 1`) and step past names already taken. In
/// Chinese the same suffix reads `钱包 N`, as `wizard.wallet-suffix` does.
fn next_wallet_name(names: &[(String, String)], language: &str) -> String {
    let chinese = language.starts_with("zh");
    let prefix = if chinese { "钱包" } else { "Wallet" };
    let mut number = names.len() + 1;
    loop {
        let candidate = format!("{prefix} {number}");
        let taken = names.iter().any(|(_, name)| {
            name == &candidate
                || name == &format!("Wallet {number}")
                || name == &format!("钱包 {number}")
        });
        if !taken {
            return candidate;
        }
        number += 1;
    }
}

/// A reactive list of one-line rows, so a read that lands after the page was
/// built still shows up without leaving the page.
fn mono_rows(rows: Signal<Vec<String>>) -> View {
    view().gap(px(4.0)).child(each(
        rows,
        |row: &String| row.clone(),
        move |row: ReadSignal<String>, _: ReadSignal<usize>| mono(move || row.get()),
    ))
}

fn display_name(names: &[(String, String)], index: usize, path: &str) -> String {
    names
        .iter()
        .find(|(candidate, _)| candidate == path)
        .map(|(_, name)| name.clone())
        .unwrap_or_else(|| format!("Wallet {}", index + 1))
}

fn page_title(page: usize) -> &'static str {
    match page {
        0 => "Overview",
        1 => "History",
        2 => "Nervos DAO",
        3 => "Settings",
        4 => "Special Assets",
        5 => "sUDT accounts",
        6 => "Send",
        7 => "Create a Wallet",
        8 => "Accounts",
        9 => "Import a Wallet",
        10 => "Messages",
        11 => "Post-quantum",
        12 => "Offline packages",
        _ => "Neuron",
    }
}

/// The files this crate ships to a `nsh run` host.
#[native_module("neuron/native")]
fn native(_registry: &mut Registry) {}

fn default_descriptor_path() -> String {
    std::env::var("NEURON_WATCH_DESCRIPTOR")
        .unwrap_or_else(|_| "/tmp/neuron-testnet-20261208-MpafbF/descriptor.json".to_owned())
}

fn descriptor_address(path: &str) -> Result<String, String> {
    let json = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
    let descriptor = AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
    descriptor
        .primary_address_on(network())
        .map_err(|error| error.to_string())
}

fn dump_ckb(shannons: u64) -> String {
    let whole = shannons / 100_000_000;
    let mut fraction = format!("{:08}", shannons % 100_000_000);
    while fraction.len() > 2 && fraction.ends_with('0') {
        fraction.pop();
    }
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (position, ch) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    format!("{grouped}.{fraction}")
}

fn short(text: &str, head: usize, tail: usize) -> String {
    let count = text.chars().count();
    if count <= head + tail + 1 {
        return text.to_owned();
    }
    format!(
        "{}…{}",
        text.chars().take(head).collect::<String>(),
        text.chars().skip(count - tail).collect::<String>()
    )
}

fn parse_ckb(value: &str) -> Option<u64> {
    let value = value.trim();
    let (whole, fraction) = match value.split_once('.') {
        Some((whole, fraction)) => (whole, fraction),
        None => (value, ""),
    };
    if whole.is_empty()
        || !whole.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
        || fraction.len() > 8
    {
        return None;
    }
    let whole = whole.parse::<u64>().ok()?;
    let mut fraction = fraction.to_owned();
    while fraction.len() < 8 {
        fraction.push('0');
    }
    let fraction = fraction.parse::<u64>().ok()?;
    whole.checked_mul(100_000_000)?.checked_add(fraction)
}

fn muted(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .text_size(px(12.0))
        .text_color(move || theme().muted_foreground)
}

fn body(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .text_size(px(13.0))
        .text_color(move || theme().foreground)
}

fn mono(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .text_size(px(12.0))
        .text_color(move || theme().foreground)
}

fn primary_button(
    label: impl IntoReactive<SharedString>,
    action: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .py(px(6.0))
        .rounded(move || theme().radius)
        .bg(move || theme().primary)
        .on_press(action)
        .child(
            text(label)
                .text_size(px(13.0))
                .text_color(move || theme().primary_foreground),
        )
}

fn secondary_button(
    label: impl IntoReactive<SharedString>,
    action: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .py(px(6.0))
        .rounded(move || theme().radius)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
        .on_press(action)
        .child(
            text(label)
                .text_size(px(13.0))
                .text_color(move || theme().foreground),
        )
}

fn card() -> View {
    view()
        .gap(px(6.0))
        .p(px(16.0))
        .rounded(move || theme().radius)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
}

fn field_changed(
    value: Signal<String>,
    placeholder: impl Into<String>,
    changed: impl Fn() + 'static,
) -> Input {
    nsh_base::input()
        .flex_1()
        .h(px(34.0))
        .px(px(10.0))
        .text_size(px(13.0))
        .bg(move || theme().background)
        .border_1()
        .border_color(move || theme().input)
        .rounded(move || theme().radius)
        .text_color(move || theme().foreground)
        .placeholder(placeholder.into())
        .value(move || value.get())
        .on_change(move |typed: &str| {
            value.set(typed.to_owned());
            changed();
        })
}

fn field(value: Signal<String>, placeholder: impl Into<String>) -> Input {
    nsh_base::input()
        .flex_1()
        .h(px(34.0))
        .px(px(10.0))
        .text_size(px(13.0))
        .bg(move || theme().background)
        .border_1()
        .border_color(move || theme().input)
        .rounded(move || theme().radius)
        .text_color(move || theme().foreground)
        .placeholder(placeholder.into())
        .value(move || value.get())
        .on_change(move |typed: &str| value.set(typed.to_owned()))
}

const RAIL: AdaptiveColor = rail(0x22252a, 0x1b1d21);
const RAIL_SELECTED: AdaptiveColor = rail(0x353a36, 0x3a3f3c);
const RAIL_TEXT: AdaptiveColor = rail(0xa8b0aa, 0xa8b0aa);
const RAIL_FAINT: AdaptiveColor = rail(0x7c847e, 0x7c847e);
const WALLET_GREEN: AdaptiveColor = rail(0x22a97d, 0x5fd0a4);

const fn rail(light: u32, dark: u32) -> AdaptiveColor {
    AdaptiveColor {
        light: rgb(light).to_hsla(),
        dark: rgb(dark).to_hsla(),
    }
}

fn rail_glyph(index: usize) -> &'static str {
    match index {
        0 => "▦",
        1 => "◷",
        2 => "◉",
        3 => "⚙",
        4 => "◈",
        _ => "◎",
    }
}

fn rail_item(
    page: Signal<usize>,
    index: usize,
    label: &'static str,
    language: Signal<String>,
) -> impl IntoElement {
    let selected = move || page.get() == index;
    button()
        .w_full()
        .px(px(12.0))
        .py(px(8.0))
        .rounded(move || theme().radius)
        .bg(move || if selected() { RAIL_SELECTED } else { RAIL })
        .on_press(move || page.set(index))
        .child(
            view()
                .flex_row()
                .gap(px(10.0))
                .items_center()
                .child(
                    text(rail_glyph(index))
                        .text_size(px(15.0))
                        .text_color(move || if selected() { theme().card } else { RAIL_FAINT }),
                )
                .child(
                    text(localized(language, label))
                        .text_size(px(14.0))
                        .text_color(move || if selected() { theme().card } else { RAIL_TEXT }),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn sidebar(
    page: Signal<usize>,
    address: Signal<String>,
    descriptor_path: Signal<String>,
    descriptors: Signal<Vec<String>>,
    experimental_open: Signal<bool>,
    net_kind: Signal<usize>,
    wallet_names: Signal<Vec<(String, String)>>,
    language: Signal<String>,
) -> View {
    let mut items: Vec<AnyElement> = Vec::new();
    for (index, label) in PAGES.iter().enumerate().take(4) {
        items.push(rail_item(page, index, label, language).into_element());
    }
    let open = move || experimental_open.get();
    items.push(
        button()
            .w_full()
            .px(px(14.0))
            .py(px(9.0))
            .rounded(move || theme().radius)
            .bg(move || if page.get() >= 4 { RAIL_SELECTED } else { RAIL })
            .on_press(move || experimental_open.set(!experimental_open.get()))
            .child(
                view()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .child(
                        view()
                            .flex_row()
                            .gap(px(10.0))
                            .items_center()
                            .child(text("⚗").text_size(px(15.0)).text_color(move || RAIL_FAINT))
                            .child(
                                text(localized(language, "Experimental"))
                                    .text_size(px(14.0))
                                    .text_color(move || {
                                        if page.get() >= 4 {
                                            theme().card
                                        } else {
                                            RAIL_FAINT
                                        }
                                    }),
                            ),
                    )
                    .child(
                        text(move || if open() { "⌄" } else { "›" }.to_owned())
                            .text_size(px(14.0))
                            .text_color(move || RAIL_FAINT),
                    ),
            )
            .into_element(),
    );
    items.push(
        when(open, move || {
            view()
                .gap(px(2.0))
                .pl(px(10.0))
                .child(rail_item(page, 4, "Special Assets", language))
                .child(rail_item(page, 5, "sUDT", language))
                .child(rail_item(page, 10, "Messages", language))
                .child(rail_item(page, 11, "Post-quantum", language))
                .child(rail_item(page, 12, "Offline packages", language))
        })
        .into_element(),
    );
    view()
        .w(px(200.0))
        .flex_col()
        .gap(px(4.0))
        .p(px(10.0))
        .bg(move || RAIL)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .px(px(6.0))
                .pb(px(10.0))
                .child(
                    view()
                        .w(px(26.0))
                        .h(px(26.0))
                        .items_center()
                        .justify_center()
                        .rounded(px(8.0))
                        .bg(move || theme().primary)
                        .child(
                            text("N")
                                .text_size(px(13.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || theme().primary_foreground),
                        ),
                )
                .child(
                    view()
                        .flex_col()
                        .child(
                            text("Neuron")
                                .text_size(px(14.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().card),
                        )
                        .child(
                            text("nsh preview")
                                .text_size(px(11.0))
                                .text_color(move || RAIL_FAINT),
                        ),
                ),
        )
        .child(
            view()
                .gap(px(1.0))
                .p(px(8.0))
                .rounded(move || theme().radius)
                .bg(move || RAIL_SELECTED)
                .child(
                    text(move || {
                        let current = descriptor_path.get();
                        let index = descriptors.get().iter().position(|path| path == &current);
                        match index {
                            Some(index) => display_name(&wallet_names.get(), index, &current),
                            None => "Wallet".to_owned(),
                        }
                    })
                    .text_size(px(14.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || WALLET_GREEN),
                )
                .child(
                    text(move || short(&address.get(), 8, 6))
                        .text_size(px(12.0))
                        .text_color(move || RAIL_TEXT),
                ),
        )
        .children(items)
        .child(view().flex_1())
        .child(
            text(move || {
                format!(
                    "{} · node in Settings",
                    if net_kind.get() == 1 {
                        "Mainnet"
                    } else {
                        "Testnet"
                    }
                )
            })
            .text_size(px(11.0))
            .text_color(move || RAIL_FAINT),
        )
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct SavedSettings {
    node: Option<String>,
    descriptor: Option<String>,
    #[serde(default)]
    descriptors: Vec<String>,
    #[serde(default)]
    descriptor_index: usize,
    /// Display names for saved descriptors, keyed by path.
    #[serde(default)]
    names: Vec<(String, String)>,
    /// Local token labels (sUDT/xUDT symbol and decimals), keyed by type args.
    #[serde(default)]
    tokens: Vec<TokenMeta>,
    #[serde(default)]
    keep_awake: bool,
    #[serde(default = "default_language")]
    language: String,
}

fn default_language() -> String {
    "en-US".to_owned()
}

#[derive(Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct TokenMeta {
    type_args: String,
    symbol: String,
    decimals: u8,
}

/// `amount` units with `decimals`, plus the token's symbol when known.
/// Binds a reviewed plan to the account, network, node, and exact transaction
/// hash shown at review; signing requires the same key.
fn review_context(address: &str, net_kind: usize, node: &str) -> String {
    format!(
        "{}|{}|{}",
        address,
        if net_kind == 1 { "mainnet" } else { "testnet" },
        node
    )
}

/// What the user reviewed: the exact inputs, outputs (capacity, including
/// change), fee, and hash, so a signer can tell the plan apart from an edited
/// or re-planned one.
fn review_details(
    tx: &ckb_jsonrpc_types::TransactionView,
    fee: u64,
    selected: &[ckb_types::packed::OutPoint],
) -> String {
    let inputs: Vec<String> = tx
        .inner
        .inputs
        .iter()
        .map(|input| {
            let point = &input.previous_output;
            format!("{:#x}:{}", point.tx_hash, point.index.value())
        })
        .collect();
    let outputs: Vec<String> = tx
        .inner
        .outputs
        .iter()
        .map(|output| dump_ckb(output.capacity.value()))
        .collect();
    let selected: Vec<String> = selected
        .iter()
        .map(|point| format!("{:#x}:{}", point.tx_hash(), point.index()))
        .collect();
    format!(
        "fee {} shannons · {} inputs [{}] · outputs [{}] · selected [{}] · hash {:#x}",
        fee,
        inputs.len(),
        inputs.join(", "),
        outputs.join(", "),
        selected.join(", "),
        tx.hash
    )
}

fn plan_key(
    address: &str,
    net_kind: usize,
    node: &str,
    tx: &ckb_jsonrpc_types::TransactionView,
    fee: u64,
    selected: &[ckb_types::packed::OutPoint],
) -> String {
    format!(
        "{}|{}",
        review_context(address, net_kind, node),
        review_details(tx, fee, selected)
    )
}

fn format_token_amount(amount: &str, type_args: &str, metas: &[TokenMeta]) -> String {
    let Ok(units) = amount.parse::<u128>() else {
        return amount.to_owned();
    };
    let key = type_args.trim_start_matches("0x");
    match metas
        .iter()
        .find(|meta| meta.type_args.trim_start_matches("0x") == key)
    {
        Some(meta) => {
            let scale = 10u128.pow(u32::from(meta.decimals.min(38)));
            let whole = units / scale;
            let mut fraction = format!("{:0width$}", units % scale, width = meta.decimals as usize);
            while fraction.len() > 2 && fraction.ends_with('0') {
                fraction.pop();
            }
            if meta.decimals == 0 {
                format!("{whole} {}", meta.symbol)
            } else {
                format!("{whole}.{fraction} {}", meta.symbol)
            }
        }
        None => group_units(amount),
    }
}

/// One live cell row shown in the assets table.
#[derive(Clone, PartialEq, Eq)]
struct CellRow {
    kind: String,
    capacity: String,
    outpoint: String,
    token: String,
    protected: bool,
    hash: String,
    index: u32,
}

/// One committed transaction row for the history list.
#[derive(Clone, PartialEq, Eq)]
struct TxRow {
    hash: String,
    block: u64,
    inputs: usize,
    outputs: usize,
    timestamp_ms: u64,
}

impl TxRow {
    fn kind(&self) -> &'static str {
        match (self.inputs > 0, self.outputs > 0) {
            (true, true) => "Self",
            (true, false) => "Send",
            (false, true) => "Receive",
            (false, false) => "Unknown",
        }
    }
}

/// `YYYY-MM-DD HH:MM` in UTC from milliseconds since the Unix epoch.
fn format_timestamp(ms: u64) -> String {
    if ms == 0 {
        return "—".to_owned();
    }
    let seconds = ms / 1000;
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02}",
        rest / 3600,
        (rest % 3600) / 60
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// One recognized token row.
#[derive(Clone, PartialEq, Eq)]
struct TokenRow {
    kind: String,
    amount: String,
    cells: u32,
    type_args: String,
}

fn settings_path() -> std::path::PathBuf {
    dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("neuron-rs")
        .join("nsh-settings.json")
}

fn load_settings() -> SavedSettings {
    std::fs::read(settings_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_settings(settings: &SavedSettings) -> Result<(), String> {
    let path = settings_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    std::fs::write(&path, bytes).map_err(|error| error.to_string())
}

#[component]
pub fn App() -> impl IntoElement {
    app_window().id("main").content(shell)
}

/// The window's content. Native Shell's window model v2 keeps the host window
/// invisible until the app declares its windows, so `App` mounts this component
/// inside a `window()` element.
#[component]
pub fn Shell() -> impl IntoElement {
    let page = signal(0usize);
    let saved = load_settings();
    let node = signal(
        std::env::var("NEURON_NODE")
            .ok()
            .or(saved.node.clone())
            .unwrap_or_else(|| "https://testnet.ckb.dev".to_owned()),
    );
    let descriptor_path = signal(
        std::env::var("NEURON_WATCH_DESCRIPTOR")
            .ok()
            .or(saved.descriptor.clone())
            .unwrap_or_else(default_descriptor_path),
    );
    let address = signal(descriptor_address(&descriptor_path.get()).unwrap_or_default());
    let status = signal(if address.get().is_empty() {
        "Set NEURON_WATCH_DESCRIPTOR to a public account descriptor.".to_owned()
    } else {
        "Read the chain with Refresh.".to_owned()
    });
    let total = signal("—".to_owned());
    let plain = signal("—".to_owned());
    let live_cells = signal("—".to_owned());
    let tip = signal("—".to_owned());
    let tokens = signal("—".to_owned());
    let receiver = signal(String::new());
    let amount = signal(String::new());
    let fee_rate = signal("1000".to_owned());
    let description = signal(String::new());
    let plan = signal(String::new());
    let history = signal(Vec::<TxRow>::new());
    let history_selected = signal(usize::MAX);
    let history_page_no = signal(0usize);
    let history_filter = signal(0usize);
    let history_query = signal(String::new());
    let hide_balance = signal(false);
    let refreshing = signal(false);
    let add_menu_open = signal(false);
    let receive_open = signal(false);
    let address_full = signal(false);
    let experimental_open = signal(false);
    let advanced_open = signal(false);
    let add_network_open = signal(false);
    let net_kind = signal(0usize);
    let busy = signal(false);
    let vault_path = signal(String::new());
    let vault_password = signal(String::new());
    let pending_plan = stored(Option::<PreparedTransfer>::None);
    let signed_hash = signal(String::new());
    let wizard_step = signal(0usize);
    let seed_words = signal(Vec::<String>::new());
    let seed_phrase = stored(String::new());
    let seed_blanks = stored(Vec::<usize>::new());
    let word_a = signal(String::new());
    let word_b = signal(String::new());
    let word_c = signal(String::new());
    let wallet_name = signal(String::new());
    let wallet_password = signal(String::new());
    let wallet_confirm = signal(String::new());
    let journal_rows = signal(Vec::<String>::new());
    let wallet_names = signal(saved.names.clone());
    let token_metas = signal(saved.tokens.clone());
    let keep_awake = signal(saved.keep_awake);
    let language = signal(saved.language.clone());
    let awake_process = stored(Option::<std::process::Child>::None);
    let rename_input = signal(String::new());
    let token_args_input = signal(String::new());
    let token_symbol_input = signal(String::new());
    let token_decimals_input = signal(String::new());
    let descriptors = signal(if saved.descriptors.is_empty() {
        vec![descriptor_path.get()]
    } else {
        saved.descriptors.clone()
    });
    let descriptor_index = signal(saved.descriptor_index);
    let load_path = signal(descriptor_path.get());
    let account_rows = signal(Vec::<String>::new());
    let next_receive = signal(String::new());
    let next_receive_address = signal(String::new());
    let token_rows = signal(Vec::<TokenRow>::new());
    let cell_rows = signal(Vec::<CellRow>::new());
    let selected_cells = stored(Vec::<ckb_types::packed::OutPoint>::new());
    let selected_count = signal(0usize);
    let dao_rows = signal(Vec::<String>::new());
    let dao_deposit_rows = signal(Vec::<String>::new());
    let dao_withdraw_rows = signal(Vec::<String>::new());
    let dao_tab = signal(0usize);
    let dao_available = signal("—".to_owned());
    let dao_locked = signal("—".to_owned());
    let dao_amount = signal(String::new());
    let dao_plan = signal(String::new());
    let dao_hash = signal(String::new());
    let pending_dao = stored(Option::<neuron_core::PreparedDaoDeposit>::None);
    let token_standard = signal(0usize);
    let token_args = signal(String::new());
    let token_receiver = signal(String::new());
    let token_amount = signal(String::new());
    let token_plan = signal(String::new());
    let token_hash = signal(String::new());
    let pending_token = stored(Option::<PreparedTransfer>::None);
    let reviewed_send = signal(String::new());
    let reviewed_token = signal(String::new());
    let reviewed_acp = signal(String::new());
    let reviewed_cheque = signal(String::new());
    let reviewed_pq = signal(String::new());
    let reviewed_dao = signal(String::new());
    let import_mode = signal(0usize);
    let import_phrase = signal(String::new());
    let import_keystore = signal(String::new());
    let import_source_password = signal(String::new());
    let import_new_password = signal(String::new());
    let import_confirm = signal(String::new());
    let acp_amount = signal(String::new());
    let acp_plan = signal(String::new());
    let acp_hash = signal(String::new());
    let pending_acp = stored(Option::<(PreparedTransfer, SignMode)>::None);
    let cheque_sender = signal(String::new());
    let cheque_receiver = signal(String::new());
    let cheque_args = signal(String::new());
    let cheque_amount = signal(String::new());
    let cheque_plan = signal(String::new());
    let cheque_hash = signal(String::new());
    let pending_cheque = stored(Option::<(PreparedTransfer, SignMode)>::None);
    let dark_mode = signal(nsh_core::element::dark());
    let msg_address = signal(String::new());
    let msg_text = signal(String::new());
    let msg_signature = signal(String::new());
    let msg_result = signal(String::new());
    let fee_baseline = signal("—".to_owned());
    let fee_minimum = signal("—".to_owned());
    let fee_median = signal("—".to_owned());
    let sync_label = signal("Sync unknown".to_owned());
    let sync_synced = signal(false);
    let account_capacity = signal("—".to_owned());
    let account_token_rows = signal(Vec::<String>::new());
    let acp_rows = signal(Vec::<String>::new());
    let pq_vault_path = signal(String::new());
    let pq_password = signal(String::new());
    let pq_confirm = signal(String::new());
    let pq_recovery = signal(String::new());
    let pq_address = signal(String::new());
    let pq_receiver = signal(String::new());
    let pq_amount = signal(String::new());
    let pq_plan = signal(String::new());
    let pq_hash = signal(String::new());
    let pending_pq = stored(Option::<PreparedTransfer>::None);
    let plain_pkg_path = signal(String::new());
    let plain_signed_path = signal(String::new());
    let plain_pkg_text = signal(String::new());
    let token_pkg_path = signal(String::new());
    let token_signed_path = signal(String::new());
    let token_pkg_text = signal(String::new());
    let pq_pkg_path = signal(String::new());
    let pq_signed_path = signal(String::new());
    let pq_pkg_text = signal(String::new());
    let backup_vault = signal(String::new());
    let backup_password = signal(String::new());
    let backup_result = signal(String::new());
    let account_history_rows = signal(Vec::<String>::new());
    let account_dao_rows = signal(Vec::<String>::new());

    let refresh_balance = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() || busy.get() {
            status.set("Load a watch address first.".to_owned());
            return;
        }
        busy.set(true);
        status.set("Reading the address through the node indexer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)?;
                source.address_inventory(&watch, 1_000)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner.map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(inventory) => {
                    total.set(dump_ckb(inventory.balance.total_shannons));
                    plain.set(dump_ckb(inventory.balance.plain_shannons));
                    dao_available.set(dump_ckb(inventory.balance.plain_shannons));
                    dao_locked.set(dump_ckb(inventory.balance.dao_shannons));
                    live_cells.set(inventory.balance.live_cells.to_string());
                    tip.set(inventory.balance.indexer_tip.to_string());
                    tokens.set(inventory.tokens.len().to_string());
                    status.set(format!(
                        "Balance read at indexer block {}.",
                        inventory.balance.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not read the balance: {error}")),
            }
        });
    };

    let refresh_history = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() || busy.get() {
            return;
        }
        busy.set(true);
        status.set("Reading committed history…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)?;
                source.address_history(&watch, 100)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner.map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(entries) => {
                    history.set(
                        entries
                            .entries
                            .iter()
                            .take(100)
                            .map(|entry| TxRow {
                                hash: format!("{:#x}", entry.tx_hash),
                                block: entry.block_number,
                                inputs: entry.input_indices.len(),
                                outputs: entry.output_indices.len(),
                                timestamp_ms: entry.timestamp_ms,
                            })
                            .collect::<Vec<_>>(),
                    );
                    history_selected.set(usize::MAX);
                    status.set(format!(
                        "{} committed transactions through block {}.",
                        entries.entries.len(),
                        entries.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not read history: {error}")),
            }
        });
    };

    let review_send = move || {
        let watch = address.get();
        let url = node.get();
        let to = receiver.get();
        let typed = amount.get();
        let rate = fee_rate.get().parse::<u64>().unwrap_or(0);
        if watch.is_empty() || to.is_empty() || typed.is_empty() || rate == 0 || busy.get() {
            plan.set("Enter a receiver, an amount in CKB, and a fee rate.".to_owned());
            return;
        }
        let Some(amount_shannons) = parse_ckb(&typed) else {
            plan.set("Use a CKB amount with at most eight decimals.".to_owned());
            return;
        };
        let selected = selected_cells.get();
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        plan.set("Building the unsigned transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let request = TransferRequest {
                    node_url: &url,
                    network: network(),
                    sender: &watch,
                    receiver: &to,
                    amount_shannons,
                    fee_rate: rate,
                    max_fee_shannons: 100_000_000,
                };
                let excluded = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.excluded_outpoints("testnet"))
                    .map_err(|error| error.to_string())?;
                neuron_core::prepare_transfer_selected(&request, &excluded, &selected)
                    .map_err(|error| error.to_string())
            })
            .await;
            let result = match joined {
                Ok(inner) => inner.map_err(|error| error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(prepared) => {
                    let transaction = prepared.transaction();
                    let fee = prepared.fee_shannons;
                    reviewed_send.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, fee, &[])
                    ));
                    pending_plan.replace(Some(prepared));
                    plan.set(format!(
                        "amount {} CKB · fee {} shannons · {} inputs · {} outputs\nhash {:#x}",
                        dump_ckb(amount_shannons),
                        fee,
                        transaction.inner.inputs.len(),
                        transaction.inner.outputs.len(),
                        transaction.hash
                    ));
                }
                Err(error) => plan.set(format!("Could not plan the transfer: {error}")),
            }
        });
    };

    let review_send_all = move || {
        let watch = address.get();
        let url = node.get();
        let to = receiver.get();
        let rate = fee_rate.get().parse::<u64>().unwrap_or(1_000);
        if watch.is_empty() || to.is_empty() || busy.get() {
            plan.set("Enter a receiver before sweeping the address.".to_owned());
            return;
        }
        let selected = selected_cells.get();
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        plan.set("Building the send-all transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let excluded = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.excluded_outpoints("testnet"))
                    .map_err(|error| error.to_string())?;
                neuron_core::prepare_send_all_selected(
                    &neuron_core::SendAllRequest {
                        node_url: &url,
                        network: network(),
                        sender: &watch,
                        receiver: &to,
                        fee_rate: rate,
                        max_fee_shannons: 100_000_000,
                        max_cells: 1_000,
                    },
                    &excluded,
                    &selected,
                )
                .map_err(|error| error.to_string())
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(prepared) => {
                    let transaction = prepared.transaction();
                    let fee = prepared.fee_shannons;
                    let amount = transaction
                        .inner
                        .outputs
                        .first()
                        .map(|output| output.capacity.value())
                        .unwrap_or(0);
                    reviewed_send.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, fee, &[])
                    ));
                    pending_plan.replace(Some(prepared));
                    plan.set(format!(
                        "send all · amount {} CKB · fee {} shannons · {} inputs · {:#x}",
                        dump_ckb(amount),
                        fee,
                        transaction.inner.inputs.len(),
                        transaction.hash
                    ));
                }
                Err(error) => plan.set(format!("Could not plan the sweep: {error}")),
            }
        });
    };

    let sign_send = move || {
        let watch = address.get();
        let url = node.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        let note = description.get();
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Enter the vault file and its password to sign.".to_owned());
            return;
        }
        let Some(plan) = pending_plan.get() else {
            status.set("Review a transfer before signing it.".to_owned());
            return;
        };
        if reviewed_send.get()
            != plan_key(
                &watch,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed transfer no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Unlocking the vault, signing, and submitting…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                sign_and_send(&plan, &watch, &vault, &password, &url, SignMode::Plain)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    if let Ok(expected) = hash.parse::<ckb_types::H256>() {
                        let _ = neuron_journal::Journal::open_local()
                            .and_then(|journal| journal.set_note(&expected, &note));
                    }
                    signed_hash.set(hash.clone());
                    status.set(format!(
                        "Transaction {hash} submitted and journaled. Refresh its status later."
                    ));
                }
                Err(error) => status.set(format!("Could not send the transfer: {error}")),
            }
        });
    };

    let start_wizard = move || {
        wizard_step.set(0);
        page.set(WIZARD_PAGE);
    };

    let generate_seed_words = move || match generate_seed() {
        Ok((phrase, blanks)) => {
            seed_words.set(
                phrase
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>(),
            );
            seed_phrase.replace(phrase);
            seed_blanks.replace(blanks);
            word_a.set(String::new());
            word_b.set(String::new());
            word_c.set(String::new());
            wizard_step.set(1);
        }
        Err(error) => status.set(format!("Could not generate a seed: {error}")),
    };

    let verify_seed = move || {
        let phrase = seed_phrase.get();
        let blanks = seed_blanks.get();
        let typed = [word_a.get(), word_b.get(), word_c.get()];
        if verify_words(&phrase, &blanks, &typed) {
            wallet_name.set(next_wallet_name(&wallet_names.get(), &language.get()));
            wallet_password.set(String::new());
            wallet_confirm.set(String::new());
            wizard_step.set(3);
            status.set("Set a wallet name and a strong password.".to_owned());
        } else {
            status.set("The missing words do not match the generated seed.".to_owned());
        }
    };

    let finish_wizard = move || {
        let phrase = seed_phrase.get();
        let name = wallet_name.get().trim().to_owned();
        let password = Zeroizing::new(wallet_password.get());
        let confirm = wallet_confirm.get();
        if phrase.is_empty() {
            status.set("Generate a seed first.".to_owned());
            return;
        }
        if name.is_empty() || name.len() > 20 {
            status.set("Choose a wallet name of at most 20 characters.".to_owned());
            return;
        }
        if !password_ok(&password) {
            status.set(
                "Use at least 8 characters with three of: digits, lowercase, uppercase, symbols."
                    .to_owned(),
            );
            return;
        }
        if password.as_str() != confirm {
            status.set("The passwords do not match.".to_owned());
            return;
        }
        let path = wallet_vault_path();
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            status.set(format!("Could not create the vault directory: {error}"));
            return;
        }
        match neuron_vault::create(&path, &phrase, &password) {
            Ok(()) => match NeuronAccount::from_mnemonic(&phrase) {
                Ok(account) => {
                    let descriptor =
                        AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
                    match store_wallet_descriptor(&descriptor, &path, &name) {
                        Ok(descriptor_path_new) => {
                            if let Ok(new_address) = descriptor.primary_address_on(network()) {
                                address.set(new_address);
                            }
                            vault_path.set(path.display().to_string());
                            let mut paths = descriptors.get();
                            paths.retain(|candidate| candidate != &descriptor_path_new);
                            paths.push(descriptor_path_new.clone());
                            let index = paths.len() - 1;
                            descriptors.set(paths.clone());
                            descriptor_index.set(index);
                            descriptor_path.set(descriptor_path_new.clone());
                            let mut names = wallet_names.get();
                            names.retain(|(candidate, _)| candidate != &descriptor_path_new);
                            names.push((descriptor_path_new.clone(), name.clone()));
                            wallet_names.set(names.clone());
                            let _ = save_settings(&SavedSettings {
                                node: Some(node.get()),
                                descriptor: Some(descriptor_path_new.clone()),
                                descriptors: paths,
                                descriptor_index: index,
                                names,
                                tokens: token_metas.get(),
                                keep_awake: keep_awake.get(),
                                language: language.get(),
                            });
                            seed_phrase.replace(String::new());
                            seed_words.set(Vec::new());
                            wizard_step.set(0);
                            page.set(0);
                            status.set(format!(
                                "Wallet '{name}' created at {}. Back up the vault file and its password.",
                                path.display()
                            ));
                        }
                        Err(error) => status.set(format!("Could not save the descriptor: {error}")),
                    }
                }
                Err(error) => status.set(format!("Could not derive the address: {error}")),
            },
            Err(error) => status.set(format!("Could not create the vault: {error}")),
        }
    };

    let save_settings_action = move || {
        let settings = SavedSettings {
            node: Some(node.get()),
            descriptor: Some(descriptor_path.get()),
            descriptors: descriptors.get(),
            descriptor_index: descriptor_index.get(),
            names: wallet_names.get(),
            tokens: token_metas.get(),
            keep_awake: keep_awake.get(),
            language: language.get(),
        };
        match save_settings(&settings) {
            Ok(()) => status.set("Settings saved.".to_owned()),
            Err(error) => status.set(format!("Could not save settings: {error}")),
        }
    };

    let load_journal = move || match Journal::open_local().and_then(|journal| journal.list()) {
        Ok(records) => {
            journal_rows.set(
                records
                    .iter()
                    .map(|record| {
                        format!(
                            "{} · {} · {}",
                            short(&format!("{:#x}", record.tx_hash), 18, 8),
                            record
                                .chain_status
                                .as_ref()
                                .map(|status| format!("{status:?}").to_ascii_lowercase())
                                .unwrap_or_else(|| "not checked".to_owned()),
                            match record.submission {
                                Submission::Requested => "requested",
                                Submission::Accepted => "accepted",
                            },
                        )
                        .trim_end()
                        .to_owned()
                    })
                    .collect::<Vec<_>>(),
            );
            status.set(format!("Loaded {} local submissions.", records.len()));
        }
        Err(error) => status.set(format!("Could not read the journal: {error}")),
    };

    let refresh_journal = move || {
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || {
                let journal = Journal::open_local().map_err(|error| error.to_string())?;
                let records = journal.list().map_err(|error| error.to_string())?;
                for record in &records {
                    if let Ok(report) =
                        neuron_core::transaction_status(&url, network(), record.tx_hash.clone())
                    {
                        let _ = journal.update_status(
                            &record.tx_hash,
                            report.status,
                            report.rejection_reason.clone(),
                        );
                    }
                }
                journal.list().map_err(|error| error.to_string())
            })
            .await;
            match joined {
                Ok(Ok(records)) => {
                    journal_rows.set(
                        records
                            .iter()
                            .map(|record| {
                                format!(
                                    "{} · {}",
                                    short(&format!("{:#x}", record.tx_hash), 18, 8),
                                    record
                                        .chain_status
                                        .as_ref()
                                        .map(|status| format!("{status:?}").to_ascii_lowercase())
                                        .unwrap_or_else(|| "not checked".to_owned())
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    status.set(format!("Refreshed {} local submissions.", records.len()));
                }
                Ok(Err(error)) => status.set(format!("Could not refresh the journal: {error}")),
                Err(error) => status.set(format!("Could not refresh the journal: {error}")),
            }
        });
    };

    let persist_accounts = move || {
        let settings = SavedSettings {
            node: Some(node.get()),
            descriptor: Some(descriptor_path.get()),
            descriptors: descriptors.get(),
            descriptor_index: descriptor_index.get(),
            names: wallet_names.get(),
            tokens: token_metas.get(),
            keep_awake: keep_awake.get(),
            language: language.get(),
        };
        let _ = save_settings(&settings);
    };

    // Any edit, account switch, or network switch drops every reviewed plan:
    // a signer must never act on a transaction the user did not just review.
    let invalidate_plans = move || {
        plan.set(String::new());
        token_plan.set(String::new());
        dao_plan.set(String::new());
        acp_plan.set(String::new());
        cheque_plan.set(String::new());
        pq_plan.set(String::new());
        signed_hash.set(String::new());
        token_hash.set(String::new());
        dao_hash.set(String::new());
        acp_hash.set(String::new());
        cheque_hash.set(String::new());
        pq_hash.set(String::new());
        pending_plan.with(|slot| slot.take());
        pending_token.with(|slot| slot.take());
        pending_dao.with(|slot| slot.take());
        pending_acp.with(|slot| slot.take());
        pending_cheque.with(|slot| slot.take());
        pending_pq.with(|slot| slot.take());
        reviewed_send.set(String::new());
        reviewed_token.set(String::new());
        reviewed_acp.set(String::new());
        reviewed_cheque.set(String::new());
        reviewed_pq.set(String::new());
        reviewed_dao.set(String::new());
    };
    let invalidate_send = invalidate_plans;
    let invalidate_on_network = invalidate_plans;

    let invalidate_on_account = invalidate_plans;
    let select_account = move |index: usize| {
        let paths = descriptors.get();
        if let Some(path) = paths.get(index).cloned() {
            match descriptor_address(&path) {
                Ok(new_address) => {
                    descriptor_path.set(path);
                    address.set(new_address);
                    descriptor_index.set(index);
                    persist_accounts();
                    invalidate_on_account();
                    status.set("Account selected.".to_owned());
                }
                Err(error) => status.set(format!("Could not read the descriptor: {error}")),
            }
        }
    };

    let load_descriptor = move || {
        let path = load_path.get();
        match descriptor_address(&path) {
            Ok(new_address) => {
                let mut paths = descriptors.get();
                if !paths.contains(&path) {
                    paths.push(path.clone());
                }
                let index = paths
                    .iter()
                    .position(|candidate| candidate == &path)
                    .unwrap_or(0);
                descriptors.set(paths);
                descriptor_index.set(index);
                descriptor_path.set(path);
                address.set(new_address);
                persist_accounts();
                invalidate_on_account();
                status.set("Public account loaded.".to_owned());
            }
            Err(error) => status.set(format!("Could not load the descriptor: {error}")),
        }
    };

    let scan_account = move || {
        let path = descriptor_path.get();
        let url = node.get();
        busy.set(true);
        status.set("Scanning both HD branches…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
                let descriptor =
                    AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
                let account = descriptor
                    .neuron_account()
                    .map_err(|error| error.to_string())?
                    .ok_or("Only Neuron mnemonic accounts scan HD branches")?;
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let report = neuron_core::discover_account(
                    &account,
                    &source,
                    network(),
                    neuron_core::DiscoveryOptions {
                        gap_limit: 20,
                        max_addresses_per_branch: 200,
                    },
                )
                .map_err(|error| error.to_string())?;
                let next_address = report
                    .next_receiving_index()
                    .and_then(|index| {
                        descriptor
                            .address_on(network(), Branch::Receiving, index)
                            .ok()
                    })
                    .unwrap_or_default();
                Ok::<_, String>((report, next_address))
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((report, next_address)) => {
                    account_rows.set(
                        report
                            .receiving
                            .used
                            .iter()
                            .chain(&report.change.used)
                            .map(|used| {
                                format!(
                                    "{:?} #{} · {} · {} CKB",
                                    used.branch,
                                    used.index,
                                    short(&used.address, 14, 8),
                                    dump_ckb(used.live_capacity_shannons)
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    if let Some(index) = report.next_receiving_index() {
                        next_receive.set(index.to_string());
                    }
                    next_receive_address.set(next_address);
                    status.set(format!(
                        "Scan {} · {} used addresses · {} CKB live.",
                        if report.complete() {
                            "complete"
                        } else {
                            "incomplete"
                        },
                        report.receiving.used.len() + report.change.used.len(),
                        dump_ckb(report.live_capacity_shannons)
                    ));
                }
                Err(error) => status.set(format!("Could not scan the account: {error}")),
            }
        });
    };

    // One task per address change: balance, cells, tokens, and history in a
    // single indexer session. Four separate tasks made a wallet switch issue
    // four connections and re-render on each of their many signal writes.
    let wallet_request = signal(0u64);
    let refresh_wallet = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() {
            refreshing.set(false);
            return;
        }
        let request = wallet_request.get().wrapping_add(1);
        wallet_request.set(request);
        refreshing.set(true);
        status.set("Loading the selected wallet…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let inventory = source
                    .address_inventory(&watch, 1_000)
                    .map_err(|error| error.to_string())?;
                let history_report = source
                    .address_history(&watch, 100)
                    .map_err(|error| error.to_string())?;
                let protected = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.list("testnet"))
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .map(|cell| (format!("{:#x}", cell.tx_hash), cell.index))
                    .collect::<Vec<_>>();
                Ok::<_, String>((inventory, history_report, protected))
            })
            .await;
            if wallet_request.get() != request {
                return;
            }
            refreshing.set(false);
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            match result {
                Ok((inventory, history_report, protected)) => {
                    let balance = inventory.balance;
                    total.set(dump_ckb(balance.total_shannons));
                    plain.set(dump_ckb(balance.plain_shannons));
                    dao_available.set(dump_ckb(balance.plain_shannons));
                    dao_locked.set(dump_ckb(balance.dao_shannons));
                    live_cells.set(balance.live_cells.to_string());
                    tip.set(balance.indexer_tip.to_string());
                    tokens.set(inventory.tokens.len().to_string());
                    let (token_rows_value, cell_rows_value) =
                        inventory_rows(&inventory, &protected);
                    token_rows.set(token_rows_value);
                    cell_rows.set(cell_rows_value);
                    history.set(
                        history_report
                            .entries
                            .iter()
                            .take(100)
                            .map(|entry| TxRow {
                                hash: format!("{:#x}", entry.tx_hash),
                                block: entry.block_number,
                                inputs: entry.input_indices.len(),
                                outputs: entry.output_indices.len(),
                                timestamp_ms: entry.timestamp_ms,
                            })
                            .collect::<Vec<_>>(),
                    );
                    history_selected.set(usize::MAX);
                    status.set(format!(
                        "{} token types · {} live cells · {} transactions at indexer block {}.",
                        inventory.tokens.len(),
                        inventory.cells.len(),
                        history_report.entries.len(),
                        balance.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not load the wallet: {error}")),
            }
        });
    };

    let load_assets = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() {
            status.set("Select an account first.".to_owned());
            return;
        }
        busy.set(true);
        status.set("Reading assets and cells…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let inventory = source
                    .address_inventory(&watch, 1_000)
                    .map_err(|error| error.to_string())?;
                let protected = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.list("testnet"))
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .map(|cell| (cell.tx_hash, cell.index))
                    .collect::<Vec<_>>();
                Ok::<_, String>((inventory, protected))
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((inventory, protected)) => {
                    let protected_hex = protected
                        .iter()
                        .map(|(hash, index)| (format!("{hash:#x}"), *index))
                        .collect::<Vec<_>>();
                    let (tokens, cells) = inventory_rows(&inventory, &protected_hex);
                    token_rows.set(tokens);
                    cell_rows.set(cells);
                    status.set(format!(
                        "{} token types · {} live cells at indexer block {}.",
                        inventory.tokens.len(),
                        inventory.cells.len(),
                        inventory.balance.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not read assets: {error}")),
            }
        });
    };

    let load_assets = std::rc::Rc::new(load_assets);
    let protect_action: std::rc::Rc<dyn Fn(String, u32, bool)> = {
        let load = load_assets.clone();
        std::rc::Rc::new(move |hash: String, index: u32, protect: bool| {
            let Ok(h256) = hash.parse::<ckb_types::H256>() else {
                status.set("Invalid cell hash.".to_owned());
                return;
            };
            let result = match neuron_journal::CellProtection::open_local() {
                Ok(protection) => {
                    if protect {
                        protection
                            .protect("testnet", h256, index, "")
                            .map_err(|error| error.to_string())
                    } else {
                        protection
                            .unprotect("testnet", &h256, index)
                            .map_err(|error| error.to_string())
                    }
                }
                Err(error) => Err(error),
            };
            match result {
                Ok(()) => {
                    status.set(if protect {
                        "Cell protected from spending.".to_owned()
                    } else {
                        "Cell protection removed.".to_owned()
                    });
                    load();
                }
                Err(error) => status.set(format!("Could not change protection: {error}")),
            }
        })
    };
    let select_action: std::rc::Rc<dyn Fn(String, u32, bool)> =
        std::rc::Rc::new(move |hash: String, index: u32, select: bool| {
            let Ok(h256) = hash.parse::<ckb_types::H256>() else {
                status.set("Invalid cell hash.".to_owned());
                return;
            };
            let hash = ckb_types::packed::Byte32::new(h256.0);
            let point = ckb_types::packed::OutPoint::new(hash, index);
            let mut points = selected_cells.get();
            if select {
                if !points.contains(&point) {
                    points.push(point);
                }
            } else {
                points.retain(|candidate| candidate != &point);
            }
            selected_count.set(points.len());
            selected_cells.replace(points);
        });

    let load_dao = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() || busy.get() {
            status.set("Select an account first.".to_owned());
            return;
        }
        busy.set(true);
        status.set("Reading DAO positions…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                source
                    .dao_positions(&watch, 1_000)
                    .map_err(|error| error.to_string())
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(positions) => {
                    let row = |position: &neuron_core::DaoPosition| {
                        format!(
                            "{} CKB · block {}{}",
                            dump_ckb(position.capacity_shannons),
                            position.block_number,
                            position
                                .deposit_block_number
                                .map(|block| format!(" · deposit {block}"))
                                .unwrap_or_default()
                        )
                    };
                    dao_deposit_rows.set(
                        positions
                            .positions
                            .iter()
                            .filter(|position| {
                                matches!(position.phase, neuron_core::DaoPhase::Deposited)
                            })
                            .map(row)
                            .collect::<Vec<_>>(),
                    );
                    dao_withdraw_rows.set(
                        positions
                            .positions
                            .iter()
                            .filter(|position| {
                                matches!(position.phase, neuron_core::DaoPhase::PreparingWithdrawal)
                            })
                            .map(row)
                            .collect::<Vec<_>>(),
                    );
                    dao_rows.set(Vec::new());
                    status.set(format!(
                        "{} DAO positions at indexer block {}.",
                        positions.positions.len(),
                        positions.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not read DAO positions: {error}")),
            }
        });
    };

    let review_token = move || {
        // A new review always replaces the previous plan, even if it fails.
        pending_token.with(|slot| slot.take());
        token_plan.set(String::new());
        token_hash.set(String::new());
        let watch = address.get();
        let url = node.get();
        let receiver = token_receiver.get();
        let args = token_args.get();
        let typed = token_amount.get();
        let standard = token_standard.get();
        if watch.is_empty() || receiver.is_empty() || args.is_empty() {
            token_plan.set("Fill in the type args, receiver, and token units.".to_owned());
            return;
        }
        let Ok(amount) = typed.trim().parse::<u128>() else {
            token_plan.set("Token units must be an unsigned integer.".to_owned());
            return;
        };
        if amount == 0 || busy.get() {
            token_plan.set("Token units must be positive.".to_owned());
            return;
        }
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        token_plan.set("Building the unsigned token transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let request = neuron_core::XudtTransferRequest {
                    node_url: &url,
                    network: network(),
                    sender: &watch,
                    receiver: &receiver,
                    type_args: &args,
                    amount,
                    fee_rate: 1_000,
                    max_fee_shannons: 100_000_000,
                    max_cells: 10_000,
                };
                let prepared = if standard == 0 {
                    neuron_core::prepare_basic_sudt_transfer(&request)
                } else {
                    neuron_core::prepare_basic_xudt_transfer(&request)
                }
                .map_err(|error| error.to_string())?;
                neuron_journal::CellProtection::open_local()
                    .and_then(|protection| {
                        protection.ensure_unprotected("testnet", &prepared.transaction())
                    })
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(prepared)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(prepared) => {
                    let transaction = prepared.transaction();
                    let fee = prepared.fee_shannons;
                    reviewed_token.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, fee, &[])
                    ));
                    pending_token.replace(Some(prepared));
                    token_plan.set(format!(
                        "{} units · fee {} shannons · {} inputs · {} outputs\nhash {:#x}",
                        amount,
                        fee,
                        transaction.inner.inputs.len(),
                        transaction.inner.outputs.len(),
                        transaction.hash
                    ));
                }
                Err(error) => token_plan.set(format!("Could not plan the token transfer: {error}")),
            }
        });
    };

    let send_token = move || {
        let watch = address.get();
        let url = node.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Enter the vault file and its password to sign.".to_owned());
            return;
        }
        let Some(plan) = pending_token.get() else {
            status.set("Review the token transfer before signing it.".to_owned());
            return;
        };
        if reviewed_token.get()
            != plan_key(
                &watch,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed token transfer no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Signing and submitting the token transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                sign_and_send(&plan, &watch, &vault, &password, &url, SignMode::Plain)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    if let Ok(expected) = hash.parse::<ckb_types::H256>() {
                        let _ = neuron_journal::Journal::open_local()
                            .and_then(|journal| journal.set_note(&expected, &description.get()));
                    }
                    token_hash.set(hash.clone());
                    status.set(format!("Token transaction {hash} submitted and journaled."));
                }
                Err(error) => status.set(format!("Could not send the token transfer: {error}")),
            }
        });
    };

    let open_import = move || {
        import_phrase.set(String::new());
        import_keystore.set(String::new());
        import_source_password.set(String::new());
        import_new_password.set(String::new());
        import_confirm.set(String::new());
        page.set(IMPORT_PAGE);
    };

    let import_wallet = move || {
        let mode = import_mode.get();
        let new_password = Zeroizing::new(import_new_password.get());
        let confirm = import_confirm.get();
        if new_password.as_str() != confirm {
            status.set("The passwords do not match.".to_owned());
            return;
        }
        if !password_ok(&new_password) {
            status.set(
                "Use at least 8 characters with three of: digits, lowercase, uppercase, symbols."
                    .to_owned(),
            );
            return;
        }
        let path = wallet_vault_path();
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            status.set(format!("Could not create the vault directory: {error}"));
            return;
        }
        let account = if mode == 0 {
            NeuronAccount::from_mnemonic(&import_phrase.get()).map_err(|error| error.to_string())
        } else {
            let source = import_keystore.get();
            let source_password = Zeroizing::new(import_source_password.get());
            match neuron_vault::read_legacy_master_key(
                std::path::Path::new(&source),
                &source_password,
            ) {
                Ok(master) => {
                    match neuron_vault::create_neuron_master_key(&path, &master, &new_password) {
                        Ok(()) => NeuronAccount::from_master_key(&master)
                            .map_err(|error| error.to_string()),
                        Err(error) => Err(error.to_string()),
                    }
                }
                Err(error) => Err(error.to_string()),
            }
        };
        let account = match account {
            Ok(account) => account,
            Err(error) => {
                status.set(format!("Could not read the wallet: {error}"));
                return;
            }
        };
        if mode == 0
            && let Err(error) = neuron_vault::create(&path, &import_phrase.get(), &new_password)
        {
            status.set(format!("Could not create the vault: {error}"));
            return;
        }
        let descriptor = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet);
        let name = next_wallet_name(&wallet_names.get(), &language.get());
        match store_wallet_descriptor(&descriptor, &path, &name) {
            Ok(descriptor_path_new) => {
                if let Ok(new_address) = descriptor.primary_address_on(network()) {
                    address.set(new_address);
                }
                vault_path.set(path.display().to_string());
                let mut paths = descriptors.get();
                paths.retain(|candidate| candidate != &descriptor_path_new);
                paths.push(descriptor_path_new.clone());
                let index = paths.len() - 1;
                descriptors.set(paths.clone());
                descriptor_index.set(index);
                descriptor_path.set(descriptor_path_new.clone());
                let mut names = wallet_names.get();
                names.retain(|(candidate, _)| candidate != &descriptor_path_new);
                names.push((descriptor_path_new.clone(), name.clone()));
                wallet_names.set(names.clone());
                let _ = save_settings(&SavedSettings {
                    node: Some(node.get()),
                    descriptor: Some(descriptor_path_new),
                    descriptors: paths,
                    descriptor_index: index,
                    names,
                    tokens: token_metas.get(),
                    keep_awake: keep_awake.get(),
                    language: language.get(),
                });
                page.set(0);
                status.set(format!(
                    "{name} imported at {}. Back up the vault file and its password.",
                    path.display()
                ));
            }
            Err(error) => status.set(format!("Could not save the descriptor: {error}")),
        }
    };

    let select_account = move |index: usize| {
        let paths = descriptors.get();
        if let Some(path) = paths.get(index).cloned() {
            match descriptor_address(&path) {
                Ok(new_address) => {
                    descriptor_path.set(path);
                    address.set(new_address);
                    descriptor_index.set(index);
                    persist_accounts();
                    invalidate_on_account();
                    status.set("Account selected.".to_owned());
                }
                Err(error) => status.set(format!("Could not read the descriptor: {error}")),
            }
        }
    };

    let load_descriptor = move || {
        let path = load_path.get();
        match descriptor_address(&path) {
            Ok(new_address) => {
                let mut paths = descriptors.get();
                if !paths.contains(&path) {
                    paths.push(path.clone());
                }
                let index = paths
                    .iter()
                    .position(|candidate| candidate == &path)
                    .unwrap_or(0);
                descriptors.set(paths);
                descriptor_index.set(index);
                descriptor_path.set(path);
                address.set(new_address);
                persist_accounts();
                invalidate_on_account();
                status.set("Public account loaded.".to_owned());
            }
            Err(error) => status.set(format!("Could not load the descriptor: {error}")),
        }
    };

    let scan_account = move || {
        let path = descriptor_path.get();
        let url = node.get();
        busy.set(true);
        status.set("Scanning both HD branches…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
                let descriptor =
                    AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
                let account = descriptor
                    .neuron_account()
                    .map_err(|error| error.to_string())?
                    .ok_or("Only Neuron mnemonic accounts scan HD branches")?;
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let report = neuron_core::discover_account(
                    &account,
                    &source,
                    network(),
                    neuron_core::DiscoveryOptions {
                        gap_limit: 20,
                        max_addresses_per_branch: 200,
                    },
                )
                .map_err(|error| error.to_string())?;
                let next_address = report
                    .next_receiving_index()
                    .and_then(|index| {
                        descriptor
                            .address_on(network(), Branch::Receiving, index)
                            .ok()
                    })
                    .unwrap_or_default();
                Ok::<_, String>((report, next_address))
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((report, next_address)) => {
                    account_rows.set(
                        report
                            .receiving
                            .used
                            .iter()
                            .chain(&report.change.used)
                            .map(|used| {
                                format!(
                                    "{:?} #{} · {} · {} CKB",
                                    used.branch,
                                    used.index,
                                    short(&used.address, 14, 8),
                                    dump_ckb(used.live_capacity_shannons)
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    if let Some(index) = report.next_receiving_index() {
                        next_receive.set(index.to_string());
                    }
                    next_receive_address.set(next_address);
                    status.set(format!(
                        "Scan {} · {} used addresses · {} CKB live.",
                        if report.complete() {
                            "complete"
                        } else {
                            "incomplete"
                        },
                        report.receiving.used.len() + report.change.used.len(),
                        dump_ckb(report.live_capacity_shannons)
                    ));
                }
                Err(error) => status.set(format!("Could not scan the account: {error}")),
            }
        });
    };

    let load_assets = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() {
            status.set("Select an account first.".to_owned());
            return;
        }
        busy.set(true);
        status.set("Reading assets and cells…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let inventory = source
                    .address_inventory(&watch, 1_000)
                    .map_err(|error| error.to_string())?;
                let protected = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.list("testnet"))
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .map(|cell| (cell.tx_hash, cell.index))
                    .collect::<Vec<_>>();
                Ok::<_, String>((inventory, protected))
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((inventory, protected)) => {
                    let protected_hex = protected
                        .iter()
                        .map(|(hash, index)| (format!("{hash:#x}"), *index))
                        .collect::<Vec<_>>();
                    let (tokens, cells) = inventory_rows(&inventory, &protected_hex);
                    token_rows.set(tokens);
                    cell_rows.set(cells);
                    status.set(format!(
                        "{} token types · {} live cells at indexer block {}.",
                        inventory.tokens.len(),
                        inventory.cells.len(),
                        inventory.balance.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not read assets: {error}")),
            }
        });
    };

    let load_assets = std::rc::Rc::new(load_assets);
    let protect_action: std::rc::Rc<dyn Fn(String, u32, bool)> = {
        let load = load_assets.clone();
        std::rc::Rc::new(move |hash: String, index: u32, protect: bool| {
            let Ok(h256) = hash.parse::<ckb_types::H256>() else {
                status.set("Invalid cell hash.".to_owned());
                return;
            };
            let result = match neuron_journal::CellProtection::open_local() {
                Ok(protection) => {
                    if protect {
                        protection
                            .protect("testnet", h256, index, "")
                            .map_err(|error| error.to_string())
                    } else {
                        protection
                            .unprotect("testnet", &h256, index)
                            .map_err(|error| error.to_string())
                    }
                }
                Err(error) => Err(error),
            };
            match result {
                Ok(()) => {
                    status.set(if protect {
                        "Cell protected from spending.".to_owned()
                    } else {
                        "Cell protection removed.".to_owned()
                    });
                    load();
                }
                Err(error) => status.set(format!("Could not change protection: {error}")),
            }
        })
    };
    let select_action: std::rc::Rc<dyn Fn(String, u32, bool)> =
        std::rc::Rc::new(move |hash: String, index: u32, select: bool| {
            let Ok(h256) = hash.parse::<ckb_types::H256>() else {
                status.set("Invalid cell hash.".to_owned());
                return;
            };
            let hash = ckb_types::packed::Byte32::new(h256.0);
            let point = ckb_types::packed::OutPoint::new(hash, index);
            let mut points = selected_cells.get();
            if select {
                if !points.contains(&point) {
                    points.push(point);
                }
            } else {
                points.retain(|candidate| candidate != &point);
            }
            selected_count.set(points.len());
            selected_cells.replace(points);
        });

    let load_dao = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() || busy.get() {
            status.set("Select an account first.".to_owned());
            return;
        }
        busy.set(true);
        status.set("Reading DAO positions…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                source
                    .dao_positions(&watch, 1_000)
                    .map_err(|error| error.to_string())
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(positions) => {
                    let row = |position: &neuron_core::DaoPosition| {
                        format!(
                            "{} CKB · block {}{}",
                            dump_ckb(position.capacity_shannons),
                            position.block_number,
                            position
                                .deposit_block_number
                                .map(|block| format!(" · deposit {block}"))
                                .unwrap_or_default()
                        )
                    };
                    dao_deposit_rows.set(
                        positions
                            .positions
                            .iter()
                            .filter(|position| {
                                matches!(position.phase, neuron_core::DaoPhase::Deposited)
                            })
                            .map(row)
                            .collect::<Vec<_>>(),
                    );
                    dao_withdraw_rows.set(
                        positions
                            .positions
                            .iter()
                            .filter(|position| {
                                matches!(position.phase, neuron_core::DaoPhase::PreparingWithdrawal)
                            })
                            .map(row)
                            .collect::<Vec<_>>(),
                    );
                    dao_rows.set(Vec::new());
                    status.set(format!(
                        "{} DAO positions at indexer block {}.",
                        positions.positions.len(),
                        positions.indexer_tip
                    ));
                }
                Err(error) => status.set(format!("Could not read DAO positions: {error}")),
            }
        });
    };

    let review_token = move || {
        // A new review always replaces the previous plan, even if it fails.
        pending_token.with(|slot| slot.take());
        token_plan.set(String::new());
        token_hash.set(String::new());
        let watch = address.get();
        let url = node.get();
        let receiver = token_receiver.get();
        let args = token_args.get();
        let typed = token_amount.get();
        let standard = token_standard.get();
        if watch.is_empty() || receiver.is_empty() || args.is_empty() {
            token_plan.set("Fill in the type args, receiver, and token units.".to_owned());
            return;
        }
        let Ok(amount) = typed.trim().parse::<u128>() else {
            token_plan.set("Token units must be an unsigned integer.".to_owned());
            return;
        };
        if amount == 0 || busy.get() {
            token_plan.set("Token units must be positive.".to_owned());
            return;
        }
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        token_plan.set("Building the unsigned token transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let request = neuron_core::XudtTransferRequest {
                    node_url: &url,
                    network: network(),
                    sender: &watch,
                    receiver: &receiver,
                    type_args: &args,
                    amount,
                    fee_rate: 1_000,
                    max_fee_shannons: 100_000_000,
                    max_cells: 10_000,
                };
                let prepared = if standard == 0 {
                    neuron_core::prepare_basic_sudt_transfer(&request)
                } else {
                    neuron_core::prepare_basic_xudt_transfer(&request)
                }
                .map_err(|error| error.to_string())?;
                neuron_journal::CellProtection::open_local()
                    .and_then(|protection| {
                        protection.ensure_unprotected("testnet", &prepared.transaction())
                    })
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(prepared)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(prepared) => {
                    let transaction = prepared.transaction();
                    let fee = prepared.fee_shannons;
                    reviewed_token.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, fee, &[])
                    ));
                    pending_token.replace(Some(prepared));
                    token_plan.set(format!(
                        "{} units · fee {} shannons · {} inputs · {} outputs\nhash {:#x}",
                        amount,
                        fee,
                        transaction.inner.inputs.len(),
                        transaction.inner.outputs.len(),
                        transaction.hash
                    ));
                }
                Err(error) => token_plan.set(format!("Could not plan the token transfer: {error}")),
            }
        });
    };

    let send_token = move || {
        let watch = address.get();
        let url = node.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Enter the vault file and its password to sign.".to_owned());
            return;
        }
        let Some(plan) = pending_token.get() else {
            status.set("Review the token transfer before signing it.".to_owned());
            return;
        };
        if reviewed_token.get()
            != plan_key(
                &watch,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed token transfer no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Signing and submitting the token transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                sign_and_send(&plan, &watch, &vault, &password, &url, SignMode::Plain)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    if let Ok(expected) = hash.parse::<ckb_types::H256>() {
                        let _ = neuron_journal::Journal::open_local()
                            .and_then(|journal| journal.set_note(&expected, &description.get()));
                    }
                    token_hash.set(hash.clone());
                    status.set(format!("Token transaction {hash} submitted and journaled."));
                }
                Err(error) => status.set(format!("Could not send the token transfer: {error}")),
            }
        });
    };

    let open_import = move || {
        import_phrase.set(String::new());
        import_keystore.set(String::new());
        import_source_password.set(String::new());
        import_new_password.set(String::new());
        import_confirm.set(String::new());
        page.set(IMPORT_PAGE);
    };

    let import_wallet = move || {
        let mode = import_mode.get();
        let new_password = Zeroizing::new(import_new_password.get());
        let confirm = import_confirm.get();
        if new_password.as_str() != confirm {
            status.set("The passwords do not match.".to_owned());
            return;
        }
        if !password_ok(&new_password) {
            status.set(
                "Use at least 8 characters with three of: digits, lowercase, uppercase, symbols."
                    .to_owned(),
            );
            return;
        }
        let path = wallet_vault_path();
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            status.set(format!("Could not create the vault directory: {error}"));
            return;
        }
        let (created, derived) = if mode == 0 {
            let phrase = import_phrase.get();
            (
                neuron_vault::create(&path, &phrase, &new_password)
                    .map_err(|error| error.to_string()),
                derive_address(&phrase),
            )
        } else {
            let source = import_keystore.get();
            let source_password = Zeroizing::new(import_source_password.get());
            match neuron_vault::read_legacy_master_key(
                std::path::Path::new(&source),
                &source_password,
            ) {
                Ok(master) => (
                    neuron_vault::create_neuron_master_key(&path, &master, &new_password)
                        .map_err(|error| error.to_string()),
                    NeuronAccount::from_master_key(&master)
                        .map_err(|error| error.to_string())
                        .and_then(|account| {
                            AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet)
                                .primary_address_on(network())
                                .map_err(|error| error.to_string())
                        }),
                ),
                Err(error) => (Err(error.to_string()), Err(error.to_string())),
            }
        };
        match (created, derived) {
            (Ok(()), Ok(new_address)) => {
                address.set(new_address);
                vault_path.set(path.display().to_string());
                page.set(0);
                status.set(format!(
                    "Wallet imported at {}. Back up the vault file and its password.",
                    path.display()
                ));
            }
            (Err(error), _) => status.set(format!("Could not import the wallet: {error}")),
            (Ok(()), Err(error)) => status.set(format!("Could not derive the address: {error}")),
        }
    };

    let plan_acp = move |kind: usize| {
        let watch = address.get();
        let url = node.get();
        let typed = acp_amount.get();
        if watch.is_empty() || busy.get() {
            status.set("Select an account first.".to_owned());
            return;
        }
        let amount = parse_ckb(&typed).unwrap_or(0);
        if kind < 2 && amount == 0 {
            acp_plan.set("Enter an amount in CKB.".to_owned());
            return;
        }
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        acp_plan.set("Building the ACP transaction…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let acp_address = neuron_core::acp_address_for_standard(&watch)
                    .map_err(|error| error.to_string())?;
                let excluded = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.excluded_outpoints("testnet"))
                    .map_err(|error| error.to_string())?;
                match kind {
                    0 => neuron_core::prepare_acp_creation_selected(
                        &TransferRequest {
                            node_url: &url,
                            network: network(),
                            sender: &watch,
                            receiver: &acp_address,
                            amount_shannons: amount,
                            fee_rate: 1_000,
                            max_fee_shannons: 100_000_000,
                        },
                        &excluded,
                        &[],
                    )
                    .map(|plan| (plan, SignMode::Plain))
                    .map_err(|error| error.to_string()),
                    1 => neuron_core::prepare_acp_deposit(
                        &TransferRequest {
                            node_url: &url,
                            network: network(),
                            sender: &watch,
                            receiver: &acp_address,
                            amount_shannons: amount,
                            fee_rate: 1_000,
                            max_fee_shannons: 100_000_000,
                        },
                        &excluded,
                    )
                    .map(|plan| (plan, SignMode::AcpDeposit))
                    .map_err(|error| error.to_string()),
                    _ => neuron_core::prepare_acp_withdrawal(
                        &neuron_core::SendAllRequest {
                            node_url: &url,
                            network: network(),
                            sender: &watch,
                            receiver: &watch,
                            fee_rate: 1_000,
                            max_fee_shannons: 100_000_000,
                            max_cells: 1_000,
                        },
                        &excluded,
                    )
                    .map(|plan| (plan, SignMode::AcpWithdrawal))
                    .map_err(|error| error.to_string()),
                }
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((plan, mode)) => {
                    let transaction = plan.transaction();
                    acp_plan.set(format!(
                        "{} · fee {} shannons · {} inputs · {:#x}",
                        match kind {
                            0 => "create ACP cell",
                            1 => "deposit into ACP",
                            _ => "withdraw ACP cell",
                        },
                        plan.fee_shannons,
                        transaction.inner.inputs.len(),
                        transaction.hash
                    ));
                    reviewed_acp.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, plan.fee_shannons, &[])
                    ));
                    pending_acp.replace(Some((plan, mode)));
                }
                Err(error) => acp_plan.set(format!("Could not plan the ACP transaction: {error}")),
            }
        });
    };

    let send_acp = move || {
        let watch = address.get();
        let url = node.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Enter the vault file and its password to sign.".to_owned());
            return;
        }
        let Some((plan, mode)) = pending_acp.get() else {
            status.set("Review the ACP transaction first.".to_owned());
            return;
        };
        if reviewed_acp.get()
            != plan_key(
                &watch,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed ACP transaction no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Signing and submitting the ACP transaction…".to_owned());
        spawn(async move {
            let joined =
                blocking(move || sign_and_send(&plan, &watch, &vault, &password, &url, mode)).await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    acp_hash.set(hash.clone());
                    status.set(format!("ACP transaction {hash} submitted."));
                }
                Err(error) => status.set(format!("Could not send the ACP transaction: {error}")),
            }
        });
    };

    let plan_cheque = move |kind: usize| {
        let watch = address.get();
        let url = node.get();
        let args = cheque_args.get();
        let other = if kind == 0 || kind == 2 {
            cheque_receiver.get()
        } else {
            cheque_sender.get()
        };
        if watch.is_empty() || args.is_empty() || other.is_empty() || busy.get() {
            cheque_plan.set("Fill in the type args and the other party's address.".to_owned());
            return;
        }
        let amount = cheque_amount.get().parse::<u128>().unwrap_or(0);
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        cheque_plan.set("Building the Cheque transaction…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let excluded = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.excluded_outpoints("testnet"))
                    .map_err(|error| error.to_string())?;
                match kind {
                    0 => {
                        if amount == 0 {
                            return Err("Enter the token units to put in the cheque.".to_owned());
                        }
                        let cheque = neuron_core::cheque_address(&watch, &other)
                            .map_err(|error| error.to_string())?;
                        neuron_core::prepare_basic_sudt_cheque_issue(
                            &neuron_core::XudtTransferRequest {
                                node_url: &url,
                                network: network(),
                                sender: &watch,
                                receiver: &cheque,
                                type_args: &args,
                                amount,
                                fee_rate: 1_000,
                                max_fee_shannons: 100_000_000,
                                max_cells: 10_000,
                            },
                            &other,
                        )
                        .map(|plan| (plan, SignMode::Plain))
                        .map_err(|error| error.to_string())
                    }
                    1 => neuron_core::prepare_basic_sudt_cheque_claim(
                        &neuron_core::ChequeClaimRequest {
                            node_url: &url,
                            network: network(),
                            sender: &other,
                            receiver: &watch,
                            type_args: &args,
                            fee_rate: 1_000,
                            max_fee_shannons: 100_000_000,
                            max_cells: 10_000,
                        },
                    )
                    .map(|plan| (plan, SignMode::ChequeClaim))
                    .map_err(|error| error.to_string()),
                    _ => neuron_core::prepare_basic_sudt_cheque_withdrawal(
                        &neuron_core::ChequeWithdrawRequest {
                            node_url: &url,
                            network: network(),
                            sender: &watch,
                            receiver: &other,
                            type_args: &args,
                            fee_rate: 1_000,
                            max_fee_shannons: 100_000_000,
                            max_cells: 10_000,
                        },
                    )
                    .map(|plan| (plan, SignMode::ChequeWithdrawal))
                    .map_err(|error| error.to_string()),
                }
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((plan, mode)) => {
                    let transaction = plan.transaction();
                    cheque_plan.set(format!(
                        "{} · fee {} shannons · {} inputs · {:#x}",
                        match kind {
                            0 => "issue cheque",
                            1 => "claim cheque",
                            _ => "withdraw cheque",
                        },
                        plan.fee_shannons,
                        transaction.inner.inputs.len(),
                        transaction.hash
                    ));
                    reviewed_cheque.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, plan.fee_shannons, &[])
                    ));
                    pending_cheque.replace(Some((plan, mode)));
                }
                Err(error) => cheque_plan.set(format!("Could not plan the cheque: {error}")),
            }
        });
    };

    let send_cheque = move || {
        let watch = address.get();
        let url = node.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Enter the vault file and its password to sign.".to_owned());
            return;
        }
        let Some((plan, mode)) = pending_cheque.get() else {
            status.set("Review the Cheque transaction first.".to_owned());
            return;
        };
        if reviewed_cheque.get()
            != plan_key(
                &watch,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed Cheque transaction no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Signing and submitting the Cheque transaction…".to_owned());
        spawn(async move {
            let joined =
                blocking(move || sign_and_send(&plan, &watch, &vault, &password, &url, mode)).await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    cheque_hash.set(hash.clone());
                    status.set(format!("Cheque transaction {hash} submitted."));
                }
                Err(error) => status.set(format!("Could not send the cheque: {error}")),
            }
        });
    };

    let toggle_theme = move || {
        let next_dark = !dark_mode.get();
        nsh_core::element::set_color_scheme(if next_dark {
            nsh_core::platform::Appearance::Dark
        } else {
            nsh_core::platform::Appearance::Light
        });
        dark_mode.set(next_dark);
    };

    let verify_message = move || match neuron_core::verify_neuron_message(
        &msg_address.get(),
        &msg_text.get(),
        &msg_signature.get(),
    ) {
        Ok(Some(format)) => msg_result.set(format!("Valid signature ({format:?}).")),
        Ok(None) => msg_result.set("Signature does not match this address.".to_owned()),
        Err(error) => msg_result.set(format!("Could not verify: {error}")),
    };

    let sign_message = move || {
        let watch = address.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        let text = msg_text.get();
        if watch.is_empty() || vault.is_empty() || password.is_empty() || text.is_empty() {
            msg_result.set("Enter the vault, password, and message text.".to_owned());
            return;
        }
        let result = match unlock(std::path::Path::new(&vault), &password) {
            Ok(phrase) => neuron_core::sign_neuron_message(
                &phrase,
                Branch::Receiving,
                0,
                network(),
                &watch,
                &text,
            ),
            Err(VaultError::InvalidFormat) => {
                match unlock_neuron_master_key(std::path::Path::new(&vault), &password) {
                    Ok(master) => neuron_core::sign_neuron_message_from_master(
                        &master,
                        Branch::Receiving,
                        0,
                        network(),
                        &watch,
                        &text,
                    ),
                    Err(error) => {
                        msg_result.set(format!("Could not unlock the vault: {error}"));
                        return;
                    }
                }
            }
            Err(error) => {
                msg_result.set(format!("Could not unlock the vault: {error}"));
                return;
            }
        };
        match result {
            Ok(signature) => {
                msg_signature.set(signature.clone());
                msg_address.set(watch);
                msg_result.set(format!("Signed: {signature}"));
            }
            Err(error) => msg_result.set(format!("Could not sign: {error}")),
        }
    };

    let read_fees = move || {
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || neuron_core::fee_quote(&url, network())).await;
            match joined {
                Ok(Ok(quote)) => {
                    fee_baseline.set(quote.baseline_shannons_per_kilo.to_string());
                    fee_minimum.set(quote.node_minimum_shannons_per_kilo.to_string());
                    fee_median.set(
                        quote
                            .recent_median_shannons_per_kilo
                            .map(|rate| rate.to_string())
                            .unwrap_or_else(|| "unavailable".to_owned()),
                    );
                    status.set(format!(
                        "Fee baseline {} shannons/kB at pool block {}.",
                        quote.baseline_shannons_per_kilo, quote.pool_tip
                    ));
                }
                Ok(Err(error)) => status.set(format!("Could not read fee rates: {error}")),
                Err(error) => status.set(format!("Could not read fee rates: {error}")),
            }
        });
    };

    let use_baseline = move || {
        let baseline = fee_baseline.get();
        if baseline != "—" {
            fee_rate.set(baseline);
            status.set("Fee baseline copied into the CKB send form.".to_owned());
        }
    };

    let refresh_sync = move || {
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || neuron_core::node_sync_progress(&url, network())).await;
            match joined {
                Ok(Ok(progress)) => {
                    sync_synced.set(progress.synced);
                    sync_label.set(if progress.synced {
                        format!("Synced {}%", progress.percent)
                    } else {
                        format!(
                            "Syncing {}% · {} behind",
                            progress.percent, progress.blocks_behind
                        )
                    });
                }
                Ok(Err(error)) => {
                    sync_synced.set(false);
                    sync_label.set(format!("Sync error: {error}"));
                }
                Err(error) => {
                    sync_synced.set(false);
                    sync_label.set(format!("Sync error: {error}"));
                }
            }
        });
    };

    let load_account_assets = move || {
        let path = descriptor_path.get();
        let url = node.get();
        busy.set(true);
        status.set("Aggregating assets across the saved account…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
                let descriptor =
                    AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
                let account = descriptor
                    .neuron_account()
                    .map_err(|error| error.to_string())?
                    .ok_or("Only Neuron mnemonic accounts aggregate HD branches")?;
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let report = neuron_core::discover_account(
                    &account,
                    &source,
                    network(),
                    neuron_core::DiscoveryOptions {
                        gap_limit: 20,
                        max_addresses_per_branch: 100,
                    },
                )
                .map_err(|error| error.to_string())?;
                let addresses = report
                    .receiving
                    .used
                    .iter()
                    .chain(&report.change.used)
                    .map(|used| used.address.clone())
                    .collect::<Vec<_>>();
                let inventories = addresses
                    .iter()
                    .map(|address| {
                        source
                            .address_inventory(address, 100)
                            .map_err(|error| error.to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let merged = neuron_core::merge_account_inventories(&inventories)
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((merged, addresses.len()))
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((merged, addresses)) => {
                    account_capacity.set(dump_ckb(merged.live_capacity_shannons));
                    account_token_rows.set(
                        merged
                            .tokens
                            .iter()
                            .map(|token| {
                                format!(
                                    "{} · {} units · {} cells · {}",
                                    match token.kind {
                                        neuron_core::TokenKind::Sudt => "sUDT",
                                        neuron_core::TokenKind::Xudt => "xUDT",
                                    },
                                    group_units(&token.amount),
                                    token.live_cells,
                                    short(&format!("{:?}", token.type_script.args), 18, 8)
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    status.set(format!(
                        "Account assets across {addresses} used addresses (tips {:?}–{:?}, non-atomic).",
                        merged.indexer_tip_min, merged.indexer_tip_max
                    ));
                }
                Err(error) => status.set(format!("Could not aggregate account assets: {error}")),
            }
        });
    };

    let load_acp = move || {
        let watch = address.get();
        let url = node.get();
        if watch.is_empty() {
            status.set("Select an account first.".to_owned());
            return;
        }
        busy.set(true);
        status.set("Reading ACP cells…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let acp_address = neuron_core::acp_address_for_standard(&watch)
                    .map_err(|error| error.to_string())?;
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let inventory = source
                    .address_inventory(&acp_address, 10_000)
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>((acp_address, inventory))
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok((acp_address, inventory)) => {
                    let mut rows = vec![format!(
                        "ACP {} · {} CKB · {} cells",
                        short(&acp_address, 16, 10),
                        dump_ckb(inventory.balance.total_shannons),
                        inventory.balance.live_cells
                    )];
                    for token in &inventory.tokens {
                        rows.push(format!(
                            "  {} · {} units · {} cells",
                            match token.kind {
                                neuron_core::TokenKind::Sudt => "sUDT",
                                neuron_core::TokenKind::Xudt => "xUDT",
                            },
                            group_units(&token.amount),
                            token.live_cells
                        ));
                    }
                    acp_rows.set(rows);
                    status.set("ACP cells read.".to_owned());
                }
                Err(error) => status.set(format!("Could not read ACP cells: {error}")),
            }
        });
    };

    let pq_generate = move || {
        let password = Zeroizing::new(pq_password.get());
        if password.as_str() != pq_confirm.get() {
            status.set("The post-quantum vault passwords do not match.".to_owned());
            return;
        }
        if !password_ok(&password) {
            status.set(
                "Use at least 8 characters with three of: digits, lowercase, uppercase, symbols."
                    .to_owned(),
            );
            return;
        }
        let path = wallet_vault_path();
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            status.set(format!("Could not create the vault directory: {error}"));
            return;
        }
        match neuron_core::PostQuantumKey::generate() {
            Ok(key) => {
                let created =
                    neuron_vault::create_post_quantum_key(&path, &key.secret_bytes(), &password)
                        .map_err(|error| error.to_string());
                match (created, key.descriptor(DescriptorNetwork::Testnet)) {
                    (Ok(()), Ok(descriptor)) => match descriptor.post_quantum_address() {
                        Ok(pq) => {
                            pq_address.set(pq);
                            pq_vault_path.set(path.display().to_string());
                            status.set(format!(
                                    "Post-quantum key created at {}. Back up the vault and its password.",
                                    path.display()
                                ));
                        }
                        Err(error) => status.set(format!("Could not derive PQ address: {error}")),
                    },
                    (Err(error), _) => status.set(format!("Could not create PQ key: {error}")),
                    (_, Err(error)) => {
                        status.set(format!("Could not derive PQ descriptor: {error}"))
                    }
                }
            }
            Err(error) => status.set(format!("Could not generate a PQ key: {error}")),
        }
    };

    let pq_import = move || {
        let password = Zeroizing::new(pq_password.get());
        if password.as_str() != pq_confirm.get() {
            status.set("The post-quantum vault passwords do not match.".to_owned());
            return;
        }
        if !password_ok(&password) {
            status.set(
                "Use at least 8 characters with three of: digits, lowercase, uppercase, symbols."
                    .to_owned(),
            );
            return;
        }
        let mut secret = Zeroizing::new([0u8; 64]);
        if hex_decode_into(&pq_recovery.get(), &mut secret[..]).is_err() {
            status.set("The recovery key must be exactly 128 hex characters.".to_owned());
            return;
        }
        let key = match neuron_core::PostQuantumKey::from_secret_bytes(&secret) {
            Ok(key) => key,
            Err(error) => {
                status.set(format!("Invalid post-quantum key: {error}"));
                return;
            }
        };
        let path = wallet_vault_path();
        if let Some(parent) = path.parent()
            && let Err(error) = std::fs::create_dir_all(parent)
        {
            status.set(format!("Could not create the vault directory: {error}"));
            return;
        }
        match neuron_vault::create_post_quantum_key(&path, &secret, &password) {
            Ok(()) => match key.descriptor(DescriptorNetwork::Testnet) {
                Ok(descriptor) => match descriptor.post_quantum_address() {
                    Ok(pq) => {
                        pq_address.set(pq);
                        pq_vault_path.set(path.display().to_string());
                        status.set(format!("Post-quantum key restored at {}.", path.display()));
                    }
                    Err(error) => status.set(format!("Could not derive PQ address: {error}")),
                },
                Err(error) => status.set(format!("Could not derive PQ descriptor: {error}")),
            },
            Err(error) => status.set(format!("Could not create PQ vault: {error}")),
        }
    };

    let pq_review = move || {
        let sender = pq_address.get();
        let url = node.get();
        let receiver = pq_receiver.get();
        let typed = pq_amount.get();
        let Some(amount_shannons) = parse_ckb(&typed) else {
            pq_plan.set("Enter a CKB amount with at most eight decimals.".to_owned());
            return;
        };
        if sender.is_empty() || receiver.is_empty() || amount_shannons == 0 || busy.get() {
            pq_plan.set("Create a PQ account first, then fill the receiver and amount.".to_owned());
            return;
        }
        busy.set(true);
        let review_prefix = review_context(&sender, net_kind.get(), &url);
        pq_plan.set("Building the unsigned post-quantum transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let excluded = neuron_journal::CellProtection::open_local()
                    .and_then(|protection| protection.excluded_outpoints("testnet"))
                    .map_err(|error| error.to_string())?;
                neuron_core::prepare_post_quantum_transfer_excluding(
                    &TransferRequest {
                        node_url: &url,
                        network: network(),
                        sender: &sender,
                        receiver: &receiver,
                        amount_shannons,
                        fee_rate: 1_000,
                        max_fee_shannons: 100_000_000,
                    },
                    &excluded,
                )
                .map_err(|error| error.to_string())
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(prepared) => {
                    let transaction = prepared.transaction();
                    let fee = prepared.fee_shannons;
                    reviewed_pq.set(format!(
                        "{review_prefix}|{}",
                        review_details(&transaction, fee, &[])
                    ));
                    pending_pq.replace(Some(prepared));
                    pq_plan.set(format!(
                        "amount {} CKB · fee {} shannons · {} inputs · {:#x}",
                        dump_ckb(amount_shannons),
                        fee,
                        transaction.inner.inputs.len(),
                        transaction.hash
                    ));
                }
                Err(error) => pq_plan.set(format!("Could not plan the PQ transfer: {error}")),
            }
        });
    };

    let pq_send = move || {
        let sender = pq_address.get();
        let url = node.get();
        let vault = pq_vault_path.get();
        let password = Zeroizing::new(pq_password.get());
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Create or restore a post-quantum key first.".to_owned());
            return;
        }
        let Some(plan) = pending_pq.get() else {
            status.set("Review the PQ transfer before signing it.".to_owned());
            return;
        };
        if reviewed_pq.get()
            != plan_key(
                &sender,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed post-quantum transfer no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Signing and submitting the post-quantum transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let secret =
                    neuron_vault::unlock_post_quantum_key(std::path::Path::new(&vault), &password)
                        .map_err(|error| error.to_string())?;
                let key = neuron_core::PostQuantumKey::from_secret_bytes(&secret)
                    .map_err(|error| error.to_string())?;
                let signed =
                    neuron_core::sign_prepared_post_quantum_transfer(plan, &key, &sender, &url)
                        .map_err(|error| error.to_string())?;
                submit_signed(signed.transaction, &url)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    pq_hash.set(hash.clone());
                    status.set(format!("Post-quantum transfer {hash} submitted."));
                }
                Err(error) => status.set(format!("Could not send the PQ transfer: {error}")),
            }
        });
    };

    let check_backup_action = move || {
        let vault = backup_vault.get();
        let password = Zeroizing::new(backup_password.get());
        let expected = address.get();
        match check_backup(&vault, &password, &expected) {
            Ok(text) => backup_result.set(text),
            Err(error) => backup_result.set(format!("Could not check the backup: {error}")),
        }
    };

    let load_account_history = move || {
        let path = descriptor_path.get();
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || {
                let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
                let descriptor =
                    AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
                let account = descriptor
                    .neuron_account()
                    .map_err(|error| error.to_string())?
                    .ok_or("Only Neuron mnemonic accounts merge account history")?;
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let report = neuron_core::discover_account(
                    &account,
                    &source,
                    network(),
                    neuron_core::DiscoveryOptions {
                        gap_limit: 20,
                        max_addresses_per_branch: 100,
                    },
                )
                .map_err(|error| error.to_string())?;
                let histories = report
                    .receiving
                    .used
                    .iter()
                    .chain(&report.change.used)
                    .map(|used| {
                        source
                            .address_history(&used.address, 100)
                            .map_err(|error| error.to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let merged = neuron_core::merge_account_history(&histories, 100)
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(merged)
            })
            .await;
            match joined {
                Ok(Ok(merged)) => {
                    account_history_rows.set(
                        merged
                            .entries
                            .iter()
                            .map(|entry| {
                                format!(
                                    "{} · block {} · {} account in · {} account out",
                                    short(&format!("{:#x}", entry.tx_hash), 18, 8),
                                    entry.block_number,
                                    entry.input_indices.len(),
                                    entry.output_indices.len()
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    status.set(format!(
                        "{} account transactions across {} addresses (tips {:?}–{:?}).",
                        merged.entries.len(),
                        merged.queried_addresses,
                        merged.oldest_indexer_tip,
                        merged.newest_indexer_tip
                    ));
                }
                Ok(Err(error)) => status.set(format!("Could not merge history: {error}")),
                Err(error) => status.set(format!("Could not merge history: {error}")),
            }
        });
    };

    let load_account_dao = move || {
        let path = descriptor_path.get();
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || {
                let json = std::fs::read_to_string(&path).map_err(|error| error.to_string())?;
                let descriptor =
                    AccountDescriptor::from_json(&json).map_err(|error| error.to_string())?;
                let account = descriptor
                    .neuron_account()
                    .map_err(|error| error.to_string())?
                    .ok_or("Only Neuron mnemonic accounts merge account DAO")?;
                let source = IndexerAddressSource::connect(&url, network(), 10)
                    .map_err(|error| error.to_string())?;
                let report = neuron_core::discover_account(
                    &account,
                    &source,
                    network(),
                    neuron_core::DiscoveryOptions {
                        gap_limit: 20,
                        max_addresses_per_branch: 100,
                    },
                )
                .map_err(|error| error.to_string())?;
                let positions = report
                    .receiving
                    .used
                    .iter()
                    .chain(&report.change.used)
                    .map(|used| {
                        source
                            .dao_positions(&used.address, 100)
                            .map(|positions| (used.address.clone(), positions))
                            .map_err(|error| error.to_string())
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                let merged = neuron_core::merge_account_dao(&positions, 100)
                    .map_err(|error| error.to_string())?;
                Ok::<_, String>(merged)
            })
            .await;
            match joined {
                Ok(Ok(merged)) => {
                    account_dao_rows.set(
                        merged
                            .positions
                            .iter()
                            .map(|entry| {
                                format!(
                                    "{:?} · {} CKB · {} · block {}",
                                    entry.position.phase,
                                    dump_ckb(entry.position.capacity_shannons),
                                    short(&entry.address, 12, 6),
                                    entry.position.block_number
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
                    status.set(format!(
                        "{} account DAO positions · {} CKB nominal (tips {:?}–{:?}).",
                        merged.positions.len(),
                        dump_ckb(merged.nominal_capacity_shannons),
                        merged.oldest_indexer_tip,
                        merged.newest_indexer_tip
                    ));
                }
                Ok(Err(error)) => status.set(format!("Could not merge DAO positions: {error}")),
                Err(error) => status.set(format!("Could not merge DAO positions: {error}")),
            }
        });
    };

    let plain_pkg_plan = move || {
        let watch = address.get();
        let url = node.get();
        let to = receiver.get();
        let path = plain_pkg_path.get();
        let Some(amount_shannons) = parse_ckb(&amount.get()) else {
            plain_pkg_text.set("Enter a CKB amount.".to_owned());
            return;
        };
        if watch.is_empty() || to.is_empty() || path.is_empty() || busy.get() {
            plain_pkg_text.set("Fill in the receiver, amount, and output path.".to_owned());
            return;
        }
        let selected = selected_cells.get();
        let rate = fee_rate.get().parse::<u64>().unwrap_or(1_000);
        busy.set(true);
        spawn(async move {
            let joined = blocking(move || {
                plan_plain_package(&url, &watch, &to, amount_shannons, rate, &selected, &path)
            })
            .await;
            busy.set(false);
            match joined {
                Ok(Ok(review)) => plain_pkg_text.set(review),
                Ok(Err(error)) => plain_pkg_text.set(format!("Could not plan: {error}")),
                Err(error) => plain_pkg_text.set(format!("Could not plan: {error}")),
            }
        });
    };

    let plain_pkg_verify = move || {
        let path = plain_pkg_path.get();
        match verify_plain_package(&path) {
            Ok(text) => plain_pkg_text.set(text),
            Err(error) => plain_pkg_text.set(format!("Could not verify: {error}")),
        }
    };

    let plain_pkg_sign = move || {
        let unsigned = plain_pkg_path.get();
        let output = plain_signed_path.get();
        match sign_plain_package(&unsigned, &vault_path.get(), &vault_password.get(), &output) {
            Ok(text) => plain_pkg_text.set(text),
            Err(error) => plain_pkg_text.set(format!("Could not sign: {error}")),
        }
    };

    let plain_pkg_submit = move || {
        let path = plain_signed_path.get();
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || submit_plain_package(&path, &url)).await;
            match joined {
                Ok(Ok(hash)) => plain_pkg_text.set(format!("submitted {hash}")),
                Ok(Err(error)) => plain_pkg_text.set(format!("Could not submit: {error}")),
                Err(error) => plain_pkg_text.set(format!("Could not submit: {error}")),
            }
        });
    };

    let token_pkg_plan = move || {
        let watch = address.get();
        let url = node.get();
        let path = token_pkg_path.get();
        let Ok(amount) = token_amount.get().trim().parse::<u128>() else {
            token_pkg_text.set("Token units must be an unsigned integer.".to_owned());
            return;
        };
        if watch.is_empty() || token_receiver.get().is_empty() || path.is_empty() || busy.get() {
            token_pkg_text.set("Fill in the receiver, units, and output path.".to_owned());
            return;
        }
        let standard = token_standard.get();
        let args = token_args.get();
        let to = token_receiver.get();
        busy.set(true);
        spawn(async move {
            let joined = blocking(move || {
                plan_token_package(&url, standard, &args, &watch, &to, amount, 1_000, &path)
            })
            .await;
            busy.set(false);
            match joined {
                Ok(Ok(review)) => token_pkg_text.set(review),
                Ok(Err(error)) => token_pkg_text.set(format!("Could not plan: {error}")),
                Err(error) => token_pkg_text.set(format!("Could not plan: {error}")),
            }
        });
    };

    let token_pkg_verify = move || {
        let path = token_pkg_path.get();
        match verify_token_package(&path) {
            Ok(text) => token_pkg_text.set(text),
            Err(error) => token_pkg_text.set(format!("Could not verify: {error}")),
        }
    };

    let token_pkg_sign = move || {
        let unsigned = token_pkg_path.get();
        let output = token_signed_path.get();
        match sign_token_package(&unsigned, &vault_path.get(), &vault_password.get(), &output) {
            Ok(text) => token_pkg_text.set(text),
            Err(error) => token_pkg_text.set(format!("Could not sign: {error}")),
        }
    };

    let token_pkg_submit = move || {
        let path = token_signed_path.get();
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || submit_token_package(&path, &url)).await;
            match joined {
                Ok(Ok(hash)) => token_pkg_text.set(format!("submitted {hash}")),
                Ok(Err(error)) => token_pkg_text.set(format!("Could not submit: {error}")),
                Err(error) => token_pkg_text.set(format!("Could not submit: {error}")),
            }
        });
    };

    let pq_pkg_plan = move || {
        let watch = pq_address.get();
        let url = node.get();
        let path = pq_pkg_path.get();
        let Some(amount_shannons) = parse_ckb(&pq_amount.get()) else {
            pq_pkg_text.set("Enter a CKB amount.".to_owned());
            return;
        };
        if watch.is_empty() || pq_receiver.get().is_empty() || path.is_empty() || busy.get() {
            pq_pkg_text
                .set("Create a PQ account, then fill the receiver and output path.".to_owned());
            return;
        }
        let to = pq_receiver.get();
        busy.set(true);
        spawn(async move {
            let joined =
                blocking(move || plan_pq_package(&url, &watch, &to, amount_shannons, 1_000, &path))
                    .await;
            busy.set(false);
            match joined {
                Ok(Ok(review)) => pq_pkg_text.set(review),
                Ok(Err(error)) => pq_pkg_text.set(format!("Could not plan: {error}")),
                Err(error) => pq_pkg_text.set(format!("Could not plan: {error}")),
            }
        });
    };

    let pq_pkg_verify = move || {
        let path = pq_pkg_path.get();
        match verify_pq_package(&path) {
            Ok(text) => pq_pkg_text.set(text),
            Err(error) => pq_pkg_text.set(format!("Could not verify: {error}")),
        }
    };

    let pq_pkg_sign = move || {
        let unsigned = pq_pkg_path.get();
        let output = pq_signed_path.get();
        match sign_pq_package(&unsigned, &pq_vault_path.get(), &pq_password.get(), &output) {
            Ok(text) => pq_pkg_text.set(text),
            Err(error) => pq_pkg_text.set(format!("Could not sign: {error}")),
        }
    };

    let pq_pkg_submit = move || {
        let path = pq_signed_path.get();
        let url = node.get();
        spawn(async move {
            let joined = blocking(move || submit_pq_package(&path, &url)).await;
            match joined {
                Ok(Ok(hash)) => pq_pkg_text.set(format!("submitted {hash}")),
                Ok(Err(error)) => pq_pkg_text.set(format!("Could not submit: {error}")),
                Err(error) => pq_pkg_text.set(format!("Could not submit: {error}")),
            }
        });
    };

    let forget_account = move || {
        let path = descriptor_path.get();
        let mut paths = descriptors.get();
        paths.retain(|candidate| candidate != &path);
        descriptors.set(paths.clone());
        if let Some(next) = paths.first().cloned() {
            match descriptor_address(&next) {
                Ok(new_address) => {
                    descriptor_path.set(next);
                    address.set(new_address);
                    descriptor_index.set(0);
                    persist_accounts();
                    status.set("Saved account forgotten.".to_owned());
                }
                Err(error) => status.set(format!("Could not read the next descriptor: {error}")),
            }
        } else {
            address.set(String::new());
            descriptor_path.set(String::new());
            descriptor_index.set(0);
            persist_accounts();
            status.set("Saved account forgotten; no accounts left.".to_owned());
        }
    };

    let reset_node = move || {
        node.set("https://testnet.ckb.dev".to_owned());
        let settings = SavedSettings {
            node: Some(node.get()),
            descriptor: Some(descriptor_path.get()),
            descriptors: descriptors.get(),
            descriptor_index: descriptor_index.get(),
            names: wallet_names.get(),
            tokens: token_metas.get(),
            keep_awake: keep_awake.get(),
            language: language.get(),
        };
        let _ = save_settings(&settings);
        status.set("Node URL reset to the testnet default.".to_owned());
    };

    let plan_dao_deposit = move || {
        let watch = address.get();
        let url = node.get();
        let Some(amount_shannons) = parse_ckb(&dao_amount.get()) else {
            dao_plan.set("Enter a deposit amount in CKB.".to_owned());
            return;
        };
        if watch.is_empty() || amount_shannons == 0 || busy.get() {
            dao_plan.set("Select an account and enter an amount.".to_owned());
            return;
        }
        busy.set(true);
        let review_prefix = review_context(&watch, net_kind.get(), &url);
        dao_plan.set("Building the DAO deposit…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                neuron_core::prepare_dao_deposit(&neuron_core::DaoDepositRequest {
                    node_url: &url,
                    network: network(),
                    sender: &watch,
                    amount_shannons,
                    fee_rate: 1_000,
                    max_fee_shannons: 100_000_000,
                })
                .map_err(|error| error.to_string())
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(prepared) => {
                    dao_plan.set(format!(
                        "deposit {} CKB · fee {} shannons",
                        dump_ckb(amount_shannons),
                        prepared.fee_shannons
                    ));
                    reviewed_dao.set(format!(
                        "{review_prefix}|{}",
                        review_details(&prepared.transaction(), prepared.fee_shannons, &[])
                    ));
                    pending_dao.replace(Some(prepared));
                }
                Err(error) => dao_plan.set(format!("Could not plan the deposit: {error}")),
            }
        });
    };

    let send_dao_deposit = move || {
        let watch = address.get();
        let url = node.get();
        let vault = vault_path.get();
        let password = Zeroizing::new(vault_password.get());
        if vault.is_empty() || password.is_empty() || busy.get() {
            status.set("Enter the vault file and its password to sign.".to_owned());
            return;
        }
        let Some(plan) = pending_dao.with(|slot| slot.take()) else {
            status.set("Plan the deposit first.".to_owned());
            return;
        };
        if reviewed_dao.get()
            != plan_key(
                &watch,
                net_kind.get(),
                &url,
                &plan.transaction(),
                plan.fee_shannons,
                &[],
            )
        {
            status.set(
                "The reviewed DAO deposit no longer matches this account, network, or node; review it again."
                    .to_owned(),
            );
            return;
        }
        busy.set(true);
        status.set("Signing and submitting the DAO deposit…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let signed = match unlock(std::path::Path::new(&vault), &password) {
                    Ok(phrase) => neuron_core::sign_prepared_dao_deposit(
                        plan,
                        &phrase,
                        Branch::Receiving,
                        0,
                        network(),
                        &watch,
                        &url,
                    ),
                    Err(VaultError::InvalidFormat) => {
                        let master =
                            unlock_neuron_master_key(std::path::Path::new(&vault), &password)
                                .map_err(|error| error.to_string())?;
                        neuron_core::sign_prepared_dao_deposit_from_master(
                            plan,
                            &master,
                            Branch::Receiving,
                            0,
                            network(),
                            &watch,
                            &url,
                        )
                    }
                    Err(error) => return Err(error.to_string()),
                }
                .map_err(|error| error.to_string())?;
                submit_signed(signed.transaction, &url)
            })
            .await;
            let result = match joined {
                Ok(inner) => inner,
                Err(error) => Err(error.to_string()),
            };
            busy.set(false);
            match result {
                Ok(hash) => {
                    dao_hash.set(hash.clone());
                    status.set(format!("DAO deposit {hash} submitted."));
                }
                Err(error) => status.set(format!("Could not deposit: {error}")),
            }
        });
    };

    let select_network = move |kind: usize| {
        set_network(if kind == 1 {
            ckb_sdk::types::NetworkType::Mainnet
        } else {
            ckb_sdk::types::NetworkType::Testnet
        });
        net_kind.set(kind);
        node.set(if kind == 1 {
            "https://mainnet.ckb.dev".to_owned()
        } else {
            "https://testnet.ckb.dev".to_owned()
        });
        let path = descriptor_path.get();
        if !path.is_empty() {
            match descriptor_address(&path) {
                Ok(new_address) => address.set(new_address),
                Err(error) => status.set(format!("Could not derive the address: {error}")),
            }
        }
        clear_signal(&plan);
        clear_signal(&total);
        clear_signal(&plain);
        clear_signal(&live_cells);
        clear_signal(&tokens);
        clear_signal(&dao_available);
        clear_signal(&dao_locked);
        invalidate_on_network();
        status.set("Network switched; reads reload for the new network.".to_owned());
    };

    let toggle_keep_awake = move || {
        let enable = !keep_awake.get();
        keep_awake.set(enable);
        if enable {
            match std::process::Command::new("caffeinate")
                .args(["-d", "-i"])
                .spawn()
            {
                Ok(child) => {
                    awake_process.replace(Some(child));
                    status.set("Screen-awake assertion on while this preview runs.".to_owned());
                }
                Err(error) => status.set(format!("Could not keep the screen awake: {error}")),
            }
        } else {
            if let Some(mut child) = awake_process.with(|slot| slot.take()) {
                let _ = child.kill();
            }
            status.set("Screen-awake assertion off.".to_owned());
        }
        let _ = save_settings(&SavedSettings {
            node: Some(node.get()),
            descriptor: Some(descriptor_path.get()),
            descriptors: descriptors.get(),
            descriptor_index: descriptor_index.get(),
            names: wallet_names.get(),
            tokens: token_metas.get(),
            keep_awake: keep_awake.get(),
            language: language.get(),
        });
    };

    let rename_wallet = move || {
        let name = rename_input.get().trim().to_owned();
        if name.is_empty() || name.len() > 20 {
            status.set("Choose a wallet name of at most 20 characters.".to_owned());
            return;
        }
        let current = descriptor_path.get();
        if current.is_empty() {
            status.set("Select a wallet first.".to_owned());
            return;
        }
        let mut names = wallet_names.get();
        names.retain(|(path, _)| path != &current);
        names.push((current.clone(), name.clone()));
        wallet_names.set(names.clone());
        rename_input.set(String::new());
        let _ = save_settings(&SavedSettings {
            node: Some(node.get()),
            descriptor: Some(current),
            descriptors: descriptors.get(),
            descriptor_index: descriptor_index.get(),
            names,
            tokens: token_metas.get(),
            keep_awake: keep_awake.get(),
            language: language.get(),
        });
        status.set(format!("Wallet renamed to {name}."));
    };

    let add_token_meta = move || {
        let args = token_args_input
            .get()
            .trim()
            .trim_start_matches("0x")
            .to_ascii_lowercase();
        let symbol = token_symbol_input.get().trim().to_owned();
        let Ok(decimals) = token_decimals_input.get().trim().parse::<u8>() else {
            status.set("Token decimals must be a whole number from 0 to 38.".to_owned());
            return;
        };
        if args.is_empty() || symbol.is_empty() || decimals > 38 {
            status.set("Enter the type args, a symbol, and decimals 0–38.".to_owned());
            return;
        }
        let mut metas = token_metas.get();
        metas.retain(|meta| meta.type_args != args);
        metas.push(TokenMeta {
            type_args: args,
            symbol: symbol.clone(),
            decimals,
        });
        token_metas.set(metas.clone());
        token_args_input.set(String::new());
        token_symbol_input.set(String::new());
        token_decimals_input.set(String::new());
        let _ = save_settings(&SavedSettings {
            node: Some(node.get()),
            descriptor: Some(descriptor_path.get()),
            descriptors: descriptors.get(),
            descriptor_index: descriptor_index.get(),
            names: wallet_names.get(),
            tokens: metas,
            keep_awake: keep_awake.get(),
            language: language.get(),
        });
        status.set(format!("Saved token metadata for {symbol}."));
    };

    let manage_accounts = move || page.set(ACCOUNTS_PAGE);

    let refresh_all = move || {
        refresh_sync();
        refresh_wallet();
    };
    refresh_sync();
    // Reads for a newly selected address (startup, account switch, a fresh
    // wallet) start on their own; only `address` is tracked so the effect does
    // not re-run on the status and busy writes the refresh makes.
    {
        let sync = refresh_sync;
        effect(move || {
            let watch = address.get();
            let _node = node.get();
            untracked(|| {
                sync();
                if !watch.is_empty() {
                    refresh_wallet();
                }
            });
        });
    }
    let tokens_load = load_assets.clone();
    let assets_load = load_assets.clone();
    let refresh_for_header = refresh_all;
    view()
        .flex_1()
        .flex_row()
        .bg(move || theme().background)
        .child(sidebar(
            page,
            address,
            descriptor_path,
            descriptors,
            experimental_open,
            net_kind,
            wallet_names,
            language,
        ))
        .child(
            view()
                .flex_1()
                .flex_col()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .h(px(52.0))
                        .px(px(20.0))
                        .border_b_1()
                        .border_color(move || theme().border)
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .items_center()
                                .child(when(
                                    move || !in_nav(page.get()),
                                    move || secondary_button("Back", move || page.set(0)),
                                ))
                                .child(
                                    text(move || {
                                        tr(&language.get(), page_title(page.get())).to_owned()
                                    })
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(move || theme().foreground),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text(move || {
                                        let host = node
                                            .get()
                                            .split("//")
                                            .nth(1)
                                            .unwrap_or_default()
                                            .split('/')
                                            .next()
                                            .unwrap_or_default()
                                            .to_owned();
                                        format!(
                                            "{} {}",
                                            if net_kind.get() == 1 {
                                                "Mainnet"
                                            } else {
                                                "Testnet"
                                            },
                                            host
                                        )
                                    })
                                    .text_size(px(13.0))
                                    .text_color(move || theme().foreground),
                                )
                                .child(
                                    view()
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(999.0))
                                        .bg(move || {
                                            if sync_synced.get() {
                                                theme().primary.opacity(0.14)
                                            } else {
                                                theme().destructive.opacity(0.14)
                                            }
                                        })
                                        .child(
                                            text(move || sync_label.get())
                                                .text_size(px(12.0))
                                                .text_color(move || {
                                                    if sync_synced.get() {
                                                        theme().primary
                                                    } else {
                                                        theme().destructive
                                                    }
                                                }),
                                        ),
                                )
                                .child(mono(move || short(&address.get(), 10, 6)))
                                .child(
                                    button()
                                        .items_center()
                                        .justify_center()
                                        .px(px(12.0))
                                        .py(px(6.0))
                                        .rounded(move || theme().radius)
                                        .bg(move || theme().card)
                                        .border_1()
                                        .border_color(move || theme().border)
                                        .disabled(move || refreshing.get())
                                        .on_press(refresh_for_header)
                                        .child(
                                            text(move || {
                                                let key = if refreshing.get() {
                                                    "Refreshing…"
                                                } else {
                                                    "Refresh"
                                                };
                                                tr(&language.get(), key).to_owned()
                                            })
                                            .text_size(px(13.0))
                                            .text_color(move || {
                                                if refreshing.get() {
                                                    theme().muted_foreground
                                                } else {
                                                    theme().foreground
                                                }
                                            }),
                                        ),
                                ),
                        ),
                )
                .child(
                    view()
                        .px(px(20.0))
                        .py(px(8.0))
                        .child(muted(move || status.get())),
                )
                .child(
                    scroll().flex_1().child(
                        view()
                            .p(px(20.0))
                            .gap(px(12.0))
                            .child(when(
                                move || page.get() == 0,
                                move || {
                                    overview(
                                        address,
                                        total,
                                        dao_locked,
                                        history,
                                        hide_balance,
                                        receive_open,
                                        refresh_balance,
                                        move || page.set(SEND_PAGE),
                                        move || page.set(2),
                                        move || page.set(1),
                                        next_receive_address,
                                        wallet_names,
                                        address_full,
                                        language,
                                        refreshing,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == 6,
                                move || {
                                    send_page(
                                        receiver,
                                        amount,
                                        fee_rate,
                                        plan,
                                        vault_path,
                                        vault_password,
                                        signed_hash,
                                        token_standard,
                                        token_args,
                                        token_receiver,
                                        token_amount,
                                        token_plan,
                                        token_hash,
                                        total,
                                        description,
                                        review_send,
                                        review_send_all,
                                        sign_send,
                                        review_token,
                                        send_token,
                                        advanced_open,
                                        invalidate_send,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == TOKENS_PAGE,
                                move || {
                                    let load = tokens_load.clone();
                                    tokens_page(token_rows, token_metas, load)
                                },
                            ))
                            .child(when(
                                move || page.get() == 4,
                                move || {
                                    let load = assets_load.clone();
                                    let protect = protect_action.clone();
                                    let select = select_action.clone();
                                    let plan_acp = plan_acp;
                                    let send_acp = send_acp;
                                    let plan_cheque = plan_cheque;
                                    let send_cheque = send_cheque;
                                    assets_page(
                                        token_rows,
                                        cell_rows,
                                        selected_count,
                                        load,
                                        protect,
                                        select,
                                        acp_amount,
                                        acp_plan,
                                        acp_hash,
                                        cheque_sender,
                                        cheque_receiver,
                                        cheque_args,
                                        cheque_amount,
                                        cheque_plan,
                                        cheque_hash,
                                        vault_path,
                                        vault_password,
                                        plan_acp,
                                        send_acp,
                                        plan_cheque,
                                        send_cheque,
                                        account_capacity,
                                        account_token_rows,
                                        acp_rows,
                                        load_account_assets,
                                        load_acp,
                                        move || page.set(TOKENS_PAGE),
                                        token_metas,
                                        invalidate_send,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == 2,
                                move || {
                                    dao_page(
                                        dao_deposit_rows,
                                        dao_withdraw_rows,
                                        account_dao_rows,
                                        dao_tab,
                                        dao_available,
                                        dao_locked,
                                        dao_amount,
                                        dao_plan,
                                        dao_hash,
                                        vault_path,
                                        vault_password,
                                        load_dao,
                                        load_account_dao,
                                        plan_dao_deposit,
                                        send_dao_deposit,
                                        invalidate_send,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == 1,
                                move || {
                                    history_page(
                                        history,
                                        history_selected,
                                        history_page_no,
                                        history_filter,
                                        history_query,
                                        account_history_rows,
                                        journal_rows,
                                        load_journal,
                                        refresh_journal,
                                        load_account_history,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == 3,
                                move || {
                                    settings_page(
                                        node,
                                        descriptor_path,
                                        descriptors,
                                        address,
                                        wallet_names,
                                        start_wizard,
                                        save_settings_action,
                                        manage_accounts,
                                        open_import,
                                        select_account,
                                        dark_mode,
                                        fee_baseline,
                                        fee_minimum,
                                        fee_median,
                                        toggle_theme,
                                        read_fees,
                                        use_baseline,
                                        move || page.set(MESSAGES_PAGE),
                                        move || page.set(PQ_PAGE),
                                        move || page.set(OFFLINE_PAGE),
                                        backup_vault,
                                        backup_password,
                                        backup_result,
                                        check_backup_action,
                                        add_menu_open,
                                        add_network_open,
                                        net_kind,
                                        select_network,
                                        refresh_journal,
                                        node,
                                        reset_node,
                                        keep_awake,
                                        toggle_keep_awake,
                                        language,
                                        rename_input,
                                        rename_wallet,
                                        token_metas,
                                        token_args_input,
                                        token_symbol_input,
                                        token_decimals_input,
                                        add_token_meta,
                                        status,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == ACCOUNTS_PAGE,
                                move || {
                                    let load = load_descriptor;
                                    let scan = scan_account;
                                    let switch = select_account;
                                    accounts_page(
                                        descriptor_path,
                                        load_path,
                                        descriptors,
                                        wallet_names,
                                        account_rows,
                                        next_receive,
                                        load,
                                        scan,
                                        switch,
                                        forget_account,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == OFFLINE_PAGE,
                                move || {
                                    offline_page(OfflineActions {
                                        plain_path: plain_pkg_path,
                                        plain_signed: plain_signed_path,
                                        plain_text: plain_pkg_text,
                                        token_path: token_pkg_path,
                                        token_signed: token_signed_path,
                                        token_text: token_pkg_text,
                                        pq_path: pq_pkg_path,
                                        pq_signed: pq_signed_path,
                                        pq_text: pq_pkg_text,
                                        plain_plan: std::rc::Rc::new(plain_pkg_plan),
                                        plain_verify: std::rc::Rc::new(plain_pkg_verify),
                                        plain_sign: std::rc::Rc::new(plain_pkg_sign),
                                        plain_submit: std::rc::Rc::new(plain_pkg_submit),
                                        token_plan: std::rc::Rc::new(token_pkg_plan),
                                        token_verify: std::rc::Rc::new(token_pkg_verify),
                                        token_sign: std::rc::Rc::new(token_pkg_sign),
                                        token_submit: std::rc::Rc::new(token_pkg_submit),
                                        pq_plan: std::rc::Rc::new(pq_pkg_plan),
                                        pq_verify: std::rc::Rc::new(pq_pkg_verify),
                                        pq_sign: std::rc::Rc::new(pq_pkg_sign),
                                        pq_submit: std::rc::Rc::new(pq_pkg_submit),
                                    })
                                },
                            ))
                            .child(when(
                                move || page.get() == PQ_PAGE,
                                move || {
                                    let generate = pq_generate;
                                    let import = pq_import;
                                    let review = pq_review;
                                    let send = pq_send;
                                    pq_page(
                                        pq_vault_path,
                                        pq_password,
                                        pq_confirm,
                                        pq_recovery,
                                        pq_address,
                                        pq_receiver,
                                        pq_amount,
                                        pq_plan,
                                        pq_hash,
                                        generate,
                                        import,
                                        review,
                                        send,
                                        invalidate_send,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == MESSAGES_PAGE,
                                move || {
                                    let verify = verify_message;
                                    let sign = sign_message;
                                    messages_page(
                                        msg_address,
                                        msg_text,
                                        msg_signature,
                                        msg_result,
                                        vault_path,
                                        vault_password,
                                        verify,
                                        sign,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == IMPORT_PAGE,
                                move || {
                                    let import = import_wallet;
                                    import_page(
                                        import_mode,
                                        import_phrase,
                                        import_keystore,
                                        import_source_password,
                                        import_new_password,
                                        import_confirm,
                                        import,
                                    )
                                },
                            ))
                            .child(when(
                                move || page.get() == WIZARD_PAGE,
                                move || {
                                    wallet_wizard(
                                        wizard_step,
                                        seed_words,
                                        seed_blanks,
                                        word_a,
                                        word_b,
                                        word_c,
                                        wallet_name,
                                        wallet_password,
                                        wallet_confirm,
                                        generate_seed_words,
                                        verify_seed,
                                        finish_wizard,
                                    )
                                },
                            )),
                    ),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
/// A QR code for `value`, drawn module by module on a canvas.
fn qr_code(value: String) -> View {
    view().w(px(144.0)).h(px(144.0)).child(
        canvas(move || {
            let mut painter = Painter::new().fill_color(color(theme().foreground));
            let Ok(code) = qrcode::QrCode::new(value.as_bytes()) else {
                return painter;
            };
            let width = code.width();
            let colors = code.to_colors();
            let scale = 144.0 / width as f32;
            for y in 0..width {
                for x in 0..width {
                    if colors[y * width + x] == qrcode::types::Color::Dark {
                        let rect = nsh_core::Bounds::new(
                            point(px(x as f32 * scale), px(y as f32 * scale)),
                            size(px(scale), px(scale)),
                        );
                        painter = painter.begin_path().rect(rect).fill();
                    }
                }
            }
            painter
        })
        .size_full(),
    )
}

/// An outline eye drawn with the canvas API (an emoji rendered in colour and
/// did not match the rest of the chrome).
fn eye_icon(hidden: Signal<bool>) -> View {
    view().w(px(18.0)).h(px(18.0)).child(
        canvas(move || {
            let hide = hidden.get();
            let tint = color(theme().muted_foreground);
            let p = Painter::new()
                .stroke_color(tint)
                .fill_color(tint)
                .line_width(1.4);
            let p = p
                .begin_path()
                .move_to(2.0, 9.0)
                .quadratic_curve_to(
                    nsh_core::Point::<nsh_core::element::CanvasArg>::new(9.0.into(), 2.5.into()),
                    nsh_core::Point::<nsh_core::element::CanvasArg>::new(16.0.into(), 9.0.into()),
                )
                .quadratic_curve_to(
                    nsh_core::Point::<nsh_core::element::CanvasArg>::new(9.0.into(), 15.5.into()),
                    nsh_core::Point::<nsh_core::element::CanvasArg>::new(2.0.into(), 9.0.into()),
                )
                .close_path()
                .stroke();
            if hide {
                p.begin_path()
                    .move_to(3.0, 3.0)
                    .line_to(15.0, 15.0)
                    .stroke()
            } else {
                p.begin_path()
                    .arc(9.0, 9.0, 2.2, 0.0, std::f32::consts::TAU)
                    .fill()
            }
        })
        .size_full(),
    )
}

#[allow(clippy::too_many_arguments)]
fn overview(
    address: Signal<String>,
    total: Signal<String>,
    locked: Signal<String>,
    history: Signal<Vec<TxRow>>,
    hide_balance: Signal<bool>,
    receive_open: Signal<bool>,
    refresh: impl Fn() + 'static,
    open_send: impl Fn() + 'static,
    open_dao: impl Fn() + 'static,
    open_history: impl Fn() + 'static,
    next_receive_address: Signal<String>,
    _wallet_names: Signal<Vec<(String, String)>>,
    address_full: Signal<bool>,
    language: Signal<String>,
    refreshing: Signal<bool>,
) -> View {
    let activities = move || {
        let rows = history.get();
        if rows.is_empty() {
            return view()
                .child(muted(localized(language, "No Recent Activities")))
                .into_element();
        }
        view()
            .gap(px(2.0))
            .children(rows.iter().take(8).map(|row| {
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .py(px(5.0))
                    .border_b_1()
                    .border_color(move || theme().border)
                    .child(
                        view()
                            .w(px(150.0))
                            .child(mono(format_timestamp(row.timestamp_ms))),
                    )
                    .child(view().w(px(120.0)).child(mono(row.kind())))
                    .child(view().flex_1().child(mono("CKB")))
                    .child(view().w(px(110.0)).child(mono("Committed")))
                    .child(mono(short(&row.hash, 12, 6)))
                    .into_element()
            }))
            .into_element()
    };
    view()
        .gap(px(12.0))
        .child(
            view()
                .gap(px(10.0))
                .p(px(18.0))
                .rounded(move || theme().radius)
                .bg(move || theme().card)
                .child(
                    view()
                        .flex_row()
                        .justify_between()
                        .items_start()
                        .child(
                            view()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .items_center()
                                        .child(
                                            text(localized(language, "Balance"))
                                                .text_size(px(15.0))
                                                .text_color(move || theme().muted_foreground),
                                        )
                                        .child(
                                            button()
                                                .items_center()
                                                .justify_center()
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .rounded(px(999.0))
                                                .bg(move || {
                                                    if hide_balance.get() {
                                                        theme().secondary
                                                    } else {
                                                        theme().card
                                                    }
                                                })
                                                .border_1()
                                                .border_color(move || {
                                                    if hide_balance.get() {
                                                        theme().muted_foreground
                                                    } else {
                                                        theme().border
                                                    }
                                                })
                                                .on_press(move || {
                                                    hide_balance.set(!hide_balance.get())
                                                })
                                                .child(eye_icon(hide_balance)),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .gap(px(6.0))
                                        .items_end()
                                        .child(
                                            text(move || {
                                                if hide_balance.get() {
                                                    "••••".to_owned()
                                                } else {
                                                    total.get()
                                                }
                                            })
                                            .text_size(px(40.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(move || theme().foreground),
                                        )
                                        .child(
                                            text("CKB")
                                                .text_size(px(16.0))
                                                .text_color(move || theme().foreground),
                                        ),
                                )
                                .child(
                                    view()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .items_center()
                                        .child(
                                            button()
                                                .items_center()
                                                .justify_center()
                                                .px(px(12.0))
                                                .py(px(6.0))
                                                .rounded(px(999.0))
                                                .bg(move || theme().secondary)
                                                .on_press(open_dao)
                                                .child(body(move || {
                                                    format!(
                                                        "{} : {} CKB  ›",
                                                        tr(&language.get(), "Locked Balance"),
                                                        locked.get()
                                                    )
                                                })),
                                        )
                                        .child(secondary_button(
                                            tr(&language.get(), "History"),
                                            open_history,
                                        )),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(10.0))
                                .child(
                                    button()
                                        .items_center()
                                        .justify_center()
                                        .px(px(22.0))
                                        .py(px(12.0))
                                        .rounded(move || theme().radius)
                                        .bg(move || theme().primary)
                                        .on_press(open_send)
                                        .child(
                                            text(localized(language, "Send"))
                                                .text_size(px(13.0))
                                                .text_color(move || theme().primary_foreground),
                                        ),
                                )
                                .child(
                                    button()
                                        .items_center()
                                        .justify_center()
                                        .px(px(22.0))
                                        .py(px(12.0))
                                        .rounded(move || theme().radius)
                                        .bg(move || theme().primary)
                                        .on_press(move || receive_open.set(!receive_open.get()))
                                        .child(
                                            text(localized(language, "Receive"))
                                                .text_size(px(13.0))
                                                .text_color(move || theme().primary_foreground),
                                        ),
                                ),
                        ),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(mono(move || address.get()))
                        .child(
                            button()
                                .items_center()
                                .justify_center()
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(move || theme().radius)
                                .bg(move || theme().card)
                                .border_1()
                                .border_color(move || theme().border)
                                .disabled(move || refreshing.get())
                                .on_press(refresh)
                                .child(
                                    text(move || {
                                        let key = if refreshing.get() {
                                            "Refreshing…"
                                        } else {
                                            "Refresh"
                                        };
                                        tr(&language.get(), key).to_owned()
                                    })
                                    .text_size(px(13.0))
                                    .text_color(move || {
                                        if refreshing.get() {
                                            theme().muted_foreground
                                        } else {
                                            theme().foreground
                                        }
                                    }),
                                ),
                        ),
                ),
        )
        .child(when(
            move || receive_open.get(),
            move || {
                card()
                    .child(body("Receive"))
                    .child(muted(
                        "Share this address only after confirming the network and account.",
                    ))
                    .child(when(
                        move || address_full.get(),
                        move || qr_code(full_address(&address.get())),
                    ))
                    .child(when(
                        move || !address_full.get(),
                        move || qr_code(address.get()),
                    ))
                    .child(mono(move || {
                        let address = address.get();
                        if address_full.get() {
                            full_address(&address)
                        } else {
                            address
                        }
                    }))
                    .child(secondary_button("Switch address format", move || {
                        address_full.set(!address_full.get())
                    }))
                    .child(muted(move || {
                        let next = next_receive_address.get();
                        if next.is_empty() {
                            "Scan the account to derive the next unused receiving address."
                                .to_owned()
                        } else {
                            format!("Next unused receiving address: {next}")
                        }
                    }))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(8.0))
                            .child(secondary_button("Copy address", move || {
                                let _clipboard = set_clipboard_text(address.get());
                            }))
                            .child(secondary_button("Close", move || receive_open.set(false))),
                    )
            },
        ))
        .child(
            card()
                .child(body(localized(language, "Recent Activities")))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .pb(px(4.0))
                        .border_b_1()
                        .border_color(move || theme().border)
                        .child(
                            view()
                                .w(px(150.0))
                                .child(muted(localized(language, "Date"))),
                        )
                        .child(
                            view()
                                .w(px(120.0))
                                .child(muted(localized(language, "Type"))),
                        )
                        .child(view().flex_1().child(muted(localized(language, "Asset"))))
                        .child(
                            view()
                                .w(px(110.0))
                                .child(muted(localized(language, "Status"))),
                        )
                        .child(
                            view()
                                .w(px(130.0))
                                .child(muted(localized(language, "Transaction"))),
                        ),
                )
                .child(dynamic(activities)),
        )
}

#[allow(clippy::too_many_arguments)]
fn send_page(
    receiver: Signal<String>,
    amount: Signal<String>,
    fee_rate: Signal<String>,
    plan: Signal<String>,
    vault_path: Signal<String>,
    vault_password: Signal<String>,
    signed_hash: Signal<String>,
    token_standard: Signal<usize>,
    token_args: Signal<String>,
    token_receiver: Signal<String>,
    token_amount: Signal<String>,
    token_plan: Signal<String>,
    token_hash: Signal<String>,
    total: Signal<String>,
    description: Signal<String>,
    review: impl Fn() + Clone + 'static,
    review_send_all: impl Fn() + Clone + 'static,
    sign_send: impl Fn() + Clone + 'static,
    review_token: impl Fn() + Clone + 'static,
    send_token: impl Fn() + Clone + 'static,
    advanced_open: Signal<bool>,
    invalidate: impl Fn() + Clone + 'static,
) -> View {
    let max_button = review_send_all.clone();
    let invalid_receiver = invalidate.clone();
    let invalid_amount = invalidate.clone();
    let invalid_fee = invalidate.clone();
    let reset_invalid = invalidate.clone();
    let preset_1k = reset_invalid.clone();
    let preset_2k = reset_invalid.clone();
    let preset_3k = reset_invalid.clone();
    let reset_all = reset_invalid.clone();
    let review_button = review.clone();
    let send_button = sign_send.clone();
    let token_review_button = review_token.clone();
    let token_send_button = send_token.clone();
    view()
        .gap(px(12.0))
        .child(
            view()
                .flex_row()
                .gap(px(12.0))
                .items_start()
                .child(
                    card()
                        .flex_1()
                        .gap(px(10.0))
                        .child(body("Send to"))
                        .child(field_changed(
                            receiver,
                            "Please input receiving address",
                            invalid_receiver,
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .items_end()
                                .child(view().flex_1().child(field_changed(
                                    amount,
                                    "Amount (CKB)",
                                    invalid_amount,
                                )))
                                .child(
                                    button()
                                        .items_center()
                                        .justify_center()
                                        .h(px(34.0))
                                        .px(px(12.0))
                                        .rounded(move || theme().radius)
                                        .bg(move || theme().card)
                                        .border_1()
                                        .border_color(move || theme().border)
                                        .on_press(max_button)
                                        .child(body("Max")),
                                ),
                        )
                        .child(muted(move || {
                            format!("Available: {} CKB", total.get())
                        })),
                )
                .child(
                    card()
                        .flex_1()
                        .gap(px(10.0))
                        .child(body("Description"))
                        .child(field(description, "Please input description, optional"))
                        .child(body("Transaction fee"))
                        .child(mono(move || {
                            let text = plan.get();
                            if text.is_empty() {
                                "— CKB".to_owned()
                            } else {
                                text.lines()
                                    .next()
                                    .unwrap_or_default()
                                    .to_owned()
                            }
                        }))
                        .child(body("Price"))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .items_end()
                                .child(view().flex_1().child(field_changed(
                                    fee_rate,
                                    "shannons/kB",
                                    invalid_fee,
                                )))
                                .child(secondary_button("1,000", move || {
                                    fee_rate.set("1000".to_owned());
                                    preset_1k();
                                }))
                                .child(secondary_button("2,000", move || {
                                    fee_rate.set("2000".to_owned());
                                    preset_2k();
                                }))
                                .child(secondary_button("3,000", move || {
                                    fee_rate.set("3000".to_owned());
                                    preset_3k();
                                })),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .items_end()
                                .child(view().flex_1().child(field(vault_path, "Vault file")))
                                .child(
                                    view()
                                        .flex_1()
                                        .child(field(vault_password, "Vault password").masked(true)),
                                ),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(
                                    view()
                                        .flex_1()
                                        .child(secondary_button("Reset", move || {
                                            receiver.set(String::new());
                                            amount.set(String::new());
                                            description.set(String::new());
                                            fee_rate.set("1000".to_owned());
                                            reset_all();
                                        })),
                                )
                                .child(
                                    view()
                                        .flex_1()
                                        .child(secondary_button("Review", review_button)),
                                )
                                .child(
                                    view()
                                        .flex_1()
                                        .child(primary_button("Send", send_button)),
                                ),
                        )
                        .child(mono(move || {
                            if signed_hash.get().is_empty() {
                                "Review first, then Send signs with the vault and broadcasts.".to_owned()
                            } else {
                                format!("Submitted: {}", signed_hash.get())
                            }
                        })),
                ),
        )
        .child(mono(move || plan.get()))
        .child(secondary_button("Advanced send", move || {
            advanced_open.set(!advanced_open.get())
        }))
        .child(when(move || advanced_open.get(), move || {
            let token_review_button = token_review_button.clone();
            let token_send_button = token_send_button.clone();
            let invalidate_token_args = invalidate.clone();
            let invalidate_token_receiver = invalidate.clone();
            let invalidate_token_amount = invalidate.clone();
            let invalidate_token_standard = invalidate.clone();
            view()
                .gap(px(12.0))
                .child(
                    card()
                        .child(body("Send sUDT / xUDT"))
                        .child(muted(
                            "Moves basic token units between standard locks with the vault above.",
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .items_center()
                                .child(mono(move || {
                                    if token_standard.get() == 0 { "sUDT" } else { "xUDT" }
                                }))
                                .child(secondary_button("Switch standard", move || {
                                    token_standard.set(1 - token_standard.get());
                                    invalidate_token_standard();
                                })),
                        )
                        .child(field_changed(
                            token_args,
                            "Type args in hex",
                            invalidate_token_args,
                        ))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(field_changed(
                                    token_receiver,
                                    "Receiver address",
                                    invalidate_token_receiver,
                                ))
                                .child(field_changed(
                                    token_amount,
                                    "Token units",
                                    invalidate_token_amount,
                                ))
                                .child(primary_button("Review token", move || {
                                    token_review_button()
                                })),
                        )
                        .child(mono(move || token_plan.get()))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(primary_button("Sign and broadcast token", move || {
                                    token_send_button()
                                }))
                                .child(muted(move || {
                                    if token_hash.get().is_empty() {
                                        "Uses the vault and password from above.".to_owned()
                                    } else {
                                        format!("Submitted: {}", token_hash.get())
                                    }
                                })),
                        ),
                )
                .child(
                    card()
                        .child(body("More sending flows"))
                        .child(muted(
                            "ACP creation, deposit, and withdrawal plus Cheque issue/claim/withdraw live on Special Assets. Post-quantum transfers and portable packages live in Settings.",
                        )),
                )
        }))
}

#[allow(clippy::too_many_arguments)]
fn dao_page(
    deposit_rows: Signal<Vec<String>>,
    withdraw_rows: Signal<Vec<String>>,
    account_dao_rows: Signal<Vec<String>>,
    tab: Signal<usize>,
    available: Signal<String>,
    locked: Signal<String>,
    amount: Signal<String>,
    plan: Signal<String>,
    hash: Signal<String>,
    vault_path: Signal<String>,
    vault_password: Signal<String>,
    load: impl Fn() + Clone + 'static,
    load_account: impl Fn() + Clone + 'static,
    plan_deposit: impl Fn() + Clone + 'static,
    send_deposit: impl Fn() + Clone + 'static,
    invalidate: impl Fn() + Clone + 'static,
) -> View {
    let tab_deposits = tab;
    view()
        .gap(px(12.0))
        .child(
            view()
                .flex_row()
                .gap(px(12.0))
                .items_start()
                .child(
                    view()
                        .flex_1()
                        .gap(px(10.0))
                        .p(px(18.0))
                        .rounded(move || theme().radius)
                        .bg(move || theme().primary)
                        .child(
                            v_flex_label("Available")
                                .text_color(move || theme().primary_foreground),
                        )
                        .child(
                            text(move || format!("{} CKB", available.get()))
                                .text_size(px(26.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().primary_foreground),
                        )
                        .child(
                            v_flex_label("Locked").text_color(move || theme().primary_foreground),
                        )
                        .child(
                            text(move || format!("{} CKB", locked.get()))
                                .text_size(px(26.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().primary_foreground),
                        )
                        .child(
                            v_flex_label("Current APC")
                                .text_color(move || theme().primary_foreground),
                        )
                        .child(
                            text("≈ —")
                                .text_size(px(18.0))
                                .text_color(move || theme().primary_foreground),
                        ),
                )
                .child(
                    card()
                        .w(px(320.0))
                        .gap(px(10.0))
                        .child(
                            view()
                                .flex_row()
                                .justify_between()
                                .items_center()
                                .child(body("Deposit"))
                                .child(muted("Deposit Rules ›")),
                        )
                        .child(field_changed(amount, "Amount in CKB", invalidate.clone()))
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(primary_button("Plan deposit", plan_deposit.clone()))
                                .child(secondary_button("Sign and send", send_deposit.clone())),
                        )
                        .child(
                            view()
                                .flex_row()
                                .gap(px(8.0))
                                .child(field(vault_path, "Vault file"))
                                .child(field(vault_password, "Vault password").masked(true)),
                        )
                        .child(mono(move || plan.get()))
                        .child(mono(move || {
                            if hash.get().is_empty() {
                                String::new()
                            } else {
                                format!("submitted {}", hash.get())
                            }
                        })),
                ),
        )
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(tab_pill("Deposits", 0usize, tab_deposits))
                .child(tab_pill("Withdrawing", 1usize, tab_deposits))
                .child(view().flex_1())
                .child(secondary_button("Merge account", load_account)),
        )
        .child(
            card()
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Read DAO positions", load))
                        .child(muted(
                            "Nominal capacity; the 180-epoch claim stays a CLI flow.",
                        )),
                )
                .child(dynamic(move || {
                    view().gap(px(4.0)).children(
                        dao_selected_rows(deposit_rows, withdraw_rows, tab)
                            .into_iter()
                            .map(|row| mono(row).into_element()),
                    )
                }))
                .child(mono_rows(account_dao_rows)),
        )
}

fn dao_selected_rows(
    deposit_rows: Signal<Vec<String>>,
    withdraw_rows: Signal<Vec<String>>,
    tab: Signal<usize>,
) -> Vec<String> {
    let rows = if tab.get() == 0 {
        deposit_rows.get()
    } else {
        withdraw_rows.get()
    };
    if rows.is_empty() {
        vec![if tab.get() == 0 {
            "No Deposit".to_owned()
        } else {
            "No withdrawal in progress".to_owned()
        }]
    } else {
        rows
    }
}

fn v_flex_label(content: impl IntoReactive<SharedString>) -> Text {
    text(content)
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
}

fn tab_pill(label: &'static str, index: usize, tab: Signal<usize>) -> impl IntoElement {
    button()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .py(px(5.0))
        .rounded(px(999.0))
        .bg(move || {
            if tab.get() == index {
                theme().card
            } else {
                theme().secondary
            }
        })
        .on_press(move || tab.set(index))
        .child(text(label).text_size(px(13.0)).text_color(move || {
            if tab.get() == index {
                theme().foreground
            } else {
                theme().muted_foreground
            }
        }))
}

#[allow(clippy::too_many_arguments)]
fn assets_page(
    tokens: Signal<Vec<TokenRow>>,
    cells: Signal<Vec<CellRow>>,
    selected_count: Signal<usize>,
    load: std::rc::Rc<dyn Fn()>,
    protect: std::rc::Rc<dyn Fn(String, u32, bool)>,
    select: std::rc::Rc<dyn Fn(String, u32, bool)>,
    acp_amount: Signal<String>,
    acp_plan: Signal<String>,
    acp_hash: Signal<String>,
    cheque_sender: Signal<String>,
    cheque_receiver: Signal<String>,
    cheque_args: Signal<String>,
    cheque_amount: Signal<String>,
    cheque_plan: Signal<String>,
    cheque_hash: Signal<String>,
    vault_path: Signal<String>,
    vault_password: Signal<String>,
    plan_acp: impl Fn(usize) + Clone + 'static,
    send_acp: impl Fn() + Clone + 'static,
    plan_cheque: impl Fn(usize) + Clone + 'static,
    send_cheque: impl Fn() + Clone + 'static,
    account_capacity: Signal<String>,
    account_token_rows: Signal<Vec<String>>,
    acp_rows: Signal<Vec<String>>,
    load_account_assets: impl Fn() + Clone + 'static,
    load_acp: impl Fn() + Clone + 'static,
    open_tokens: impl Fn() + 'static,
    metas: Signal<Vec<TokenMeta>>,
    invalidate: impl Fn() + Clone + 'static,
) -> View {
    let make_acp = plan_acp.clone();
    let deposit_acp = plan_acp.clone();
    let withdraw_acp = plan_acp.clone();
    let make_cheque = plan_cheque.clone();
    let claim_cheque = plan_cheque.clone();
    let withdraw_cheque = plan_cheque.clone();
    let load_button = load.clone();
    let token_view = view().gap(px(4.0)).child(each(
        tokens,
        |row: &TokenRow| format!("{}:{}", row.kind, row.type_args),
        move |row: ReadSignal<TokenRow>, _: ReadSignal<usize>| {
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(mono(move || row.get().kind.clone()))
                .child(mono(move || {
                    let row = row.get();
                    format_token_amount(&row.amount, &row.type_args, &metas.get())
                }))
                .child(muted(move || format!("{} cells", row.get().cells)))
                .child(muted(move || short(&row.get().type_args, 18, 8)))
        },
    ));
    let cell_view = view().gap(px(4.0)).child(each(
        cells,
        |row: &CellRow| format!("{}:{}", row.hash, row.index),
        move |row: ReadSignal<CellRow>, _: ReadSignal<usize>| {
            let protect = protect.clone();
            let select = select.clone();
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(mono(move || row.get().kind.clone()))
                .child(mono(move || row.get().capacity.clone()))
                .child(mono(move || row.get().outpoint.clone()))
                .child(mono(move || row.get().token.clone()))
                .child(muted(move || {
                    if row.get().protected {
                        "protected".to_owned()
                    } else {
                        "available".to_owned()
                    }
                }))
                .child(secondary_button(
                    move || {
                        if row.get().protected {
                            "Unprotect"
                        } else {
                            "Protect"
                        }
                    },
                    move || {
                        let row = row.get();
                        protect(row.hash.clone(), row.index, !row.protected);
                    },
                ))
                .child(secondary_button("Select", move || {
                    let row = row.get();
                    select(row.hash.clone(), row.index, true);
                }))
        },
    ));
    let signing_fields = move || {
        view()
            .flex_row()
            .gap(px(8.0))
            .items_center()
            .child(field(vault_path, "Vault file"))
            .child(field(vault_password, "Vault password").masked(true))
    };
    view()
        .gap(px(12.0))
        .child(
            card()
                .child(body("Anyone-Can-Pay"))
                .child(muted(
                    "Creates, funds, or closes the owner's single plain ACP cell. ACP cell creation uses the CKB amount below.",
                ))
                .child(field_changed(
                    acp_amount,
                    "Amount in CKB (create / deposit)",
                    invalidate.clone(),
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Create ACP cell", move || make_acp(0)))
                        .child(secondary_button("Deposit", move || deposit_acp(1)))
                        .child(secondary_button("Withdraw", move || withdraw_acp(2))),
                )
                .child(mono(move || acp_plan.get()))
                .child(signing_fields())
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Sign and send ACP", send_acp.clone()))
                        .child(muted(move || {
                            if acp_hash.get().is_empty() {
                                "Uses the vault and password above.".to_owned()
                            } else {
                                format!("Submitted: {}", acp_hash.get())
                            }
                        })),
                ),
        )
        .child(
            card()
                .child(body("Cheque (sUDT)"))
                .child(muted(
                    "Issue puts tokens in an ordered Cheque lock; the receiver claims it; the sender can withdraw after six epochs.",
                ))
                .child(field_changed(
                    cheque_args,
                    "Type args in hex",
                    invalidate.clone(),
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(field_changed(
                            cheque_receiver,
                            "Other party's standard address",
                            invalidate.clone(),
                        ))
                        .child(field_changed(
                            cheque_sender,
                            "Cheque sender (for claims)",
                            invalidate.clone(),
                        ))
                        .child(field_changed(
                            cheque_amount,
                            "Token units",
                            invalidate.clone(),
                        )),
                )
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Issue", move || make_cheque(0)))
                        .child(secondary_button("Claim", move || claim_cheque(1)))
                        .child(secondary_button("Withdraw", move || withdraw_cheque(2))),
                )
                .child(mono(move || cheque_plan.get()))
                .child(signing_fields())
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Sign and send Cheque", send_cheque.clone()))
                        .child(muted(move || {
                            if cheque_hash.get().is_empty() {
                                "Uses the vault and password above.".to_owned()
                            } else {
                                format!("Submitted: {}", cheque_hash.get())
                            }
                        })),
                ),
        )
        .child(
            card()
                .child(body("Assets at the selected address"))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(primary_button("Read assets", move || load_button()))
                        .child(secondary_button("sUDT accounts", open_tokens))
                        .child(muted(move || {
                            format!("{} cells selected for the next plan", selected_count.get())
                        })),
                )
                .child(token_view),
        )
        .child(
            card()
                .child(body("Account-wide assets"))
                .child(muted("Merges both HD branches after a gap scan; tips are non-atomic."))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(primary_button("Aggregate account", load_account_assets))
                        .child(mono(move || format!("{} CKB", account_capacity.get()))),
                )
                .child(
                    mono_rows(account_token_rows),
                ),
        )
        .child(
            card()
                .child(body("Anyone-Can-Pay cells"))
                .child(muted("Reads the exact ACP lock derived from the selected address."))
                .child(primary_button("Read ACP cells", load_acp))
                .child(
                    mono_rows(acp_rows),
                ),
        )
        .child(
            card()
                .child(body("Live cells"))
                .child(muted("Protection is a local spending preference, not an on-chain lock."))
                .child(cell_view),
        )
}

struct OfflineActions {
    plain_path: Signal<String>,
    plain_signed: Signal<String>,
    plain_text: Signal<String>,
    token_path: Signal<String>,
    token_signed: Signal<String>,
    token_text: Signal<String>,
    pq_path: Signal<String>,
    pq_signed: Signal<String>,
    pq_text: Signal<String>,
    plain_plan: std::rc::Rc<dyn Fn()>,
    plain_verify: std::rc::Rc<dyn Fn()>,
    plain_sign: std::rc::Rc<dyn Fn()>,
    plain_submit: std::rc::Rc<dyn Fn()>,
    token_plan: std::rc::Rc<dyn Fn()>,
    token_verify: std::rc::Rc<dyn Fn()>,
    token_sign: std::rc::Rc<dyn Fn()>,
    token_submit: std::rc::Rc<dyn Fn()>,
    pq_plan: std::rc::Rc<dyn Fn()>,
    pq_verify: std::rc::Rc<dyn Fn()>,
    pq_sign: std::rc::Rc<dyn Fn()>,
    pq_submit: std::rc::Rc<dyn Fn()>,
}

#[allow(clippy::too_many_arguments)]
fn package_card(
    title: &'static str,
    unsigned: Signal<String>,
    signed: Signal<String>,
    text: Signal<String>,
    plan: std::rc::Rc<dyn Fn()>,
    verify: std::rc::Rc<dyn Fn()>,
    sign: std::rc::Rc<dyn Fn()>,
    submit: std::rc::Rc<dyn Fn()>,
    unsigned_hint: &'static str,
    signed_hint: &'static str,
) -> View {
    card()
        .child(body(title))
        .child(field(unsigned, unsigned_hint))
        .child(field(signed, signed_hint))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(primary_button("Plan", move || plan()))
                .child(secondary_button("Verify", move || verify()))
                .child(secondary_button("Sign", move || sign()))
                .child(secondary_button("Submit", move || submit())),
        )
        .child(mono(move || text.get()))
}

fn offline_page(actions: OfflineActions) -> View {
    view()
        .gap(px(12.0))
        .child(
            card()
                .child(muted(
                    "Plan in memory, write an unsigned package, verify it, sign it with a vault, then submit the signed file. Plain and token packages use the vault on the Send page; the PQ package uses the PQ vault.",
                )),
        )
        .child(package_card(
            "Plain CKB package",
            actions.plain_path,
            actions.plain_signed,
            actions.plain_text,
            actions.plain_plan,
            actions.plain_verify,
            actions.plain_sign,
            actions.plain_submit,
            "Unsigned package path",
            "Signed package path",
        ))
        .child(package_card(
            "Token package",
            actions.token_path,
            actions.token_signed,
            actions.token_text,
            actions.token_plan,
            actions.token_verify,
            actions.token_sign,
            actions.token_submit,
            "Unsigned token package path",
            "Signed token package path",
        ))
        .child(package_card(
            "Post-quantum package",
            actions.pq_path,
            actions.pq_signed,
            actions.pq_text,
            actions.pq_plan,
            actions.pq_verify,
            actions.pq_sign,
            actions.pq_submit,
            "Unsigned PQ package path",
            "Signed PQ package path",
        ))
}

#[allow(clippy::too_many_arguments)]
fn pq_page(
    pq_vault_path: Signal<String>,
    pq_password: Signal<String>,
    pq_confirm: Signal<String>,
    pq_recovery: Signal<String>,
    pq_address: Signal<String>,
    pq_receiver: Signal<String>,
    pq_amount: Signal<String>,
    pq_plan: Signal<String>,
    pq_hash: Signal<String>,
    generate: impl Fn() + 'static,
    import: impl Fn() + 'static,
    review: impl Fn() + 'static,
    send: impl Fn() + 'static,
    invalidate: impl Fn() + Clone + 'static,
) -> View {
    view()
        .gap(px(12.0))
        .child(
            card()
                .child(body("Post-quantum account"))
                .child(muted(
                    "Separate SLH-DSA key; a Neuron mnemonic cannot recover it.",
                ))
                .child(mono(move || pq_address.get()))
                .child(mono(move || pq_vault_path.get()))
                .child(field(pq_password, "New vault password").masked(true))
                .child(field(pq_confirm, "Repeat password").masked(true))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Create new key", generate))
                        .child(secondary_button("Restore from recovery key", import)),
                )
                .child(
                    field(pq_recovery, "Offline recovery key (128 hex characters)").masked(true),
                ),
        )
        .child(
            card()
                .child(body("Send from the post-quantum lock"))
                .child(muted(
                    "Chooses plain CKB cells controlled by the PQ key; fee comes from change.",
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(field_changed(
                            pq_receiver,
                            "Receiver address",
                            invalidate.clone(),
                        ))
                        .child(field_changed(
                            pq_amount,
                            "Amount in CKB",
                            invalidate.clone(),
                        ))
                        .child(primary_button("Review PQ transfer", review)),
                )
                .child(mono(move || pq_plan.get()))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Sign and broadcast PQ", send))
                        .child(muted(move || {
                            if pq_hash.get().is_empty() {
                                "Uses the PQ vault and password above.".to_owned()
                            } else {
                                format!("Submitted: {}", pq_hash.get())
                            }
                        })),
                ),
        )
}

#[allow(clippy::too_many_arguments)]
fn messages_page(
    msg_address: Signal<String>,
    msg_text: Signal<String>,
    msg_signature: Signal<String>,
    msg_result: Signal<String>,
    vault_path: Signal<String>,
    vault_password: Signal<String>,
    verify: impl Fn() + 'static,
    sign: impl Fn() + 'static,
) -> View {
    view()
        .gap(px(12.0))
        .child(
            card()
                .child(body("Verify a signature"))
                .child(muted(
                    "Accepts Neuron's current hex form and the earlier base64 form.",
                ))
                .child(field(msg_address, "Address"))
                .child(field(msg_text, "Message text"))
                .child(field(msg_signature, "Signature"))
                .child(primary_button("Verify", verify)),
        )
        .child(
            card()
                .child(body("Sign the message above"))
                .child(muted(
                    "Signs with the selected account's receiving address #0.",
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(field(vault_path, "Vault file"))
                        .child(field(vault_password, "Vault password").masked(true)),
                )
                .child(primary_button("Sign message", sign))
                .child(mono(move || msg_result.get())),
        )
}

#[allow(clippy::too_many_arguments)]
fn import_page(
    mode: Signal<usize>,
    phrase: Signal<String>,
    keystore: Signal<String>,
    source_password: Signal<String>,
    new_password: Signal<String>,
    confirm: Signal<String>,
    import: impl Fn() + 'static,
) -> View {
    card()
        .child(body("Import a wallet"))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(mono(move || {
                    if mode.get() == 0 {
                        "Wallet seed"
                    } else {
                        "Neuron keystore"
                    }
                }))
                .child(secondary_button("Switch source", move || {
                    mode.set(1 - mode.get())
                })),
        )
        .child(when(
            move || mode.get() == 0,
            move || {
                card()
                    .flex_1()
                    .child(muted("24-word English phrase on the Neuron account path."))
                    .child(field(phrase, "Recovery phrase"))
            },
        ))
        .child(when(
            move || mode.get() == 1,
            move || {
                view()
                    .gap(px(6.0))
                    .child(field(keystore, "Neuron/Lumos v3 keystore file"))
                    .child(field(source_password, "Keystore password").masked(true))
            },
        ))
        .child(field(new_password, "New vault password").masked(true))
        .child(field(confirm, "Repeat new password").masked(true))
        .child(muted(
            "At least 8 characters with three of: digits, lowercase, uppercase, symbols.",
        ))
        .child(primary_button("Import", import))
}

fn tokens_page(
    tokens: Signal<Vec<TokenRow>>,
    metas: Signal<Vec<TokenMeta>>,
    load: std::rc::Rc<dyn Fn()>,
) -> View {
    card()
        .child(body("sUDT and xUDT accounts"))
        .child(muted(
            "Balances by exact type script for the selected address. Sending and ACP lookups stay on Special Assets and Send.",
        ))
        .child(primary_button("Read tokens", move || load()))
        .child(
            view().gap(px(4.0)).child(each(
                tokens,
                |row: &TokenRow| format!("{}:{}", row.kind, row.type_args),
                move |row: ReadSignal<TokenRow>, _: ReadSignal<usize>| {
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(mono(move || row.get().kind.clone()))
                        .child(mono(move || {
                            let row = row.get();
                            format_token_amount(&row.amount, &row.type_args, &metas.get())
                        }))
                        .child(muted(move || format!("{} cells", row.get().cells)))
                        .child(muted(move || short(&row.get().type_args, 18, 8)))
                },
            )),
        )
}

#[allow(clippy::too_many_arguments)]
fn accounts_page(
    descriptor_path: Signal<String>,
    load_path: Signal<String>,
    descriptors: Signal<Vec<String>>,
    wallet_names: Signal<Vec<(String, String)>>,
    account_rows: Signal<Vec<String>>,
    next_receive: Signal<String>,
    load: impl Fn() + Clone + 'static,
    scan: impl Fn() + Clone + 'static,
    switch: impl Fn(usize) + Clone + 'static,
    forget: impl Fn() + 'static,
) -> View {
    let load_button = load.clone();
    let scan_button = scan.clone();
    let rows = view().gap(px(4.0)).child(each(
        descriptors,
        |path: &String| path.clone(),
        move |path: ReadSignal<String>, index: ReadSignal<usize>| {
            let switch = switch.clone();
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(
                    text(move || {
                        let index = index.get();
                        display_name(&wallet_names.get(), index, &path.get())
                    })
                    .text_size(px(13.0))
                    .text_color(move || theme().foreground),
                )
                .child(mono(move || short(&path.get(), 20, 10)))
                .child(secondary_button("Switch", move || switch(index.get())))
        },
    ));
    card()
        .child(body("Watch-only accounts"))
        .child(muted(move || {
            format!("Selected descriptor: {}", descriptor_path.get())
        }))
        .child(field(
            load_path,
            "Public account descriptor (absolute path)",
        ))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(primary_button("Load descriptor", load_button))
                .child(secondary_button("Scan account", scan_button))
                .child(secondary_button("Forget account", forget)),
        )
        .child(rows)
        .child(muted(move || {
            let next = next_receive.get();
            if next.is_empty() {
                "Scan to find the next unused receiving address.".to_owned()
            } else {
                format!("Next unused receiving index: {next}")
            }
        }))
        .child(mono_rows(account_rows))
}

#[allow(clippy::too_many_arguments)]
fn history_page(
    history: Signal<Vec<TxRow>>,
    selected: Signal<usize>,
    page_no: Signal<usize>,
    filter: Signal<usize>,
    query: Signal<String>,
    account_history_rows: Signal<Vec<String>>,
    journal_rows: Signal<Vec<String>>,
    load_journal: impl Fn() + Clone + 'static,
    refresh_journal: impl Fn() + Clone + 'static,
    load_account_history: impl Fn() + Clone + 'static,
) -> View {
    let load = load_journal.clone();
    let refresh = refresh_journal.clone();
    let detail = move || {
        let rows = history.get();
        let index = selected.get();
        match rows.get(index).cloned() {
            Some(row) => view()
                .gap(px(6.0))
                .p(px(14.0))
                .rounded(move || theme().radius)
                .bg(move || theme().background)
                .border_1()
                .border_color(move || theme().border)
                .child(body("Transaction detail"))
                .child(mono(row.hash.clone()))
                .child(mono(format!(
                    "{} · block {} · {}",
                    format_timestamp(row.timestamp_ms),
                    row.block,
                    row.kind()
                )))
                .child(mono(format!(
                    "{} inputs · {} outputs",
                    row.inputs, row.outputs
                )))
                .child(secondary_button("Close", move || selected.set(usize::MAX)))
                .into_element(),
            None => view().into_element(),
        }
    };
    let list = move || {
        let keyword = query.get().trim().to_ascii_lowercase();
        let filtered = history
            .get()
            .into_iter()
            .filter(|row| {
                (match filter.get() {
                    1 => row.kind() == "Send",
                    2 => row.kind() == "Receive",
                    _ => true,
                }) && (keyword.is_empty() || row.hash.to_ascii_lowercase().contains(&keyword))
            })
            .collect::<Vec<_>>();
        let per_page = 10usize;
        let pages = filtered.len().div_ceil(per_page).max(1);
        let current = page_no.get().min(pages - 1);
        let rows = filtered
            .into_iter()
            .skip(current * per_page)
            .take(per_page)
            .collect::<Vec<_>>();
        if rows.is_empty() {
            return view()
                .child(muted("No committed transaction matches this filter."))
                .into_element();
        }
        view()
            .gap(px(2.0))
            .children(rows.iter().enumerate().map(|(index, row)| {
                button()
                    .w_full()
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(move || theme().radius)
                    .bg(move || theme().background)
                    .on_press(move || selected.set(index))
                    .child(
                        view()
                            .flex_row()
                            .gap(px(10.0))
                            .items_center()
                            .child(mono(short(&row.hash, 18, 8)))
                            .child(muted(format!("block {}", row.block)))
                            .child(muted(format!("{} in · {} out", row.inputs, row.outputs))),
                    )
                    .into_element()
            }))
            .into_element()
    };
    view()
        .gap(px(12.0))
        .child(
            card()
                .child(body("Committed history"))
                .child(muted(
                    "Through a recorded canonical block; the newest 100 rows are fetched.",
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(tab_pill("All", 0usize, filter))
                        .child(tab_pill("Send", 1usize, filter))
                        .child(tab_pill("Receive", 2usize, filter))
                        .child(view().w(px(220.0)).child(field(query, "Search hash"))),
                )
                .child(dynamic(list))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(secondary_button("Previous", move || {
                            page_no.set(page_no.get().saturating_sub(1))
                        }))
                        .child(secondary_button("Next", move || {
                            page_no.set(page_no.get() + 1)
                        }))
                        .child(muted(move || format!("Page {}", page_no.get() + 1))),
                ),
        )
        .child(
            card()
                .child(body("Account history"))
                .child(muted("Merges both HD branches; tips are non-atomic."))
                .child(primary_button("Merge account history", move || {
                    load_account_history()
                }))
                .child(mono_rows(account_history_rows)),
        )
        .child(dynamic(detail))
        .child(
            card()
                .child(body("Local transactions"))
                .child(muted(
                    "Hashes recorded before broadcast; unknown does not prove a failure.",
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(secondary_button("Load", load))
                        .child(secondary_button("Refresh statuses", refresh)),
                )
                .child(mono_rows(journal_rows)),
        )
}

fn settings_row(label: impl IntoReactive<SharedString>, content: View) -> View {
    view()
        .flex_row()
        .gap(px(16.0))
        .items_start()
        .py(px(16.0))
        .child(
            view().w(px(96.0)).flex_shrink_0().child(
                text(label)
                    .text_size(px(14.0))
                    .text_color(move || theme().foreground)
                    .font_weight(FontWeight::SEMIBOLD),
            ),
        )
        .child(content.flex_1())
}

fn settings_divider() -> View {
    view().h(px(1.0)).w_full().bg(move || theme().border)
}

fn settings_tile(title: impl IntoReactive<SharedString>, content: View) -> View {
    view()
        .w_full()
        .flex_row()
        .justify_between()
        .items_center()
        .gap(px(16.0))
        .px(px(14.0))
        .py(px(10.0))
        .rounded(move || theme().radius)
        .bg(move || theme().secondary)
        .child(
            text(title)
                .text_size(px(14.0))
                .text_color(move || theme().foreground),
        )
        .child(content)
}

#[allow(clippy::too_many_arguments)]
fn settings_page(
    node: Signal<String>,
    descriptor_path: Signal<String>,
    descriptors: Signal<Vec<String>>,
    _address: Signal<String>,
    wallet_names: Signal<Vec<(String, String)>>,
    create_wallet: impl Fn() + Clone + 'static,
    save: impl Fn() + Clone + 'static,
    manage: impl Fn() + Clone + 'static,
    import_wallet: impl Fn() + Clone + 'static,
    switch_account: impl Fn(usize) + Clone + 'static,
    dark_mode: Signal<bool>,
    fee_baseline: Signal<String>,
    fee_minimum: Signal<String>,
    fee_median: Signal<String>,
    toggle_theme: impl Fn() + 'static,
    read_fees: impl Fn() + 'static,
    use_baseline: impl Fn() + 'static,
    open_messages: impl Fn() + 'static,
    open_pq: impl Fn() + 'static,
    open_offline: impl Fn() + 'static,
    backup_vault: Signal<String>,
    backup_password: Signal<String>,
    backup_result: Signal<String>,
    check_backup: impl Fn() + 'static,
    add_menu_open: Signal<bool>,
    add_network_open: Signal<bool>,
    net_kind: Signal<usize>,
    select_network: impl Fn(usize) + Clone + 'static,
    refresh_journal: impl Fn() + 'static,
    node_signal: Signal<String>,
    reset_node: impl Fn() + 'static,
    keep_awake: Signal<bool>,
    toggle_keep_awake: impl Fn() + 'static,
    language: Signal<String>,
    rename_input: Signal<String>,
    rename_wallet: impl Fn() + 'static,
    token_metas: Signal<Vec<TokenMeta>>,
    token_args_input: Signal<String>,
    token_symbol_input: Signal<String>,
    token_decimals_input: Signal<String>,
    add_token_meta: impl Fn() + 'static,
    status: Signal<String>,
) -> View {
    let menu = add_menu_open;
    let create = create_wallet.clone();
    let import = import_wallet.clone();
    let manage_menu = manage.clone();
    let switch_list = switch_account.clone();
    let current = descriptor_path;

    // Each row is reconciled against the descriptor list, so switching a
    // wallet updates the check mark and the name in place instead of waiting
    // for the next page rebuild.
    let wallets = view()
        .gap(px(6.0))
        .child(each(
            descriptors,
            |path: &String| path.clone(),
            move |path: ReadSignal<String>, index: ReadSignal<usize>| {
                let switch = switch_list.clone();
                view()
                    .flex_row()
                    .gap(px(8.0))
                    .items_center()
                    .child(
                        when(
                            move || current.get() == path.get(),
                            move || radio_indicator(true),
                        )
                        .otherwise(move || radio_indicator(false)),
                    )
                    .child(
                        button()
                            .px(px(2.0))
                            .py(px(2.0))
                            .on_press(move || switch(index.get()))
                            .child(
                                text(move || {
                                    let index = index.get();
                                    display_name(&wallet_names.get(), index, &path.get())
                                })
                                .text_size(px(14.0))
                                .text_color(move || {
                                    if current.get() == path.get() {
                                        theme().primary
                                    } else {
                                        theme().foreground
                                    }
                                }),
                            ),
                    )
            },
        ))
        .child(
            button()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(move || theme().radius)
                .on_press(move || menu.set(!menu.get()))
                .child(
                    text("+   Add One More")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .child(when(
            move || menu.get(),
            move || {
                let create = create.clone();
                let import = import.clone();
                let manage = manage_menu.clone();
                view()
                    .gap(px(2.0))
                    .p(px(4.0))
                    .rounded(move || theme().radius)
                    .bg(move || theme().background)
                    .border_1()
                    .border_color(move || theme().border)
                    .child(
                        button()
                            .w_full()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(move || theme().radius)
                            .on_press(create)
                            .child(body("Create a Wallet")),
                    )
                    .child(
                        button()
                            .w_full()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(move || theme().radius)
                            .on_press(import)
                            .child(body("Import Wallet Seed or Keystore")),
                    )
                    .child(
                        button()
                            .w_full()
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(move || theme().radius)
                            .on_press(manage)
                            .child(body("Manage watch-only accounts")),
                    )
            },
        ))
        .child(muted(move || format!("descriptor {}", current.get())));

    let general = view()
        .w_full()
        .gap(px(8.0))
        .child(settings_tile(
            localized(language, "Version"),
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(muted(format!(
                    "v{} · development preview",
                    env!("CARGO_PKG_VERSION")
                )))
                .child(secondary_button("Check for Updates", move || {
                    status.set(
                        "This preview is built from source and has no update channel.".to_owned(),
                    );
                })),
        ))
        .child(settings_tile(
            localized(language, "Language"),
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(muted(move || {
                    if language.get().starts_with("zh") {
                        "简体中文".to_owned()
                    } else {
                        "English (United States)".to_owned()
                    }
                }))
                .child(secondary_button("English", {
                    let save = save.clone();
                    move || {
                        language.set("en-US".to_owned());
                        save();
                    }
                }))
                .child(secondary_button("简体中文", {
                    let save = save.clone();
                    move || {
                        language.set("zh-CN".to_owned());
                        save();
                    }
                })),
        ))
        .child(settings_tile(
            localized(language, "Keep the screen awake during synchronization"),
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(muted(move || {
                    if keep_awake.get() { "On" } else { "Off" }.to_owned()
                }))
                .child(secondary_button("Toggle", toggle_keep_awake)),
        ))
        .child(settings_tile(
            localized(language, "Lock window password"),
            view()
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(muted("Not implemented in this preview"))
                .child(secondary_button("Set lock window password", move || {
                    status.set(
                        "The window lock needs a reviewed password design; it is not implemented."
                            .to_owned(),
                    );
                })),
        ))
        .child(settings_tile(
            localized(language, "Appearance"),
            view().child(
                button()
                    .items_center()
                    .justify_center()
                    .px(px(8.0))
                    .py(px(3.0))
                    .rounded(move || theme().radius)
                    .bg(move || theme().card)
                    .border_1()
                    .border_color(move || theme().border)
                    .on_press(toggle_theme)
                    .child(
                        text(move || {
                            if dark_mode.get() {
                                "Switch to light"
                            } else {
                                "Switch to dark"
                            }
                            .to_owned()
                        })
                        .text_size(px(12.0))
                        .text_color(move || theme().foreground),
                    ),
            ),
        ))
        .child(settings_tile(
            localized(language, "Signing scope"),
            view().child(muted(move || {
                tr(
                    &language.get(),
                    if net_kind.get() == 1 {
                        "Mainnet read-only"
                    } else {
                        "Testnet only"
                    },
                )
                .to_owned()
            })),
        ));
    let _ = (&open_messages, &open_pq, &open_offline);

    let pick_mainnet = select_network.clone();
    let pick_testnet = select_network.clone();
    let network = view()
        .gap(px(6.0))
        .child(radio_row(
            "ckb.dev",
            "https://mainnet.ckb.dev",
            "Mainnet",
            move || net_kind.get() == 1,
            move || pick_mainnet(1),
        ))
        .child(radio_row(
            "Internal Node",
            "http://127.0.0.1:8114",
            "Full node",
            move || node_signal.get() == "http://127.0.0.1:8114",
            move || node_signal.set("http://127.0.0.1:8114".to_owned()),
        ))
        .child(radio_row(
            "Light Client",
            "http://127.0.0.1:9000",
            "Light client",
            move || node_signal.get() == "http://127.0.0.1:9000",
            move || node_signal.set("http://127.0.0.1:9000".to_owned()),
        ))
        .child(radio_row(
            "ckb.dev",
            "https://testnet.ckb.dev",
            "Testnet",
            move || net_kind.get() == 0,
            move || pick_testnet(0),
        ))
        .child(
            button()
                .px(px(12.0))
                .py(px(6.0))
                .on_press(move || add_network_open.set(!add_network_open.get()))
                .child(
                    text("+  Add Network")
                        .text_size(px(14.0))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .child(when(
            move || add_network_open.get(),
            move || {
                card()
                    .gap(px(8.0))
                    .child(field(node, "Custom full-node RPC URL"))
            },
        ))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(primary_button("Save settings", save))
                .child(secondary_button("Reset URL", reset_node))
                .child(secondary_button("Read fee rates", read_fees))
                .child(secondary_button("Use baseline", use_baseline)),
        )
        .child(mono(move || {
            format!(
                "baseline {} · node minimum {} · 21-block median {}",
                fee_baseline.get(),
                fee_minimum.get(),
                fee_median.get()
            )
        }));

    let journal_path = neuron_journal::Journal::open_local()
        .map(|journal| journal.root().display().to_string())
        .unwrap_or_else(|error| format!("unavailable: {error}"));
    let data = view().child(
        view()
            .flex_row()
            .gap(px(16.0))
            .items_center()
            .child(body("Cache"))
            .child(muted(journal_path))
            .child(view().flex_1())
            .child(secondary_button("Refresh", refresh_journal)),
    );
    let backup = view()
        .gap(px(8.0))
        .child(muted(
            "Unlocks a copied mnemonic, master-key, or post-quantum vault and compares it with the selected account.",
        ))
        .child(field(backup_vault, "Backup vault file"))
        .child(field(backup_password, "Backup password").masked(true))
        .child(primary_button("Check backup", check_backup))
        .child(mono(move || backup_result.get()));

    view()
        .rounded(move || theme().radius)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
        .px(px(20.0))
        .child(settings_row(localized(language, "Wallets"), wallets))
        .child(settings_divider())
        .child(settings_row(localized(language, "General"), general))
        .child(settings_divider())
        .child(settings_row(localized(language, "Network"), network))
        .child(settings_divider())
        .child(settings_row(
            "Rename",
            view()
                .gap(px(8.0))
                .child(muted("Rename the selected wallet; the new name is stored locally."))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(view().w(px(220.0)).child(field(rename_input, "New wallet name")))
                        .child(primary_button("Rename", rename_wallet)),
                ),
        ))
        .child(settings_divider())
        .child(settings_row(
            "Tokens",
            view()
                .gap(px(8.0))
                .child(muted(
                    "Local symbol and decimals for a token type. Amounts show with the symbol where this is saved.",
                ))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(view().w(px(360.0)).child(field(token_args_input, "Type args in hex")))
                        .child(view().w(px(140.0)).child(field(token_symbol_input, "Symbol")))
                        .child(view().w(px(120.0)).child(field(token_decimals_input, "Decimals")))
                        .child(primary_button("Save token", add_token_meta)),
                )
                .child(view().gap(px(2.0)).child(each(
                    token_metas,
                    |meta: &TokenMeta| meta.type_args.clone(),
                    move |meta: ReadSignal<TokenMeta>, _: ReadSignal<usize>| {
                        mono(move || {
                            let meta = meta.get();
                            format!(
                                "{} · {} decimals · 0x{}",
                                meta.symbol, meta.decimals, meta.type_args
                            )
                        })
                    },
                ))),
        ))
        .child(settings_divider())
        .child(settings_row(localized(language, "Data"), data))
        .child(settings_divider())
        .child(settings_row(localized(language, "Backup"), backup))
}

fn radio_indicator(active: bool) -> View {
    if active {
        view()
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink_0()
            .rounded(px(999.0))
            .items_center()
            .justify_center()
            .bg(move || theme().primary)
            .child(
                text("✓")
                    .text_size(px(11.0))
                    .text_color(move || theme().primary_foreground),
            )
    } else {
        view()
            .w(px(20.0))
            .h(px(20.0))
            .flex_shrink_0()
            .rounded(px(999.0))
            .border_1()
            .border_color(move || theme().border)
    }
}

fn type_pill(kind: &'static str) -> Text {
    text(kind)
        .text_size(px(11.0))
        .text_color(move || theme().muted_foreground)
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(move || theme().border)
}

fn radio_row(
    label: &'static str,
    url: &'static str,
    kind: &'static str,
    active: impl IntoReactive<bool> + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let active = active.into_reactive();
    let active_for_indicator = active.clone();
    button()
        .w_full()
        .px(px(12.0))
        .py(px(9.0))
        .rounded(move || theme().radius)
        .bg(move || theme().card)
        .hover(move |style| style.bg(theme().secondary))
        .on_press(on_press)
        .child(
            view()
                .flex_row()
                .gap(px(10.0))
                .items_center()
                .child(
                    when(
                        move || active_for_indicator.get(),
                        move || radio_indicator(true),
                    )
                    .otherwise(move || radio_indicator(false)),
                )
                .child(
                    text(format!("{label} ({url})"))
                        .text_size(px(14.0))
                        .text_color(move || {
                            if active.get() {
                                theme().primary
                            } else {
                                theme().foreground
                            }
                        }),
                )
                .child(type_pill(kind)),
        )
}

fn word_grid(words: &[String], blanks: &[usize]) -> View {
    let mut rows: Vec<AnyElement> = Vec::new();
    for (chunk, start) in words.chunks(6).zip((0..words.len()).step_by(6)) {
        let mut cells: Vec<AnyElement> = Vec::new();
        for (offset, word) in chunk.iter().enumerate() {
            let index = start + offset;
            let hidden = blanks.contains(&index);
            cells.push(
                view()
                    .flex_1()
                    .flex_row()
                    .gap(px(8.0))
                    .items_center()
                    .child(
                        text((index + 1).to_string())
                            .text_size(px(14.0))
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(if hidden {
                        text("••••••")
                            .text_size(px(14.0))
                            .text_color(move || theme().muted_foreground)
                    } else {
                        text(word.clone())
                            .text_size(px(14.0))
                            .text_color(move || theme().foreground)
                    })
                    .into_element(),
            );
        }
        rows.push(
            view()
                .flex_row()
                .gap(px(8.0))
                .py(px(10.0))
                .children(cells)
                .into_element(),
        );
    }
    view().gap(px(2.0)).children(rows)
}

#[allow(clippy::too_many_arguments)]
fn wallet_wizard(
    step: Signal<usize>,
    words: Signal<Vec<String>>,
    blanks: Stored<Vec<usize>>,
    word_a: Signal<String>,
    word_b: Signal<String>,
    word_c: Signal<String>,
    name: Signal<String>,
    password: Signal<String>,
    confirm: Signal<String>,
    generate: impl Fn() + Clone + 'static,
    verify: impl Fn() + Clone + 'static,
    finish: impl Fn() + Clone + 'static,
) -> View {
    let generate_inner = generate.clone();
    let verify_inner = verify.clone();
    let finish_inner = finish.clone();
    let progress = move || {
        view().flex_row().gap(px(6.0)).children((0..3).map(|index| {
            when(
                move || step.get() > index,
                move || {
                    view()
                        .w(px(150.0))
                        .h(px(6.0))
                        .rounded(px(999.0))
                        .bg(move || theme().primary)
                },
            )
            .otherwise(move || {
                view()
                    .w(px(150.0))
                    .h(px(6.0))
                    .rounded(px(999.0))
                    .bg(move || theme().border)
            })
            .into_element()
        }))
    };
    view()
        .w_full()
        .items_center()
        .gap(px(18.0))
        .pt(px(24.0))
        .child(progress())
        .child(when(
            move || step.get() == 0,
            move || {
                let generate = generate_inner.clone();
                card()
                .child(body("Welcome to Nervos Neuron"))
                .child(muted(
                    "Testnet preview. A new wallet generates a 24-word seed you write down here.",
                ))
                .child(primary_button("Create a New Wallet", generate))
            },
        ))
        .child(when(
            move || step.get() == 1,
            move || {
                view()
                    .gap(px(18.0))
                    .items_center()
                    .child(
                        text("Your new wallet seed has been generated")
                            .text_size(px(24.0))
                            .text_color(move || theme().foreground),
                    )
                    .child(
                        view()
                            .flex_row()
                            .gap(px(20.0))
                            .items_center()
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(
                                        text("✓")
                                            .text_size(px(14.0))
                                            .text_color(move || theme().primary),
                                    )
                                    .child(muted("Handwritten transcription recommended")),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(
                                        text("⚠")
                                            .text_size(px(14.0))
                                            .text_color(move || theme().destructive),
                                    )
                                    .child(
                                        text("Do not copy")
                                            .text_size(px(12.0))
                                            .text_color(move || theme().destructive),
                                    ),
                            )
                            .child(
                                view()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .items_center()
                                    .child(
                                        text("⚠")
                                            .text_size(px(14.0))
                                            .text_color(move || theme().destructive),
                                    )
                                    .child(
                                        text("Do not save screenshots")
                                            .text_size(px(12.0))
                                            .text_color(move || theme().destructive),
                                    ),
                            ),
                    )
                    .child(
                        view()
                            .w_full()
                            .p(px(24.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .child(word_grid(&words.get(), &[])),
                    )
                    .child(
                        button()
                            .items_center()
                            .justify_center()
                            .w(px(420.0))
                            .h(px(48.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().primary)
                            .on_press(move || step.set(2))
                            .child(
                                text("Next")
                                    .text_size(px(16.0))
                                    .text_color(move || theme().primary_foreground),
                            ),
                    )
                    .child(
                        button()
                            .px(px(12.0))
                            .py(px(6.0))
                            .on_press(move || step.set(0))
                            .child(
                                text("Back")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().primary),
                            ),
                    )
            },
        ))
        .child(when(
            move || step.get() == 2,
            move || {
                let verify = verify_inner.clone();
                let blanks_list = blanks.get();
                view()
                    .gap(px(18.0))
                    .items_center()
                    .child(
                        text("Replenish your seed")
                            .text_size(px(24.0))
                            .text_color(move || theme().foreground),
                    )
                    .child(muted(move || {
                        let positions = blanks
                            .get()
                            .iter()
                            .map(|index| (index + 1).to_string())
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("Type the hidden words at positions {positions}, in order.")
                    }))
                    .child(
                        view()
                            .w_full()
                            .p(px(24.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().card)
                            .child(word_grid(&words.get(), &blanks.get())),
                    )
                    .child(view().flex_row().gap(px(8.0)).children(
                        blanks_list.iter().enumerate().map(|(slot, index)| {
                            let position = index + 1;
                            let input = match slot {
                                0 => word_a,
                                1 => word_b,
                                _ => word_c,
                            };
                            field(input, format!("Word {position}"))
                        }),
                    ))
                    .child(
                        button()
                            .items_center()
                            .justify_center()
                            .w(px(420.0))
                            .h(px(48.0))
                            .rounded(move || theme().radius)
                            .bg(move || theme().primary)
                            .on_press(verify)
                            .child(
                                text("Next")
                                    .text_size(px(16.0))
                                    .text_color(move || theme().primary_foreground),
                            ),
                    )
                    .child(
                        button()
                            .px(px(12.0))
                            .py(px(6.0))
                            .on_press(move || step.set(1))
                            .child(
                                text("Back")
                                    .text_size(px(14.0))
                                    .text_color(move || theme().primary),
                            ),
                    )
            },
        ))
        .child(when(
            move || step.get() == 3,
            move || {
                let finish = finish_inner.clone();
                card()
                .child(body("Set wallet name and password"))
                .child(field(name, "Wallet name"))
                .child(field(password, "Password").masked(true))
                .child(field(confirm, "Repeat password").masked(true))
                .child(muted(
                    "At least 8 characters with three of: digits, lowercase, uppercase, symbols.",
                ))
                .child(muted("The encrypted vault is written under the local data directory."))
                .child(
                    view()
                        .flex_row()
                        .gap(px(8.0))
                        .child(primary_button("Finish Create", finish))
                        .child(secondary_button("Back", move || step.set(2))),
                )
            },
        ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ckb_amounts_parse_with_eight_decimals() {
        assert_eq!(parse_ckb("1"), Some(100_000_000));
        assert_eq!(parse_ckb("1.5"), Some(150_000_000));
        assert_eq!(parse_ckb("0.00000001"), Some(1));
        for invalid in ["", "abc", "1.123456789", ".", "1e6"] {
            assert_eq!(parse_ckb(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn ckb_formatting_groups_and_trims() {
        assert_eq!(dump_ckb(0), "0.00");
        assert_eq!(dump_ckb(100_000_000), "1.00");
        assert_eq!(dump_ckb(150_000_000), "1.50");
        assert_eq!(dump_ckb(123_456_789_012), "1,234.56789012");
    }

    #[test]
    fn short_middle_keeps_both_ends() {
        assert_eq!(short("ckt1abcdefghijklmnop", 6, 4), "ckt1ab…mnop");
        assert_eq!(short("ckt1", 6, 4), "ckt1");
    }

    #[test]
    fn timestamps_format_in_utc() {
        assert_eq!(format_timestamp(0), "—");
        assert_eq!(format_timestamp(1_000), "1970-01-01 00:00");
        assert_eq!(format_timestamp(1_700_000_000_000), "2023-11-14 22:13");
        assert_eq!(format_timestamp(1_735_689_600_000), "2025-01-01 00:00");
    }

    #[test]
    fn token_amounts_use_saved_symbol_and_decimals() {
        let metas = vec![TokenMeta {
            type_args: "ab".repeat(32),
            symbol: "RUSD".to_owned(),
            decimals: 2,
        }];
        assert_eq!(
            format_token_amount("12345", &"ab".repeat(32), &metas),
            "123.45 RUSD"
        );
        assert_eq!(format_token_amount("12345", "cd", &metas), "12,345");
    }

    #[test]
    fn transaction_kind_follows_its_sides() {
        let row = |inputs, outputs| TxRow {
            hash: String::new(),
            block: 0,
            inputs,
            outputs,
            timestamp_ms: 0,
        };
        assert_eq!(row(1, 0).kind(), "Send");
        assert_eq!(row(0, 1).kind(), "Receive");
        assert_eq!(row(1, 1).kind(), "Self");
    }
}

// --- Wallet creation and signing ---------------------------------------------

const WIZARD_PAGE: usize = 7;
const ACCOUNTS_PAGE: usize = 8;
const IMPORT_PAGE: usize = 9;
const MESSAGES_PAGE: usize = 10;
const PQ_PAGE: usize = 11;
const OFFLINE_PAGE: usize = 12;
const TOKENS_PAGE: usize = 5;
const SEND_PAGE: usize = 6;

fn password_ok(password: &str) -> bool {
    if password.len() < 8 || password.len() > 128 {
        return false;
    }
    let classes = [
        password.bytes().any(|byte| byte.is_ascii_digit()),
        password.bytes().any(|byte| byte.is_ascii_lowercase()),
        password.bytes().any(|byte| byte.is_ascii_uppercase()),
        password.bytes().any(|byte| !byte.is_ascii_alphanumeric()),
    ]
    .into_iter()
    .filter(|present| *present)
    .count();
    classes >= 3
}

fn generate_seed() -> Result<(String, Vec<usize>), String> {
    let phrase = neuron_vault::generate_phrase().map_err(|error| error.to_string())?;
    let count = phrase.split_whitespace().count();
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.subsec_nanos() as usize)
        .unwrap_or(7);
    let mut blanks: Vec<usize> = Vec::new();
    while blanks.len() < 3 && count > 3 {
        seed = seed.wrapping_mul(1103515245).wrapping_add(12345);
        let candidate = (seed >> 8) % count;
        if !blanks.contains(&candidate) {
            blanks.push(candidate);
        }
    }
    blanks.sort_unstable();
    Ok((phrase.to_string(), blanks))
}

/// Write the public descriptor next to the vault so the wallet can be reloaded
/// after a restart, and return its path.
fn store_wallet_descriptor(
    descriptor: &AccountDescriptor,
    vault_path: &std::path::Path,
    name: &str,
) -> Result<String, String> {
    let stem = vault_path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("wallet");
    let path = vault_path.with_file_name(format!("{stem}.descriptor.json"));
    let json = descriptor.to_json().map_err(|error| error.to_string())?;
    if path.exists() {
        return Err(format!("{} already exists", path.display()));
    }
    let _ = name;
    std::fs::write(&path, json).map_err(|error| error.to_string())?;
    Ok(path.display().to_string())
}

fn wallet_vault_path() -> std::path::PathBuf {
    let directory = dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp"))
        .join("neuron-rs")
        .join("wallets");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    directory.join(format!("wallet-{stamp}.json"))
}

fn inventory_rows(
    inventory: &neuron_core::AddressInventory,
    protected: &[(String, u32)],
) -> (Vec<TokenRow>, Vec<CellRow>) {
    let tokens = inventory
        .tokens
        .iter()
        .map(|token| TokenRow {
            kind: match token.kind {
                neuron_core::TokenKind::Sudt => "sUDT".to_owned(),
                neuron_core::TokenKind::Xudt => "xUDT".to_owned(),
            },
            amount: token.amount.clone(),
            cells: token.live_cells,
            type_args: token
                .type_script
                .args
                .as_bytes()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        })
        .collect::<Vec<_>>();
    let cells = inventory
        .cells
        .iter()
        .map(|cell| {
            let hash = format!("{:#x}", cell.out_point.tx_hash);
            let index = cell.out_point.index.value();
            CellRow {
                kind: format!("{:?}", cell.category),
                capacity: dump_ckb(cell.capacity_shannons),
                outpoint: format!("{}:{}", short(&hash, 10, 6), index),
                token: cell
                    .token_amount
                    .as_deref()
                    .map(group_units)
                    .unwrap_or_else(|| "—".to_owned()),
                protected: protected.iter().any(|(protected_hash, protected_index)| {
                    protected_hash == &hash && *protected_index == index
                }),
                hash,
                index,
            }
        })
        .collect::<Vec<_>>();
    (tokens, cells)
}

fn group_units(units: &str) -> String {
    if units.is_empty() || !units.bytes().all(|byte| byte.is_ascii_digit()) {
        return units.to_owned();
    }
    let mut grouped = String::new();
    for (position, ch) in units.chars().enumerate() {
        if position > 0 && (units.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    grouped
}

fn hex_decode_into(value: &str, out: &mut [u8]) -> Result<(), ()> {
    let value = value.trim().trim_start_matches("0x");
    if value.len() != out.len() * 2 {
        return Err(());
    }
    for (index, byte) in out.iter_mut().enumerate() {
        let slice = &value[index * 2..index * 2 + 2];
        *byte = u8::from_str_radix(slice, 16).map_err(|_| ())?;
    }
    Ok(())
}

fn derive_address(phrase: &str) -> Result<String, String> {
    let account = NeuronAccount::from_mnemonic(phrase).map_err(|error| error.to_string())?;
    AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet)
        .primary_address_on(network())
        .map_err(|error| error.to_string())
}

fn verify_words(phrase: &str, blanks: &[usize], typed: &[String]) -> bool {
    let words = phrase.split_whitespace().collect::<Vec<_>>();
    blanks.len() == typed.len()
        && blanks.iter().zip(typed).all(|(index, typed)| {
            words
                .get(*index)
                .is_some_and(|word| word.eq_ignore_ascii_case(typed.trim()))
        })
}

enum Secret {
    Mnemonic(Zeroizing<String>),
    Master(Zeroizing<[u8; 64]>),
}

/// Which unlocker a reviewed plan needs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SignMode {
    Plain,
    AcpDeposit,
    AcpWithdrawal,
    ChequeClaim,
    ChequeWithdrawal,
}

/// Sign the reviewed plan with the vault, validate it on the node, record the
/// hash in the local journal, then broadcast.
fn sign_and_send(
    plan: &PreparedTransfer,
    address: &str,
    vault: &str,
    password: &str,
    node_url: &str,
    mode: SignMode,
) -> Result<String, String> {
    signing_allowed()?;
    let unlock = match unlock(std::path::Path::new(vault), password) {
        Ok(phrase) => Ok(Secret::Mnemonic(phrase)),
        Err(VaultError::InvalidFormat) => {
            unlock_neuron_master_key(std::path::Path::new(vault), password)
                .map(Secret::Master)
                .map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }?;
    let signed = match (&unlock, mode) {
        (Secret::Mnemonic(phrase), SignMode::Plain) => neuron_core::sign_prepared_transfer(
            plan.clone(),
            phrase,
            Branch::Receiving,
            0,
            network(),
            address,
            node_url,
        ),
        (Secret::Master(master), SignMode::Plain) => {
            neuron_core::sign_prepared_transfer_from_master(
                plan.clone(),
                master,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Mnemonic(phrase), SignMode::AcpDeposit) => neuron_core::sign_prepared_acp_deposit(
            plan.clone(),
            phrase,
            Branch::Receiving,
            0,
            network(),
            address,
            node_url,
        ),
        (Secret::Master(master), SignMode::AcpDeposit) => {
            neuron_core::sign_prepared_acp_deposit_from_master(
                plan.clone(),
                master,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Mnemonic(phrase), SignMode::AcpWithdrawal) => {
            neuron_core::sign_prepared_acp_withdrawal(
                plan.clone(),
                phrase,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Master(master), SignMode::AcpWithdrawal) => {
            neuron_core::sign_prepared_acp_withdrawal_from_master(
                plan.clone(),
                master,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Mnemonic(phrase), SignMode::ChequeClaim) => {
            neuron_core::sign_prepared_cheque_claim(
                plan.clone(),
                phrase,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Master(master), SignMode::ChequeClaim) => {
            neuron_core::sign_prepared_cheque_claim_from_master(
                plan.clone(),
                master,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Mnemonic(phrase), SignMode::ChequeWithdrawal) => {
            neuron_core::sign_prepared_cheque_withdrawal(
                plan.clone(),
                phrase,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
        (Secret::Master(master), SignMode::ChequeWithdrawal) => {
            neuron_core::sign_prepared_cheque_withdrawal_from_master(
                plan.clone(),
                master,
                Branch::Receiving,
                0,
                network(),
                address,
                node_url,
            )
        }
    }
    .map_err(|error| error.to_string())?;
    submit_signed(signed.transaction, node_url)
}

#[allow(clippy::too_many_arguments)]
fn plan_plain_package(
    node_url: &str,
    sender: &str,
    receiver: &str,
    amount_shannons: u64,
    fee_rate: u64,
    selected: &[ckb_types::packed::OutPoint],
    output: &str,
) -> Result<String, String> {
    let excluded = neuron_journal::CellProtection::open_local()
        .and_then(|protection| protection.excluded_outpoints("testnet"))
        .map_err(|error| error.to_string())?;
    let prepared = neuron_core::prepare_transfer_selected(
        &TransferRequest {
            node_url,
            network: network(),
            sender,
            receiver,
            amount_shannons,
            fee_rate,
            max_fee_shannons: 100_000_000,
        },
        &excluded,
        selected,
    )
    .map_err(|error| error.to_string())?;
    let package = neuron_core::create_offline_plain_package(
        &prepared,
        DescriptorNetwork::Testnet,
        sender,
        receiver,
        Branch::Receiving,
        0,
        amount_shannons,
        node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json(output, &package)?;
    Ok(format!(
        "plain package {} · amount {} CKB · fee {} · {:#x}",
        output,
        dump_ckb(review.amount_shannons),
        review.fee_shannons,
        review.transaction_hash
    ))
}

#[allow(clippy::too_many_arguments)]
fn plan_token_package(
    node_url: &str,
    standard: usize,
    type_args: &str,
    sender: &str,
    receiver: &str,
    amount: u128,
    fee_rate: u64,
    output: &str,
) -> Result<String, String> {
    let request = neuron_core::XudtTransferRequest {
        node_url,
        network: network(),
        sender,
        receiver,
        type_args,
        amount,
        fee_rate,
        max_fee_shannons: 100_000_000,
        max_cells: 10_000,
    };
    let prepared = if standard == 0 {
        neuron_core::prepare_basic_sudt_transfer(&request)
    } else {
        neuron_core::prepare_basic_xudt_transfer(&request)
    }
    .map_err(|error| error.to_string())?;
    let token_standard = if standard == 0 {
        neuron_core::OfflineTokenStandard::Sudt
    } else {
        neuron_core::OfflineTokenStandard::Xudt
    };
    let package = neuron_core::create_offline_token_package(
        &prepared,
        token_standard,
        DescriptorNetwork::Testnet,
        type_args,
        sender,
        receiver,
        Branch::Receiving,
        0,
        amount,
        fee_rate,
        node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json(output, &package)?;
    Ok(format!(
        "token package {} · {} units · fee {} · {:#x}",
        output, review.amount, review.fee_shannons, review.transaction_hash
    ))
}

#[allow(clippy::too_many_arguments)]
fn plan_pq_package(
    node_url: &str,
    sender: &str,
    receiver: &str,
    amount_shannons: u64,
    fee_rate: u64,
    output: &str,
) -> Result<String, String> {
    let excluded = neuron_journal::CellProtection::open_local()
        .and_then(|protection| protection.excluded_outpoints("testnet"))
        .map_err(|error| error.to_string())?;
    let prepared = neuron_core::prepare_post_quantum_transfer_excluding(
        &TransferRequest {
            node_url,
            network: network(),
            sender,
            receiver,
            amount_shannons,
            fee_rate,
            max_fee_shannons: 100_000_000,
        },
        &excluded,
    )
    .map_err(|error| error.to_string())?;
    let package = neuron_core::create_offline_post_quantum_package(
        &prepared,
        DescriptorNetwork::Testnet,
        sender,
        receiver,
        amount_shannons,
        node_url,
    )
    .map_err(|error| error.to_string())?;
    let review = package.review().map_err(|error| error.to_string())?;
    write_json(output, &package)?;
    Ok(format!(
        "PQ package {} · amount {} CKB · fee {} · {:#x}",
        output,
        dump_ckb(review.amount_shannons),
        review.fee_shannons,
        review.transaction_hash
    ))
}

/// Unlock a backup vault of any supported kind and compare its address with the
/// selected account.
fn check_backup(vault: &str, password: &str, expected: &str) -> Result<String, String> {
    let path = std::path::Path::new(vault);
    if let Ok(phrase) = unlock(path, password) {
        let candidate = derive_address(&phrase)?;
        return Ok(if candidate == expected {
            "Backup matches the selected account (mnemonic vault).".to_owned()
        } else {
            format!("Backup derives {candidate}, not the selected account.")
        });
    }
    if let Ok(master) = unlock_neuron_master_key(path, password) {
        let account = NeuronAccount::from_master_key(&master).map_err(|error| error.to_string())?;
        let candidate = AccountDescriptor::neuron(&account, DescriptorNetwork::Testnet)
            .primary_address_on(network())
            .map_err(|error| error.to_string())?;
        return Ok(if candidate == expected {
            "Backup matches the selected account (master-key vault).".to_owned()
        } else {
            format!("Backup derives {candidate}, not the selected account.")
        });
    }
    if let Ok(secret) = neuron_vault::unlock_post_quantum_key(path, password) {
        let key = neuron_core::PostQuantumKey::from_secret_bytes(&secret)
            .map_err(|error| error.to_string())?;
        let descriptor = key
            .descriptor(DescriptorNetwork::Testnet)
            .map_err(|error| error.to_string())?;
        let candidate = descriptor
            .post_quantum_address()
            .map_err(|error| error.to_string())?;
        return Ok(if candidate == expected {
            "Backup matches the selected account (post-quantum vault).".to_owned()
        } else {
            format!("Backup derives {candidate}, not the selected account.")
        });
    }
    Err("Could not unlock the backup with any supported vault format.".to_owned())
}

fn verify_plain_package(path: &str) -> Result<String, String> {
    let package: neuron_core::OfflinePlainTransferPackage = read_json(path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    Ok(format!(
        "plain review · {} → {} · {} CKB · fee {} · {:#x}",
        short(&review.sender, 10, 8),
        short(&review.receiver, 10, 8),
        dump_ckb(review.amount_shannons),
        review.fee_shannons,
        review.transaction_hash
    ))
}

fn verify_token_package(path: &str) -> Result<String, String> {
    let package: neuron_core::OfflineTokenTransferPackage = read_json(path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    Ok(format!(
        "token review · {} → {} · {} units · fee {} · {:#x}",
        short(&review.sender, 10, 8),
        short(&review.receiver, 10, 8),
        review.amount,
        review.fee_shannons,
        review.transaction_hash
    ))
}

fn verify_pq_package(path: &str) -> Result<String, String> {
    let package: neuron_core::OfflinePostQuantumPackage = read_json(path)?;
    let review = package.review().map_err(|error| error.to_string())?;
    Ok(format!(
        "PQ review · {} → {} · {} CKB · fee {} · {:#x} · signed {}",
        short(&review.sender, 10, 8),
        short(&review.receiver, 10, 8),
        dump_ckb(review.amount_shannons),
        review.fee_shannons,
        review.transaction_hash,
        review.signed
    ))
}

fn sign_plain_package(
    unsigned: &str,
    vault: &str,
    password: &str,
    output: &str,
) -> Result<String, String> {
    signing_allowed()?;
    let package: neuron_core::OfflinePlainTransferPackage = read_json(unsigned)?;
    let signed = match unlock(std::path::Path::new(vault), password) {
        Ok(phrase) => package.sign_with_mnemonic(&phrase),
        Err(VaultError::InvalidFormat) => {
            let master = unlock_neuron_master_key(std::path::Path::new(vault), password)
                .map_err(|error| error.to_string())?;
            package.sign_with_master(&master)
        }
        Err(error) => return Err(error.to_string()),
    }
    .map_err(|error| error.to_string())?;
    signed.review().map_err(|error| error.to_string())?;
    write_json(output, &signed)?;
    Ok(format!("signed plain package {output}"))
}

fn sign_token_package(
    unsigned: &str,
    vault: &str,
    password: &str,
    output: &str,
) -> Result<String, String> {
    signing_allowed()?;
    let package: neuron_core::OfflineTokenTransferPackage = read_json(unsigned)?;
    let signed = match unlock(std::path::Path::new(vault), password) {
        Ok(phrase) => package.sign_with_mnemonic(&phrase),
        Err(VaultError::InvalidFormat) => {
            let master = unlock_neuron_master_key(std::path::Path::new(vault), password)
                .map_err(|error| error.to_string())?;
            package.sign_with_master(&master)
        }
        Err(error) => return Err(error.to_string()),
    }
    .map_err(|error| error.to_string())?;
    signed.review().map_err(|error| error.to_string())?;
    write_json(output, &signed)?;
    Ok(format!("signed token package {output}"))
}

fn sign_pq_package(
    unsigned: &str,
    vault: &str,
    password: &str,
    output: &str,
) -> Result<String, String> {
    signing_allowed()?;
    let package: neuron_core::OfflinePostQuantumPackage = read_json(unsigned)?;
    let secret = neuron_vault::unlock_post_quantum_key(std::path::Path::new(vault), password)
        .map_err(|error| error.to_string())?;
    let key = neuron_core::PostQuantumKey::from_secret_bytes(&secret)
        .map_err(|error| error.to_string())?;
    let signed = package.sign(&key).map_err(|error| error.to_string())?;
    signed.review().map_err(|error| error.to_string())?;
    write_json(output, &signed)?;
    Ok(format!("signed PQ package {output}"))
}

fn submit_plain_package(path: &str, node_url: &str) -> Result<String, String> {
    let signed: neuron_core::OfflineSignedPlainTransfer = read_json(path)?;
    signed.review().map_err(|error| error.to_string())?;
    submit_signed(signed.signed_transaction, node_url)
}

fn submit_token_package(path: &str, node_url: &str) -> Result<String, String> {
    let signed: neuron_core::OfflineSignedTokenTransfer = read_json(path)?;
    signed.review().map_err(|error| error.to_string())?;
    submit_signed(signed.signed_transaction, node_url)
}

fn submit_pq_package(path: &str, node_url: &str) -> Result<String, String> {
    let package: neuron_core::OfflinePostQuantumPackage = read_json(path)?;
    package.review().map_err(|error| error.to_string())?;
    let transaction = package
        .signed_transaction()
        .map_err(|error| error.to_string())?;
    submit_signed(transaction, node_url)
}

fn write_json<T: serde::Serialize>(path: &str, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, &bytes))
        .map_err(|error| error.to_string())
}

fn read_json<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}

/// Validate the signed transaction on the node, journal its hash, broadcast it,
/// and confirm the node returned the same hash.
fn submit_signed(
    transaction: ckb_jsonrpc_types::TransactionView,
    node_url: &str,
) -> Result<String, String> {
    signing_allowed()?;
    // Local protection is a spending preference checked again here so a cell
    // protected after review cannot be broadcast by any direct or offline path.
    let protection = neuron_journal::CellProtection::open_local()?;
    protection.ensure_unprotected("testnet", &transaction)?;
    let node =
        ckb_sdk::rpc::CkbRpcClient::new_with_timeout(node_url, std::time::Duration::from_secs(30))
            .map_err(|error| error.to_string())?;
    node.estimate_cycles(transaction.inner.clone())
        .map_err(|error| format!("Transaction failed script validation: {error}"))?;
    let expected_hash = transaction.hash.clone();
    let journal = Journal::open_local().map_err(|error| error.to_string())?;
    journal
        .record_submission("testnet", expected_hash.clone())
        .map_err(|error| error.to_string())?;
    let returned = node
        .send_transaction(transaction.inner.clone(), None)
        .map_err(|error| {
            format!(
                "Submission result is uncertain for {expected_hash:#x}; check the journal before retrying: {error}"
            )
        })?;
    if returned != expected_hash {
        return Err(format!(
            "Node returned a different hash; check {expected_hash:#x} and {returned:#x}"
        ));
    }
    journal
        .update_submission(&expected_hash, Submission::Accepted)
        .map_err(|error| error.to_string())?;
    Ok(format!("{returned:#x}"))
}

#[cfg(test)]
mod wallet_rules_tests {
    use super::*;

    #[test]
    fn password_rules_match_the_reference() {
        assert!(password_ok("Abc12345"));
        assert!(password_ok("Abc123!x"));
        assert!(!password_ok("abc12345"));
        assert!(!password_ok("abcdefgh"));
        assert!(!password_ok("Ab1"));
    }

    #[test]
    fn hidden_words_must_match_in_order() {
        let phrase = "abandon ability able about above absent";
        let blanks = vec![0usize, 2, 5];
        assert!(verify_words(
            phrase,
            &blanks,
            &["abandon".into(), "able".into(), "absent".into()]
        ));
        assert!(!verify_words(
            phrase,
            &blanks,
            &["abandon".into(), "about".into(), "absent".into()]
        ));
        assert!(!verify_words(phrase, &blanks, &["abandon".into()]));
    }

    #[test]
    fn generated_seed_has_three_hidden_words() {
        let (phrase, blanks) = generate_seed().unwrap();
        assert_eq!(phrase.split_whitespace().count(), 24);
        assert_eq!(blanks.len(), 3);
        assert!(blanks.iter().all(|index| *index < 24));
    }
}
