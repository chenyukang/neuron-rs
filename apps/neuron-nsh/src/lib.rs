//! Neuron Rust wallet UI, written in Rust on Native Shell.
//!
//! This slice keeps the shell and the reads the GPUI preview has: a navigation
//! rail, the selected watch address, its balance, committed history, and an
//! unsigned CKB transfer plan. Signing and broadcasting stay in the CLI until
//! this UI grows a review flow.

use nsh_base::{button, theme};
use nsh_core::prelude::*;
use neuron_core::{AccountDescriptor, IndexerAddressSource, TransferRequest};

const PAGES: [&str; 4] = ["Overview", "Send", "History", "Settings"];
const NETWORK: ckb_sdk::types::NetworkType = ckb_sdk::types::NetworkType::Testnet;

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
        .primary_address_on(NETWORK)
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
        if position > 0 && (digits.len() - position) % 3 == 0 {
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

fn primary_button(label: &'static str, action: impl Fn() + 'static) -> impl IntoElement {
    button()
        .px(px(12.0))
        .py(px(6.0))
        .rounded(move || theme().radius)
        .bg(move || theme().primary)
        .on_press(action)
        .child(
            body(label).text_color(move || theme().primary_foreground),
        )
}

fn secondary_button(label: &'static str, action: impl Fn() + 'static) -> impl IntoElement {
    button()
        .px(px(12.0))
        .py(px(6.0))
        .rounded(move || theme().radius)
        .bg(move || theme().card)
        .border_1()
        .border_color(move || theme().border)
        .on_press(action)
        .child(body(label))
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

fn field(value: Signal<String>, placeholder: &'static str) -> Input {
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
        .placeholder(placeholder)
        .value(move || value.get())
        .on_change(move |typed: &str| value.set(typed.to_owned()))
}

fn tile(label: &'static str, value: Signal<String>, unit: &'static str) -> View {
    card()
        .flex_1()
        .gap(px(2.0))
        .p(px(10.0))
        .child(muted(label))
        .child(mono(move || value.get()).text_size(px(15.0)))
        .child(muted(unit))
}

fn sidebar(page: Signal<usize>) -> View {
    let mut items: Vec<AnyElement> = Vec::new();
    for (index, label) in PAGES.iter().enumerate() {
        let selected = move || page.get() == index;
        items.push(
            button()
                .w_full()
                .px(px(10.0))
                .py(px(7.0))
                .rounded(move || theme().radius)
                .bg(move || {
                    if selected() {
                        theme().primary
                    } else {
                        theme().card
                    }
                })
                .on_press(move || page.set(index))
                .child(body(*label).text_color(move || {
                    if selected() {
                        theme().primary_foreground
                    } else {
                        theme().foreground
                    }
                }))
                .into_element(),
        );
    }
    view()
        .w(px(190.0))
        .flex_col()
        .gap(px(6.0))
        .p(px(12.0))
        .bg(move || theme().card)
        .border_r_1()
        .border_color(move || theme().border)
        .child(
            view()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .pb(px(8.0))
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
                        .child(body("Neuron"))
                        .child(muted("nsh preview")),
                ),
        )
        .children(items)
        .child(view().flex_1())
        .child(muted("Testnet · node in Settings"))
}

#[component]
pub fn App() -> impl IntoElement {
    let page = signal(0usize);
    let node = signal(
        std::env::var("NEURON_NODE").unwrap_or_else(|_| "https://testnet.ckb.dev".to_owned()),
    );
    let descriptor_path = signal(default_descriptor_path());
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
    let receiver = signal(String::new());
    let amount = signal(String::new());
    let fee_rate = signal("1000".to_owned());
    let plan = signal(String::new());
    let history = signal(Vec::<String>::new());
    let busy = signal(false);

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
                let source = IndexerAddressSource::connect(&url, NETWORK, 10)?;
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
                    live_cells.set(inventory.balance.live_cells.to_string());
                    tip.set(inventory.balance.indexer_tip.to_string());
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
                let source = IndexerAddressSource::connect(&url, NETWORK, 10)?;
                source.address_history(&watch, 20)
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
                            .take(20)
                            .map(|entry| {
                                format!(
                                    "{} · block {} · {} in · {} out",
                                    short(&format!("{:#x}", entry.tx_hash), 18, 8),
                                    entry.block_number,
                                    entry.input_indices.len(),
                                    entry.output_indices.len()
                                )
                            })
                            .collect::<Vec<_>>(),
                    );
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
        busy.set(true);
        plan.set("Building the unsigned transfer…".to_owned());
        spawn(async move {
            let joined = blocking(move || {
                let request = TransferRequest {
                    node_url: &url,
                    network: NETWORK,
                    sender: &watch,
                    receiver: &to,
                    amount_shannons,
                    fee_rate: rate,
                    max_fee_shannons: 100_000_000,
                };
                neuron_core::prepare_transfer_selected(&request, &[], &[])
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
                    plan.set(format!(
                        "amount {} CKB · fee {} shannons · {} inputs · {} outputs\nhash {:#x}",
                        dump_ckb(amount_shannons),
                        prepared.fee_shannons,
                        transaction.inner.inputs.len(),
                        transaction.inner.outputs.len(),
                        transaction.hash
                    ));
                }
                Err(error) => plan.set(format!("Could not plan the transfer: {error}")),
            }
        });
    };

    let refresh_for_header = refresh_balance.clone();
    view()
        .flex_1()
        .flex_row()
        .bg(move || theme().background)
        .child(sidebar(page))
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
                            text(move || PAGES[page.get()].to_owned())
                                .text_size(px(18.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || theme().foreground),
                        )
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(mono(move || short(&address.get(), 10, 6)))
                                .child(secondary_button("Refresh", refresh_for_header)),
                        ),
                )
                .child(
                    view()
                        .px(px(20.0))
                        .py(px(8.0))
                        .child(muted(move || status.get())),
                )
                .child(
                    view()
                        .flex_1()
                        .p(px(20.0))
                        .gap(px(12.0))
                        .child(when(move || page.get() == 0, move || overview(
                            address,
                            descriptor_path,
                            total,
                            plain,
                            live_cells,
                            tip,
                            refresh_balance.clone(),
                            refresh_history.clone(),
                        )))
                        .child(when(move || page.get() == 1, move || send_page(
                            receiver,
                            amount,
                            fee_rate,
                            plan,
                            review_send.clone(),
                        )))
                        .child(when(move || page.get() == 2, move || history_page(history)))
                        .child(when(move || page.get() == 3, move || settings_page(node, descriptor_path))),
                ),
        )
}

fn overview(
    address: Signal<String>,
    descriptor_path: Signal<String>,
    total: Signal<String>,
    plain: Signal<String>,
    live_cells: Signal<String>,
    tip: Signal<String>,
    refresh_balance: impl Fn() + 'static,
    refresh_history: impl Fn() + 'static,
) -> View {
    view()
        .gap(px(12.0))
        .child(
            card()
                .child(muted("Total balance"))
                .child(
                    text(move || format!("{} CKB", total.get()))
                        .text_size(px(30.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || theme().foreground),
                )
                .child(muted("Reads the exact lock of the selected address.")),
        )
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(tile("Plain CKB", plain, "spendable"))
                .child(tile("Live cells", live_cells, "cells"))
                .child(tile("Indexer tip", tip, "block")),
        )
        .child(
            card()
                .child(muted("Watch address"))
                .child(mono(move || address.get()))
                .child(muted(move || format!("descriptor {}", descriptor_path.get()))),
        )
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(primary_button("Check balance", refresh_balance))
                .child(secondary_button("Check history", refresh_history)),
        )
        .child(
            card()
                .child(muted("Sending"))
                .child(body("Open Send to build an unsigned CKB transfer plan."))
                .child(muted(
                    "Signing and broadcasting stay in the CLI until this UI has a review flow.",
                )),
        )
}

fn send_page(
    receiver: Signal<String>,
    amount: Signal<String>,
    fee_rate: Signal<String>,
    plan: Signal<String>,
    review: impl Fn() + 'static,
) -> View {
    card()
        .child(body("Send CKB"))
        .child(muted("Plans an unsigned transfer; nothing is signed or broadcast."))
        .child(field(receiver, "Receiver ckt1…"))
        .child(
            view()
                .flex_row()
                .gap(px(8.0))
                .child(field(amount, "Amount in CKB"))
                .child(field(fee_rate, "Fee shannons/kB"))
                .child(primary_button("Review", review)),
        )
        .child(mono(move || plan.get()))
}

fn history_page(history: Signal<Vec<String>>) -> View {
    card()
        .child(body("Committed history"))
        .child(muted("Through a recorded canonical block; at most 20 rows here."))
        .child(
            view().gap(px(4.0)).children(
                history
                    .get()
                    .into_iter()
                    .map(|row| mono(row).into_element()),
            ),
        )
}

fn settings_page(node: Signal<String>, descriptor_path: Signal<String>) -> View {
    card()
        .child(body("Full node"))
        .child(field(node, "http://127.0.0.1:8114 or https://testnet.ckb.dev"))
        .child(muted("The node can see every address you query. Network is testnet."))
        .child(muted(move || format!("Descriptor: {}", descriptor_path.get())))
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
}
