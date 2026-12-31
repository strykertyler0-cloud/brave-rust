  // ---------------------------------------------------------------- events from the host

  const named = (tab) => (isNewTab(tab.url) ? { ...tab, title: 'New tab' } : tab);

  /** Everything that depends on which page is shown. */
  function renderPages() {
    renderToolbar();
    renderAddThis();
    renderNtp();
    renderOwnPages();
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
      leaveAddress(); // What was typed belonged to the other tab.
      if (!drag) closeMenus();
      if (S.activeId !== findTab) closeFind(false);
    }
    renderTabs();
    renderPages();
    renderTabsPanel();
    nameNewGroup();
    if (switched) placeSticky();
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
      S.icons = e.site_icons;
      iconsBelow = null;
      Object.assign(S, { dataDir: e.data_dir, version: e.version, isPortable: e.is_portable, engine: e.engine });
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
      adoptIcons();
      setTimeout(noticeOldEngine, ENGINE_NOTICE_MS);
      setTimeout(offerMotion, 2500);
    },
    icon_kept({ host, icon }) { takeIcon(host, icon); },
    site_icons(e) { takeIcons(e.icons); },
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
    },
    shields_updated(e) {
      S.stats = e.stats;
      const tab = tabById(e.tab_id);
      if (tab) { tab.shields_blocked = e.tab_blocked; if (e.domain) tab.shields_enabled = e.level !== 'off'; }
      if (e.tab_id === S.activeId) { S.shields = e; renderShields(); }
    },
    blocked_hosts(e) { if (e.tab_id === S.activeId) renderBlocked(e.hosts); },
    gaming(e) { S.gaming = e; renderGaming(); },
    bookmark_sources(e) { made.welcome?.showSources(e.sources); },
    bookmarks_imported(e) { made.welcome?.showImported(e); },
    filter_lists(e) { S.lists = e; made.settings?.renderLists(); },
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
    history_list(e) { made.history?.receive(e); },
    privacy_reported(e) { made.privacy?.receive(e); },
    site_reported(e) { made.privacy?.receiveSite(e); },
    site_cookies(e) { made.privacy?.receiveCookies(e); },
    cookie_sites(e) { made.privacy?.receiveCookieSites(e); },
    history_changed() { made.history?.changed(); },
    update_status(e) { showUpdate(e.status); },
    updated(e) { toast(`Brave Rust is now version ${e.version}`, 'See what is new', () => openSettings('about')); },
    default_browser(e) { S.isDefault = e.is_default; made.settings?.renderDefault(); },
    side_panel_changed(e) {
      S.panel = e.panel;
      renderPanel();
      if (e.panel === 'tabs') { $('tabs-filter').value = ''; renderTabsPanel(); $('tabs-filter').focus(); }
    },
    settings_updated(e) { S.settings = e.settings; S.restartNeeded = e.restart_needed; renderSettings(); renderTabs(); },
    window_state_changed(e) { S.maximized = e.is_maximized; renderWindowState(); },
    memory_updated(e) { S.memory = e.memory; made.settings?.showMemory(); },
    zoom_changed(e) { S.zoom = e.zoom_percent; renderZoom(); },
    fullscreen_changed(e) { S.fullscreen = e.is_fullscreen; renderWindowState(); },
    downloads_list(e) { takeDownloads(e.downloads); },
    download_finished: downloadFinished,
    download_hashed: downloadHashed,
    extensions_list: renderExtensions,
    ask_install: askInstall,
    store_offers(e) { made.extensions?.receive(e); },
    tab_history(e) { S.closed = e.closed; S.sessions = e.sessions; renderTabsPanel(); },
    tab_captured: keepShot,
    tab_resources(e) {
      S.resources = e;
      takeCosts();
      renderTabsPanel();
      if (shownPages().has('settings')) made.settings.renderCosts();
    },
    former_profiles(e) { S.former = e.profiles; made.settings?.renderFormer(); },
    ask_permission: askPermission,
    permission_withdrawn: withdrawPermission,
    site_permissions(e) { S.permissions = e.entries; made.settings?.renderPermissions(); made.privacy?.renderMay(); renderShields(); },
    places: showPlaces,
    weather_updated(e) { S.weather = e.weather; S.weatherError = e.error || ''; renderWeather(); },
    passwords_list(e) {
      S.passwords = e.logins;
      S.never = e.never;
      made.settings?.renderNever();
      made.passwords?.listed();
      askPageLogins(activeTab(), true);
    },
    passwords_imported(e) { made.passwords?.showImport(e); },
    password_checkup(e) { made.passwords?.checked(e); },
    password_generated(e) { made.passwords?.generated(e); },
    password_revealed(e) { made.passwords?.reveal(e); },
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
      renderControls();
    },
    open_find_bar: openFind,
    find_again(e) { findAgain(e.forward); },
    open_shields() { if (!$('btn-shields').hidden) { $('btn-shields').click(); if (!pops.shields.hidden) $('shields-level').querySelector('[aria-checked="true"]')?.focus(); } },
    find_result(e) { if (!pops.find.hidden) showFindCount(e.active, e.total); },
    open_command_palette: openPalette,
    open_performance: openPerformance,
    programs(e) { made.settings?.offerPrograms(e.programs); },
    ntp_data(e) { S.frequent = e.frequent; S.recent = e.recent; S.restorable = e.restorable_tabs; renderNtpData(); },
    toast(e) { toast(e.message); },
    browsing_data_cleared(e) { toast(e.message); },
    focus_omnibox: focusAddress,
    pose_over() { root.dataset.first = 'show'; },
    early_input: takeEarly,
    page_focused() {
      if (onPage()) leaveAddress(); else pageIsAhead = true;
      closeMenus();
    },
    popup_blocked({ url }) {
      const site = isWeb(url) && hostOf(url);
      if (site) toast(`A window for ${site} was blocked`, 'Open', () => send('new_tab', { url }));
      else toast('A pop-up window was blocked');
    },
  };

  /** What was typed and pressed while the window showed only its picture. */
  function takeEarly({ text, is_sent: isSent, press }) {
    if (text) {
      omni.focus({ preventScroll: true });
      document.execCommand('insertText', false, text);
      if (isSent) { send('navigate', { input: omni.value }); leaveAddress(); }
    } else if (press) {
      const at = [press[0] / devicePixelRatio, press[1] / devicePixelRatio];
      document.elementFromPoint(...at)?.closest('button, a')?.click();
    }
  }

  /** The next start shows this window at once, as a picture without what changes by itself. */
  function pose() {
    if (root.dataset.first !== 'pose') return;
    const isPlain = ntpShown && S.tabs.length === 1 && S.panel === 'none' && !typed && document.activeElement === omni && Object.values(pops).every((el) => el.hidden);
    if (!isPlain) { root.dataset.first = 'show'; return; }
    requestAnimationFrame(() => requestAnimationFrame(() => send('posed')));
    // Whatever happens to the picture, the time has to be there.
    setTimeout(() => { root.dataset.first = 'show'; }, 1500);
  }

  window.__BRAVE_EVENT__ = (event) => handlers[event.event]?.(event);
  BOOT.forEach(window.__BRAVE_EVENT__);
  booting = false;
  // With its background if that is quick, or it would show up a moment later.
  Promise.race([paperShown, new Promise((done) => { setTimeout(done, 150); })]).then(() => {
    send('ui_ready', { booted: BOOT.length > 0 });
    Promise.all([paperShown, document.fonts.ready]).then(() => setTimeout(pose, 350));
  });
})();
