  // ---------------------------------------------------------------- events from the host

  const named = (tab) => (isNewTab(tab.url) ? { ...tab, title: 'New tab' } : tab);

  /** Everything that depends on which page is shown. */
  function renderPages() {
    renderToolbar();
    renderNtp();
    renderSettingsPage();
    renderInsecure();
    renderPanes();
  }

  function applyTabs(e) {
    const switched = e.active_tab_id !== S.activeId;
    S.tabs = e.tabs.map(named);
    S.groups = e.groups;
    S.splits = e.splits;
    S.activeId = e.active_tab_id;
    S.bookmarked = e.is_current_bookmarked;
    if (switched) {
      if (!drag) closeMenus();
      if (S.activeId !== findTab) closeFind(false);
    }
    renderTabs();
    renderPages();
    renderTabsPanel();
    nameNewGroup();
    if (switched) placeSticky();
    if (rememberIcons()) renderBookmarksBar();
  }

  const handlers = {
    init_state(e) {
      S.isPrivate = e.is_private;
      S.maximized = e.is_maximized;
      S.fullscreen = e.is_fullscreen;
      S.stats = e.stats;
      S.settings = e.settings;
      S.restartNeeded = e.restart_needed;
      S.wallpaperUrl = e.wallpaper_url;
      S.zoom = e.zoom_percent;
      S.commandKeys = e.shortcuts;
      S.panel = e.side_panel;
      S.icons = load(ICONS_KEY, {});
      setText($('data-dir'), e.data_dir);
      setText($('app-version'), `Version ${e.version}${e.is_portable ? ', portable' : ''}`);
      setText($('engine-version'), `WebView2 ${e.engine}`);
      ntpShown = false; // what is there was drawn from an older state
      S.tabs = e.tabs.map(named);
      S.groups = e.groups;
      S.splits = e.splits;
      S.activeId = e.active_tab_id;
      renderWindowState();
      renderSettings();
      renderPanel();
      renderZoom();
      applyTabs(e);
      takeOldLinks();
    },
    tabs_updated: applyTabs,
    tab_updated({ tab, is_current_bookmarked: bookmarked }) {
      if (bookmarked != null) S.bookmarked = bookmarked;
      const at = S.tabs.findIndex((t) => t.id === tab.id);
      if (at < 0) return;
      S.tabs[at] = named(tab);
      const node = nodes.get(tab.id);
      if (node) paintTab(node, S.tabs[at]);
      if (shownIds().includes(tab.id)) renderPages();
      renderTabsPanel();
      if (rememberIcons()) renderBookmarksBar();
    },
    shields_updated(e) {
      S.stats = e.stats;
      const tab = tabById(e.tab_id);
      if (tab) { tab.shields_blocked = e.tab_blocked; if (e.domain) tab.shields_enabled = e.site_enabled; }
      if (e.tab_id === S.activeId) { S.shields = e; renderShields(); }
    },
    stats_updated(e) {
      const before = S.stats.total_blocked;
      S.stats = e.stats;
      renderNtpStats();
      renderShields();
      const reached = [1e6, 5e5, 1e5, 5e4, 1e4, 5000, 1000, 100].find((n) => before < n && n <= S.stats.total_blocked);
      if (reached && S.settings.milestones && !S.isPrivate) toast(`${number(reached)} ads and trackers blocked so far. ${reached < 1000 ? 'Off to a good start.' : 'That is a lot of quiet.'}`);
    },
    autocomplete_results({ query, suggestions: found }) {
      if (!pops.palette.hidden) {
        if (query === paletteInput.value) { showPalette(found); place('palette'); syncOverlays(); }
        return;
      }
      if (document.activeElement !== field || query !== typed) return;
      completeInline(query, found);
      showSuggestions(query, found);
    },
    bookmarks_list(e) { S.bookmarks = e.bookmarks; S.bookmarked = e.is_current_bookmarked; renderBookmarks(); renderBookmarksBar(); renderNtpBookmarks(); renderToolbar(); },
    history_list(e) { S.history = e.entries; renderHistory(); },
    side_panel_changed(e) {
      S.panel = e.panel;
      renderPanel();
      if (e.panel === 'history') $('history-filter').value = '';
      if (e.panel === 'downloads') { $('downloads-filter').value = ''; renderDownloads(); }
      if (e.panel === 'tabs') { $('tabs-filter').value = ''; renderTabsPanel(); $('tabs-filter').focus(); }
    },
    settings_updated(e) { S.settings = e.settings; S.restartNeeded = e.restart_needed; renderSettings(); renderTabs(); },
    window_state_changed(e) { S.maximized = e.is_maximized; renderWindowState(); },
    memory_updated(e) { renderMemory(e.memory); },
    zoom_changed(e) { S.zoom = e.zoom_percent; renderZoom(); },
    fullscreen_changed(e) { S.fullscreen = e.is_fullscreen; renderWindowState(); },
    downloads_list(e) { S.downloads = e.downloads; renderDownloads(); },
    download_finished: downloadFinished,
    extensions_list: renderExtensions,
    ask_install: askInstall,
    tab_history(e) { S.closed = e.closed; S.sessions = e.sessions; renderTabsPanel(); },
    tab_captured: keepShot,
    tab_resources(e) {
      S.resources = e;
      renderTabsPanel();
      if (settingsShown) renderCosts();
    },
    profiles(e) { S.profiles = e.profiles; renderProfiles(); },
    ask_permission: askPermission,
    permission_withdrawn: withdrawPermission,
    site_permissions(e) { S.permissions = e.entries; renderPermissions(); renderShields(); },
    places: showPlaces,
    weather_updated(e) { S.weather = e.weather; S.weatherError = e.error || ''; renderWeather(); },
    passwords_list(e) {
      S.passwords = e.logins;
      S.never = e.never;
      renderPasswords();
      askPageLogins(activeTab(), true);
    },
    passwords_imported: showImport,
    password_revealed(e) { S.revealed.set(e.id, e.password); renderPasswords(); },
    page_logins(e) {
      if (e.tab_id !== S.activeId) return;
      S.pageLogins = e.logins;
      $('btn-passwords').hidden = !e.logins.length;
    },
    login_field: showLoginField,
    ask_save_password: askSave,
    wallpaper_updated(e) {
      S.settings.wallpaper_preset = e.preset;
      S.settings.wallpaper_dim = e.dim;
      S.wallpaperUrl = e.custom_url;
      renderWallpaper();
    },
    open_find_bar: openFind,
    find_result(e) { if (!pops.find.hidden) showFindCount(e.active, e.total); },
    open_command_palette: openPalette,
    ntp_data(e) { S.frequent = e.frequent; S.recent = e.recent; S.restorable = e.restorable_tabs; renderNtpData(); },
    toast(e) { toast(e.message); },
    browsing_data_cleared(e) { toast(e.message); },
    focus_omnibox: focusAddress,
    page_focused: closeMenus,
    popup_blocked({ url }) {
      const site = isWeb(url) && hostOf(url);
      if (site) toast(`A window for ${site} was blocked`, 'Open', () => send('new_tab', { url }));
      else toast('A pop-up window was blocked');
    },
  };

  window.__BRAVE_EVENT__ = (event) => handlers[event.event]?.(event);
  BOOT.forEach(window.__BRAVE_EVENT__);
  booting = false;
  send('ui_ready', { booted: BOOT.length > 0 });
})();
