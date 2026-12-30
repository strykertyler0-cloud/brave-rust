//! Keeping the browser up to date, and telling the user about it.

use super::*;
use crate::types::{UpdateStage, UpdateStatus};
use crate::updates::{self, Release, State};

const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Starting the browser is busy enough without this.
const FIRST_LOOK: Duration = Duration::from_secs(15);
const FIRST_COPY: Duration = Duration::from_secs(60);
const LOOK_AGAIN: Duration = Duration::from_secs(60 * 60);
/// GitHub is asked at most this often, however often the browser starts.
const CHECK_EVERY: i64 = 12 * 60 * 60;
const PROGRESS_GAP: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Updates {
    stage: UpdateStage,
    release: Option<Release>,
    checked_at: i64,
    received: u64,
    message: String,
    /// A version that did not start on this PC.
    refused: String,
    is_scheduled: bool,
}

impl Updates {
    /// A newer version has taken the place of this one.
    pub fn is_ready(&self) -> bool {
        self.stage == UpdateStage::Ready
    }
}

impl BrowserApp {
    /// Once per run: notice that this version is new, and start looking for others.
    pub(super) fn schedule_updates(&mut self) {
        if std::mem::replace(&mut self.updates.is_scheduled, true) {
            return;
        }
        let (root, icons) = (self.config.data_dir.clone(), self.icons.clone());
        let load = move || {
            icons.tidy();
            let state = State::load(&root);
            let is_untold = !state.refused.is_empty() && !state.refusal_told;
            if state.last_run != VERSION || is_untold {
                State { last_run: VERSION.to_string(), refusal_told: true, ..state.clone() }.save(&root);
            }
            // This one is on screen, so it works.
            crate::setup::trial::passed();
            crate::setup::correct_listing();
            updates::tidy(&root);
            // The version before this one may still have been closing at first.
            crate::setup::tidy();
            state
        };
        self.work(load, |app, state| {
            app.updates.checked_at = state.checked_at;
            app.push_update_status();
            if !state.refused.is_empty() && !state.refusal_told {
                let message = format!("Version {} did not start, so you have {VERSION} again", state.refused);
                app.emit_to_all(&UiEvent::Toast { message });
            }
            app.updates.refused.clone_from(&state.refused);
            if updates::is_newer(VERSION, &state.last_run) {
                app.emit_to_all(&UiEvent::Updated { version: VERSION.to_string() });
            }
        });
        self.after(FIRST_LOOK, Self::look_for_updates);
        self.after(FIRST_COPY, Self::keep_data_safe);
    }

    fn keep_data_safe(&mut self) {
        self.after(LOOK_AGAIN, Self::keep_data_safe);
        let db = self.config.db_path();
        self.work(move || safety::keep_copy(&db), |_, ()| {});
    }

    /// Quietly, and only as often as is polite.
    fn look_for_updates(&mut self) {
        self.after(LOOK_AGAIN, Self::look_for_updates);
        let is_idle = matches!(self.updates.stage, UpdateStage::Idle | UpdateStage::Current | UpdateStage::Failed);
        if !is_idle || !self.settings.check_updates || self.gaming.is_on {
            return;
        }
        let state = State::load(&self.config.data_dir);
        if updates::is_newer(&state.installed, VERSION) {
            // Setup was faster.
            self.updates.release = state.release;
            self.set_update_stage(UpdateStage::Ready);
        } else if unix_now() - state.checked_at >= CHECK_EVERY {
            self.check_for_updates(false);
        } else {
            self.updates.checked_at = state.checked_at;
            self.release_known(state.release, false);
        }
    }

    /// `asked` is whether the user is waiting for the answer.
    pub(super) fn check_for_updates(&mut self, asked: bool) {
        use UpdateStage as U;
        if matches!(self.updates.stage, U::Checking | U::Downloading | U::Ready) {
            self.push_update_status();
            return;
        }
        if asked {
            self.set_update_stage(U::Checking);
        }
        self.work(updates::latest, move |app, result| match result {
            Ok(release) => {
                app.updates.checked_at = unix_now();
                let root = &app.config.data_dir;
                let state = State {
                    checked_at: app.updates.checked_at,
                    release: Some(release.clone()),
                    ..State::load(root)
                };
                state.save(root);
                app.release_known(Some(release), asked);
            }
            Err(message) => {
                log_info!("looking for updates: {message}");
                if asked {
                    app.updates.message = message;
                    app.set_update_stage(U::Failed);
                }
            }
        });
    }

    fn release_known(&mut self, release: Option<Release>, asked: bool) {
        if matches!(self.updates.stage, UpdateStage::Downloading | UpdateStage::Ready) {
            return; // An answer that was on its way when the update began.
        }
        let newer = release.filter(|r| updates::is_newer(&r.version, VERSION));
        let is_new = newer.is_some();
        self.updates.release = newer;
        self.set_update_stage(if is_new { UpdateStage::Available } else { UpdateStage::Current });
        let was_refused = is_new && self.updates.release.as_ref().is_some_and(|r| r.version == self.updates.refused);
        if is_new && !asked && !was_refused && self.settings.auto_update {
            self.install_update();
        }
    }

    /// The user turned on updating by itself, and a new version is already known.
    pub(super) fn update_if_wanted(&mut self) {
        if self.settings.auto_update && self.updates.stage == UpdateStage::Available {
            self.install_update();
        }
    }

    pub(super) fn install_update(&mut self) {
        let Some(release) = self.updates.release.clone() else {
            return;
        };
        if matches!(self.updates.stage, UpdateStage::Downloading | UpdateStage::Ready) {
            return;
        }
        self.updates.received = 0;
        self.set_update_stage(UpdateStage::Downloading);
        let (root, proxy) = (self.config.data_dir.clone(), self.proxy.clone());
        let version = release.version.clone();
        let fetch = move || {
            let told = Cell::new(Instant::now());
            updates::install(&release, &root, &|received| {
                if told.get().elapsed() >= PROGRESS_GAP {
                    told.set(Instant::now());
                    let _ = proxy.send_event(AppEvent::Run(Box::new(move |app: &mut Self| {
                        app.updates.received = received;
                        app.push_update_status();
                    })));
                }
            })?;
            State { installed: release.version, ..State::load(&root) }.save(&root);
            Ok::<(), String>(())
        };
        self.work(fetch, move |app, result| match result {
            Ok(()) => {
                log_info!("version {version} is in place");
                app.set_update_stage(UpdateStage::Ready);
                // Out of sight, nobody is disturbed by making way for it.
                app.is_done |= app.windows.is_empty() && app.standby.is_some();
            }
            Err(message) => {
                log_error!("the update failed: {message}");
                app.updates.message = message;
                app.set_update_stage(UpdateStage::Failed);
            }
        });
    }

    fn set_update_stage(&mut self, stage: UpdateStage) {
        self.updates.stage = stage;
        self.push_update_status();
    }

    pub(super) fn push_update_status(&self) {
        let updates = &self.updates;
        let release = updates.release.as_ref();
        self.emit_to_all(&UiEvent::UpdateStatus {
            status: UpdateStatus {
                stage: updates.stage,
                version: release.map(|r| r.version.clone()),
                notes: release.map_or_else(|| crate::notes::of(VERSION).to_string(), |r| r.notes.clone()),
                size: release.map_or(0, |r| r.size),
                received: updates.received,
                checked_at: updates.checked_at,
                message: updates.message.clone(),
            },
        });
    }
}
