use gpui_kit::component::label::Label;
use gpui_kit::component::*;
use gpui_kit::*;

struct AppView {
    lines: Vec<String>,
}

impl Render for AppView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .v_flex()
            .gap_2()
            .size_full()
            .p_6()
            .child(Label::new("Neuron Rust preview"))
            .children(self.lines.iter().cloned().map(Label::new))
    }
}

fn main() {
    let mut lines = vec!["Read-only legacy profile inspection".to_owned()];
    if let Some(path) = std::env::args_os().nth(1) {
        match neuron_legacy::inspect_profile(path) {
            Ok(report) => {
                lines.push(format!("Wallets: {}", report.wallets.len()));
                lines.push(format!("Chain caches: {}", report.chain_cache_count));
                for wallet in report.wallets {
                    lines.push(format!("{} ({:?})", wallet.name, wallet.kind));
                }
            }
            Err(error) => lines.push(format!("Inspection failed: {error}")),
        }
    } else {
        lines.push("Pass a legacy Neuron profile path to inspect it.".to_owned());
    }
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| {
                cx.new(|_| AppView { lines })
            })
            .detach_and_log_err(cx);
        });
}
