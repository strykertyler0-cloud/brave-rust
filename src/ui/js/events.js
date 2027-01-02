  // ---------------------------------------------------------------- events from the host

  const named = (tab) => (isNewTab(tab.url) ? { ...tab, title: 'New tab' } : tab);

  /** Everything that depends on which page is shown. */
  function renderPages() {
    renderPage();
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
      closeMenus();
      if (S.activeId !== findTab) closeFind(false);
    }
    renderPages();
    renderTabsPanel();
    nameNewGroup();
    if (switched) placeSticky();
  }

  /** A button of the bar opens something of this page, or closes it again. */
  const fromBar = {
    menu: openMenu,
    shields() { if (pops.shields.hidden) openBlocked(false); togglePop('shields'); },
    zoom: () => togglePop('zoom'),
    extensions: openExtensions,
    logins: openLogins,
    downloads: openDownloads,
    performance: openPerformance,
    split: ({ x, y }) => toggleMenu('split', () => splitMenu(x, y)),
    engine: ({ x, y }) => toggleMenu('engine', () => engineMenu(() => send('focus_address'), x, y)),
    tab: (e) => tabMenu(e.tab_id, e.x, e.y),
    group: (e) => groupMenu(e.group_id, e.x, e.y),
    extension(e) { const x = S.extensions.find((x) => x.id === e.id); if (x) extensionMenu(x, e.x, e.y); },
  };
  const toggleMenu = (owner, open) => { if (!pops.tab.hidden && menuOf === owner) closePop('tab'); else open(); };

  const handlers = {
    bar_layout(e) {
      S.bar = e;
      if (!S.tabs.length) return; // the first state comes next
      renderPanes();
      for (const name of ANCHORED) if (!pops[name].hidden) { place(name); syncOverlays(); }
      placeSticky();
      nameNewGroup();
    },
    bar_pressed(e) { fromBar[e.name]?.(e); },
    bar_touched: closeMenus,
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
      if (document.activeElement !== $('ntp-input') || query !== typed) return;
      completeInline(query, found);
      showSuggestions(query, found);
    },
    bookmarks_list(e) { S.bookmarks = e.bookmarks; S.bookmarked = e.is_current_bookmarked; renderBookmarks(); renderNtpBookmarks(); },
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
    settings_updated(e) { S.settings = e.settings; S.restartNeeded = e.restart_needed; renderSettings(); renderTabsPanel(); },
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
    open_shields() { if (isWeb(activeTab()?.url)) { fromBar.shields(); if (!pops.shields.hidden) $('shields-level').querySelector('[aria-checked="true"]')?.focus(); } },
    find_result(e) { if (!pops.find.hidden) showFindCount(e.active, e.total); },
    open_command_palette: openPalette,
    open_performance: openPerformance,
    programs(e) { made.settings?.offerPrograms(e.programs); },
    ntp_data(e) { S.frequent = e.frequent; S.recent = e.recent; S.restorable = e.restorable_tabs; renderNtpData(); },
    toast(e) { toast(e.message); },
    browsing_data_cleared(e) { toast(e.message); },
    pose_over() { root.dataset.first = 'show'; },
    /** Pressed while the window showed only its picture. */
    early_press({ x, y }) { document.elementFromPoint(x / devicePixelRatio, y / devicePixelRatio)?.closest('button, a')?.click(); },
    page_focused: closeMenus,
    popup_blocked({ url }) {
      const site = isWeb(url) && hostOf(url);
      if (site) toast(`A window for ${site} was blocked`, 'Open', () => send('new_tab', { url }));
      else toast('A pop-up window was blocked');
    },
  };

  /** The next start shows this window at once, as a picture without what changes by itself. */
  function pose() {
    if (root.dataset.first !== 'pose') return;
    const isPlain = ntpShown && S.tabs.length === 1 && S.panel === 'none' && !typed && Object.values(pops).every((el) => el.hidden);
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
