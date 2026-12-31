#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use brave_rust::config::AppConfig;
use brave_rust::{app, setup};

fn main() {
    brave_rust::started();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let exe = std::env::current_exe().unwrap_or_default();
    setup::load_system_libraries_only();
    // Asked by the version before, which only makes room for one that starts.
    if args.iter().any(|a| a == setup::SELF_CHECK) {
        return;
    }
    if let Some(mode) = setup::requested(&exe, &args) {
        std::process::exit(setup::run(&mode));
    }
    setup::tidy();
    let config = AppConfig::from_args();
    let engine_dir = config.webview_data_dir();
    if let Err(err) = app::run(config) {
        brave_rust::log_error!("brave-rust failed to start: {err}");
        setup::after_failed_start(&engine_dir, &err);
        std::process::exit(1);
    }
}
