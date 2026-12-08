use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    label::Label,
};
use gpui_kit::*;
use neuron_core::{AddressBalance, AddressHistory, DaoPhase, DaoPositions, IndexerAddressSource};

#[derive(Clone, Copy)]
enum ReadMode {
    Balance,
    History,
    Dao,
}

enum ReadResult {
    Balance(AddressBalance),
    History(AddressHistory),
    Dao(DaoPositions),
}

struct AppView {
    node_url: Entity<InputState>,
    address: Entity<InputState>,
    network: ckb_sdk::types::NetworkType,
    status: String,
    balance: Option<AddressBalance>,
    history: Option<AddressHistory>,
    dao: Option<DaoPositions>,
    request_id: u64,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    fn check(&mut self, mode: ReadMode, cx: &mut Context<Self>) {
        let node_url = self.node_url.read(cx).value().to_string();
        let address = self.address.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        let requested_url = node_url.clone();
        let requested_address = address.clone();
        self.status = match mode {
            ReadMode::Balance => "Checking balance...",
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
                    .map(ReadResult::Balance),
                ReadMode::History => source
                    .address_history(&address, 10)
                    .map(ReadResult::History),
                ReadMode::Dao => source.dao_positions(&address, 100).map(ReadResult::Dao),
            }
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
                    || view.address.read(cx).value().as_ref() != requested_address.as_str()
                {
                    view.status = "Inputs changed. Run a new check.".into();
                    view.balance = None;
                    view.history = None;
                    view.dao = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(ReadResult::Balance(balance)) => {
                        view.balance = Some(balance);
                        view.status =
                            "Balance loaded. DAO and asset cells are shown separately.".into();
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
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let network_label = match self.network {
            ckb_sdk::types::NetworkType::Mainnet => "Mainnet",
            _ => "Testnet",
        };
        let mut lines = vec![self.status.clone()];
        if let Some(balance) = self.balance {
            lines.extend([
                format!("Plain CKB: {} shannons", balance.plain_shannons),
                format!("DAO capacity: {} shannons", balance.dao_shannons),
                format!("Typed cells: {} shannons", balance.typed_shannons),
                format!("Data cells: {} shannons", balance.data_shannons),
                format!(
                    "Total: {} shannons across {} cells",
                    balance.total_shannons, balance.live_cells
                ),
                format!("Indexer block: {}", balance.indexer_tip),
            ]);
        }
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
        div()
            .v_flex()
            .overflow_y_scrollbar()
            .gap_3()
            .size_full()
            .p_6()
            .child(Label::new("Neuron Rust — watch-only preview"))
            .child(Label::new("Check one address through a synced full node. The node can see the address you query."))
            .child(Label::new(format!("Network: {network_label}")))
            .child(
                Button::new("toggle-network")
                    .label("Switch network")
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.network = match view.network {
                            ckb_sdk::types::NetworkType::Mainnet => ckb_sdk::types::NetworkType::Testnet,
                            _ => ckb_sdk::types::NetworkType::Mainnet,
                        };
                        view.balance = None;
                        view.history = None;
                        view.dao = None;
                        view.request_id = view.request_id.wrapping_add(1);
                        view.status = "Check the RPC URL and address for the selected network.".into();
                        cx.notify();
                    })),
            )
            .child(Label::new("Full-node RPC URL"))
            .child(Input::new(&self.node_url).id("node-url"))
            .child(Label::new("CKB address"))
            .child(Input::new(&self.address).id("address"))
            .child(
                Button::new("check-balance")
                    .primary()
                    .label("Check balance")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Balance, cx))),
            )
            .child(
                Button::new("check-history")
                    .label("Check history")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::History, cx))),
            )
            .child(
                Button::new("check-dao")
                    .label("Check DAO positions")
                    .on_click(cx.listener(|view, _, _, cx| view.check(ReadMode::Dao, cx))),
            )
            .children(lines.into_iter().map(Label::new))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| {
                    let node_url = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder("https://testnet.ckb.dev")
                            .default_value("https://testnet.ckb.dev")
                    });
                    let address = cx.new(|cx| InputState::new(window, cx).placeholder("ckt1..."));
                    let on_change =
                        |view: &mut AppView,
                         _: Entity<InputState>,
                         event: &InputEvent,
                         cx: &mut Context<AppView>| {
                            if matches!(event, InputEvent::Change) {
                                view.request_id = view.request_id.wrapping_add(1);
                                view.balance = None;
                                view.history = None;
                                view.dao = None;
                                view.status = "Inputs changed. Run a new check.".into();
                                cx.notify();
                            }
                        };
                    let subscriptions = vec![
                        cx.subscribe(&node_url, on_change),
                        cx.subscribe(&address, on_change),
                    ];
                    AppView {
                        node_url,
                        address,
                        network: ckb_sdk::types::NetworkType::Testnet,
                        status: "Enter a watch-only address to begin.".into(),
                        balance: None,
                        history: None,
                        dao: None,
                        request_id: 0,
                        _subscriptions: subscriptions,
                    }
                })
            })
            .detach_and_log_err(cx);
        });
}
