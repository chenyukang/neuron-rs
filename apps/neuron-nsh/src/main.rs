//! Runs the Neuron wallet UI on the machine's native backend (AppKit on macOS).

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn main() -> impl std::process::Termination {
    platform::set_ui_sets(vec![nsh_base::registry(), neuron_nsh::registry()]);
    let theme = nsh_base::Theme::from_json(include_str!("../theme.json"))
        .expect("the wallet theme is valid");
    let app_id = "dev.chenyukang.neuron-rs";
    platform::run_app(
        platform::AppSource::Rust(
            platform::Root::of::<neuron_nsh::App>()
                .tokens(theme.into_tokens())
                .app_id(app_id),
        ),
        platform::AppOptions {
            title: "Neuron Rust".to_owned(),
            app_id: app_id.to_owned(),
            size: (1000, 700),
            ..Default::default()
        },
    )
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
compile_error!("Run this binary on macOS, Windows or Linux.");
