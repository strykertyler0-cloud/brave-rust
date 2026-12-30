//! Brave Rust, a Windows browser on WebView2 with Brave's filter engine.

#[cfg(not(target_os = "windows"))]
compile_error!("Brave Rust is built on WebView2 and only runs on Windows");

pub mod app;
pub mod config;
pub mod downloads;
pub mod engine_prefs;
pub mod extensions;
pub mod guard;
pub mod icon;
pub mod instance;
pub mod logging;
pub mod memory_saver;
pub mod net;
pub mod passwords;
pub mod profiles;
pub mod settings;
pub mod setup;
pub mod shields;
pub mod shortcuts;
pub mod storage;
pub mod types;
pub mod ui;
pub mod weather;
pub mod webview;
