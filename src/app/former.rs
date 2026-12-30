//! What is left of the profiles that versions 0.5 and 0.6 had.

use std::process::Command;

use super::*;
use crate::former;

impl BrowserApp {
    /// Start this program again.
    pub(super) fn launch(&self, args: &[String]) -> std::io::Result<()> {
        let mut command = Command::new(std::env::current_exe()?);
        command.args(args);
        if self.config.portable {
            command.arg("--portable");
        }
        command.spawn().map(drop)
    }

    /// Say it once, right after the start that brought them together.
    pub(super) fn announce_merge(&mut self, window_id: WindowId) {
        let names = std::mem::take(&mut self.merged);
        if !names.is_empty() {
            let text = format!("{} and this profile are one now. See Settings, About", names.join(", "));
            self.say(window_id, text);
        }
    }

    pub(super) fn announce_repair(&mut self, window_id: WindowId) {
        if let Some(repair) = self.repair.take() {
            self.say(window_id, repair.message());
        }
    }

    pub(super) fn push_former_profiles(&self) {
        let root = self.config.data_dir.clone();
        let merged = self.storage.merged_profiles().unwrap_or_default();
        self.work(
            move || former::describe(&root, &merged),
            |app, profiles| app.emit_to_all(&UiEvent::FormerProfiles { profiles }),
        );
    }

    pub(super) fn delete_former_profiles(&self, window_id: WindowId) {
        let root = self.config.data_dir.clone();
        let merged = self.storage.merged_profiles().unwrap_or_default();
        self.work(
            move || former::delete(&root, &merged),
            move |app, result: Result<(), String>| {
                match result {
                    Ok(()) => app.say(window_id, "The old folders are deleted"),
                    Err(message) => app.say(window_id, message),
                }
                app.push_former_profiles();
            },
        );
    }
}
