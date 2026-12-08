use gpui_kit::component::*;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    input::{Input, InputEvent, InputState},
    label::Label,
};
use gpui_kit::*;
use neuron_core::{AddressBalance, IndexerAddressSource};

struct AppView {
    node_url: Entity<InputState>,
    address: Entity<InputState>,
    network: ckb_sdk::types::NetworkType,
    status: String,
    balance: Option<AddressBalance>,
    request_id: u64,
    _subscriptions: Vec<Subscription>,
}

impl AppView {
    fn check_balance(&mut self, cx: &mut Context<Self>) {
        let node_url = self.node_url.read(cx).value().to_string();
        let address = self.address.read(cx).value().to_string();
        let network = self.network;
        self.request_id = self.request_id.wrapping_add(1);
        let request_id = self.request_id;
        let requested_url = node_url.clone();
        let requested_address = address.clone();
        self.status = "Checking node and indexer...".into();
        self.balance = None;
        cx.notify();
        let work = cx.background_executor().spawn(async move {
            let source = IndexerAddressSource::connect(&node_url, network, 10)
                .map_err(|error| error.to_string())?;
            source
                .address_balance(&address, 10_000)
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
                    view.status = "Inputs changed. Check the balance again.".into();
                    view.balance = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(balance) => {
                        view.balance = Some(balance);
                        view.status =
                            "Balance loaded. Capacity in typed and DAO cells is shown separately."
                                .into();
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
        div()
            .v_flex()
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
                    .on_click(cx.listener(|view, _, _, cx| view.check_balance(cx))),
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
                                view.status = "Inputs changed. Check the balance again.".into();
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
                        request_id: 0,
                        _subscriptions: subscriptions,
                    }
                })
            })
            .detach_and_log_err(cx);
        });
}
