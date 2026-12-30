//! Switching between profiles. Each one runs as a process of its own.

use std::process::Command;

use super::*;
use crate::types::ProfileInfo;

impl BrowserApp {
    pub(super) fn push_profiles(&self) {
        let registry = self.config.profiles();
        let current = self.config.profile.clone();
        // Asking the others whether they run takes a moment.
        self.work(
            move || {
                let info = |p: crate::profiles::Profile| ProfileInfo {
                    is_current: p.id == current,
                    is_running: p.id == current || instance::is_running(&registry.data_dir(&p.id)),
                    id: p.id,
                    name: p.name,
                    avatar: p.avatar,
                    color: p.color,
                };
                registry.list().into_iter().map(info).collect()
            },
            |app, profiles: Vec<ProfileInfo>| app.emit_to_all(&UiEvent::Profiles { profiles }),
        );
    }

    /// Start this program for a profile.
    pub(super) fn launch(&self, profile: &str, args: &[String]) -> std::io::Result<()> {
        let mut command = Command::new(std::env::current_exe()?);
        command.arg(format!("--profile={profile}")).args(args);
        if self.config.portable {
            command.arg("--portable");
        }
        command.spawn().map(drop)
    }

    pub(super) fn open_profile(&mut self, window_id: WindowId, id: &str) {
        if self.config.profiles().get(id).is_none() {
            self.push_profiles();
            return;
        }
        if let Err(e) = self.launch(id, &[]) {
            log_error!("a profile could not be started: {e}");
            self.say(window_id, "The profile could not be opened");
        }
        self.after(Duration::from_secs(2), |app| app.push_profiles());
    }

    pub(super) fn create_profile(
        &mut self,
        window_id: WindowId,
        name: &str,
        avatar: &str,
        color: &str,
    ) {
        match self.config.profiles().create(name, avatar, color) {
            Ok(profile) => {
                self.push_profiles();
                self.open_profile(window_id, &profile.id);
            }
            Err(message) => self.say(window_id, message),
        }
    }

    pub(super) fn report_profile_change(&self, window_id: WindowId, result: Result<(), String>) {
        if let Err(message) = result {
            self.say(window_id, message);
        }
        self.push_profiles();
    }
}
