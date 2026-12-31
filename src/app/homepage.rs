//! The new tab page: visited sites, weather and wallpapers.

use super::*;
use crate::types::{Weather, WeatherPlace};
use crate::weather;
use crate::scenery::{self, Scenery};
use crate::webview::PictureLoader;

const FREQUENT_PAGES: usize = 8;
const RECENT_PAGES: usize = 8;
const WEATHER_LASTS: Duration = Duration::from_secs(20 * 60);

pub struct CachedWeather {
    fetched_at: Instant,
    weather: Weather,
}

impl BrowserApp {
    pub(super) fn push_ntp_data(&self, window_id: WindowId) {
        if let Some(win) = self.windows.get(&window_id) {
            win.emit(&self.ntp_event(win.is_private));
        }
    }

    pub(super) fn ntp_event(&self, is_private: bool) -> UiEvent {
        if is_private {
            UiEvent::NtpData {
                frequent: Vec::new(),
                recent: Vec::new(),
                restorable_tabs: 0,
            }
        } else {
            UiEvent::NtpData {
                frequent: self.storage.list_frequent(FREQUENT_PAGES).unwrap_or_default(),
                recent: self.storage.recent_pages(RECENT_PAGES).unwrap_or_default(),
                restorable_tabs: self.previous_session.iter().map(|w| w.tabs.len()).sum(),
            }
        }
    }

    // ---- Weather -------------------------------------------------------------------

    /// Show the weather for the chosen place, if there is one. Nothing is sent before
    /// the user has picked a place and the section is visible.
    pub(super) fn refresh_weather(&mut self, by_hand: bool) {
        let ntp = &self.settings.ntp;
        let wanted = ntp.sections.iter().any(|s| s.kind == "weather" && s.visible);
        let Some(place) = ntp.weather_place.clone().filter(|_| wanted) else {
            return;
        };
        if let Some(cached) = &self.weather {
            if !by_hand && cached.fetched_at.elapsed() < WEATHER_LASTS {
                self.emit_to_all(&UiEvent::WeatherUpdated {
                    weather: Some(cached.weather.clone()),
                    error: None,
                });
                return;
            }
        }
        let unit = ntp.weather_unit.clone();
        self.work(
            move || (weather::fetch(&place, &unit), place, unit),
            |app, (result, place, unit)| {
                // The place may have changed while the answer was on its way.
                let ntp = &app.settings.ntp;
                if ntp.weather_place.as_ref() != Some(&place) || ntp.weather_unit != unit {
                    return;
                }
                let event = match result {
                    Ok(weather) => {
                        app.weather = Some(CachedWeather {
                            fetched_at: Instant::now(),
                            weather: weather.clone(),
                        });
                        UiEvent::WeatherUpdated {
                            weather: Some(weather),
                            error: None,
                        }
                    }
                    Err(e) => UiEvent::WeatherUpdated {
                        weather: None,
                        error: Some(e),
                    },
                };
                app.emit_to_all(&event);
            },
        );
    }

    pub(super) fn find_place(&self, window_id: WindowId, query: String) {
        self.work(
            move || (weather::find_places(&query), query),
            move |app, (found, query): (Result<Vec<WeatherPlace>, String>, String)| {
                let places = found.unwrap_or_else(|e| {
                    app.say(window_id, e);
                    Vec::new()
                });
                app.emit_to(window_id, &UiEvent::Places { query, places });
            },
        );
    }

    // ---- Wallpapers ----------------------------------------------------------------

    pub(super) fn picture_loader(&self) -> PictureLoader {
        let (config, icons) = (self.config.clone(), self.icons.clone());
        let file = Arc::clone(&self.shared_wallpaper_file);
        let scenery = Scenery::new(&config.data_dir);
        Arc::new(move |uri| {
            if uri.contains(scenery::ROUTE) {
                return scenery.load(uri).map(|picture| ("image/jpeg", picture));
            }
            if !webview::is_wallpaper_route(uri) {
                return icons.load(uri).map(|(kind, bytes)| (kind, bytes.to_vec()));
            }
            let name = file.read().ok()?.clone()?;
            config.load_custom_wallpaper(&name)
        })
    }

    pub(super) fn wallpaper_event(&self) -> UiEvent {
        UiEvent::WallpaperUpdated {
            preset: self.settings.wallpaper_preset.clone(),
            custom_url: self.wallpaper_url(),
            dim: self.settings.wallpaper_dim,
        }
    }

    pub(super) fn wallpaper_url(&self) -> Option<String> {
        let version = self.wallpaper_version;
        let file = self.settings.custom_wallpaper_file.as_ref();
        file.map(|_| format!("/wallpaper?v={version}"))
    }

    pub(super) fn upload_wallpaper(&mut self, window_id: WindowId, data_base64: &str) {
        match self.config.save_custom_wallpaper(data_base64) {
            Ok(name) => {
                self.wallpaper_version += 1;
                let patch = serde_json::json!({
                    "custom_wallpaper_file": name, "wallpaper_preset": "custom"
                });
                self.update_settings(window_id, &patch);
                // A second picture can get the same file name.
                self.emit_to_all(&self.wallpaper_event());
            }
            Err(e) => {
                log_error!("a wallpaper was rejected: {e}");
                self.say(window_id, "That picture could not be used. Try a PNG, JPEG or WebP.");
            }
        }
    }
}
