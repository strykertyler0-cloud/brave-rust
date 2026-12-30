//! The first start: bringing bookmarks over from another browser.

use super::*;
use crate::bookmarks;

impl BrowserApp {
    pub(super) fn list_bookmark_sources(&self, window_id: WindowId) {
        self.work(
            || {
                let (local, roaming) = bookmarks::data_roots();
                bookmarks::sources(&local, &roaming)
            },
            move |app, sources| app.emit_to(window_id, &UiEvent::BookmarkSources { sources }),
        );
    }

    pub(super) fn import_bookmarks(&self, window_id: WindowId, source: String) {
        let id = source.clone();
        self.work(
            move || {
                let (local, roaming) = bookmarks::data_roots();
                let found = bookmarks::read(&local, &roaming, &id);
                let icons = bookmarks::read_icons(&local, &roaming, &id, &found);
                (found, icons)
            },
            move |app, (found, icons)| match app.storage.import_bookmarks(&found) {
                Ok(added) => {
                    let known = found.len() - added;
                    app.take_icons(icons);
                    app.emit_to(window_id, &UiEvent::BookmarksImported { source, added, known });
                    app.bookmarks_changed(window_id);
                }
                Err(e) => {
                    log_error!("bookmarks could not be imported: {e}");
                    app.say(window_id, "The bookmarks could not be saved".to_string());
                }
            },
        );
    }
}
