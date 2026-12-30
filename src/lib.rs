//! Brave Rust, a Windows browser on WebView2 with Brave's filter engine.

#[cfg(not(target_os = "windows"))]
compile_error!("Brave Rust is built on WebView2 and only runs on Windows");

mod advice;
pub mod app;
pub mod bookmarks;
pub mod config;
mod downloads;
mod engine_prefs;
mod extensions;
mod fetch;
mod former;
mod guard;
mod icons;
mod instance;
pub mod logging;
mod memory_saver;
mod net;
mod notes;
mod passwords;
mod settings;
mod safety;
pub mod setup;
mod shields;
mod shortcuts;
mod storage;
mod store;
mod types;
mod ui;
mod updates;
mod weather;
mod webview;
