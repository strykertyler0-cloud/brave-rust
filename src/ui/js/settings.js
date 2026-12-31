  // ---------------------------------------------------------------- settings

  /** Groups of `[section, icon, label]`, in the order of the page. */
  const SETTINGS_NAV = [
    ['', [['overview', 'i-home', 'Overview']]],
    ['Look and feel', [
      ['appearance', 'i-brush', 'Appearance'], ['newtab', 'i-image', 'New tab page'], ['tabs', 'i-tabs-side', 'Tabs'],
      ['startup', 'i-exit', 'On startup'], ['search', 'i-search', 'Search engine'], ['shortcuts', 'i-keyboard', 'Keyboard shortcuts'],
    ]],
    ['Privacy', [
      ['privacy', 'i-shield', 'Shields and privacy'], ['security', 'i-lock', 'Security'], ['permissions', 'i-camera', 'Site permissions'],
      ['data', 'i-trash', 'Browsing data'], ['passwords', 'i-key', 'Passwords'],
    ]],
    ['This browser', [
      ['downloads', 'i-download', 'Downloads'], ['performance', 'i-gauge', 'Performance'], ['about', 'i-info', 'About and updates'],
    ]],
  ];
  const SECTIONS = SETTINGS_NAV.flatMap(([, list]) => list);
  // Sections that were renamed; old addresses still work.
  const MOVED = { shields: 'privacy' };

  const windowsIsCalm = matchMedia('(prefers-reduced-motion: reduce)');
  const renderMotion = () => { root.dataset.calm = S.settings.motion === 'system' ? windowsIsCalm.matches : S.settings.motion === 'off'; };
  windowsIsCalm.onchange = renderMotion;
  /** Many turn the effects of Windows off for speed, and then wonder why nothing moves here. */
  const MOTION_KEY = 'brave_rust_motion_offered';
  let offersMotion = false;
  function offerMotion() {
    if (S.isPrivate || S.settings.motion !== 'system' || !windowsIsCalm.matches || load(MOTION_KEY, false)) return;
    store(MOTION_KEY, true);
    toast('Animations are off in Windows, so they are here', 'Turn on here', () => pushSettings({ motion: 'on' }), 20000);
    offersMotion = true;
  }

  let look = '';
  /** What a setting changes outside the settings page, which draws itself once it is open. */
  function renderSettings() {
    const s = S.settings;
    const now = [s.look, s.theme, s.accent, s.own_accent, s.tint, s.corners].join();
    const isNew = look && look !== now;
    look = now;
    // One look fades into the other, instead of everything changing color at once.
    if (isNew && !booting && !isCalm() && !document.hidden) document.startViewTransition(paintSettings).finished.catch(() => {});
    else paintSettings();
  }
  function paintSettings() {
    const s = S.settings;
    if (offersMotion && s.motion !== 'system') { offersMotion = false; closePop('toast'); }
    root.dataset.look = s.look;
    root.dataset.theme = S.isPrivate ? 'dark' : s.theme;
    root.dataset.accent = s.accent;
    root.dataset.tint = s.tint;
    renderMotion();
    if (root.dataset.corners !== s.corners) { root.dataset.corners = s.corners; cssPixels = {}; }
    if (s.own_accent) {
      root.style.setProperty('--own-light', s.own_accent[0]);
      root.style.setProperty('--own-dark', s.own_accent[1]);
    }
    $('btn-home').hidden = !s.show_home;
    root.dataset.layout = s.tab_layout;
    root.dataset.collapsed = s.sidebar_collapsed;
    root.dataset.bookmarks = s.show_bookmarks_bar;
    renderKeyHints();
    relabel($('btn-sidebar'), s.sidebar_collapsed ? 'Expand sidebar' : 'Collapse sidebar');
    if (document.activeElement !== omni || !(onPage() || typed)) showAddress(); else renderAddressIcon();
    renderExtensionButtons();
    renderWallpaper();
    if (ntpShown) renderNtpSections();
    renderNtpStats();
    renderControls();
    renderPanes();
    placeSticky();
  }

  /** Settings that need no code of their own: the markup names them. */
  function bindControls(within) {
    for (const box of all('.looks[data-setting]', within)) {
      box.append(...Object.entries(LOOKS).map(([id, name]) => h('button', { type: 'button', role: 'radio', 'data-value': id }, h('i', { class: 'mini', 'data-look': id }), name)));
    }
    for (const box of all('.swatches[data-setting]', within)) {
      box.append(h('button', { type: 'button', role: 'radio', 'data-value': 'look', title: 'The color of the theme', 'aria-label': 'The color of the theme' }));
      box.append(...Object.keys(COLORS).map((id) => h('button', { type: 'button', role: 'radio', 'data-value': id, 'data-color': id, title: COLORS[id], 'aria-label': COLORS[id] })));
    }
    for (const group of all('[data-setting]', within)) {
      group.addEventListener('click', (e) => {
        const btn = e.target.closest('[data-value]');
        if (btn) pushSettings({ [group.dataset.setting]: btn.dataset.value });
      });
    }
    for (const toggle of all('[data-toggle]', within)) {
      toggle.onclick = () => pushSettings({ [toggle.dataset.toggle]: !S.settings[toggle.dataset.toggle] });
    }
    for (const select of all('[data-select]', within)) {
      select.onchange = () => pushSettings({ [select.dataset.select]: 'number' in select.dataset ? Number(select.value) : select.value });
    }
    for (const box of all('[data-list]', within)) {
      box.onchange = () => {
        const rest = (S.settings[box.dataset.list] || []).filter((v) => v !== box.value);
        pushSettings({ [box.dataset.list]: box.checked ? [...rest, box.value] : rest });
      };
    }
  }

  /** The controls on screen: those of the settings page and of the drawer on the new tab page. */
  function renderControls() {
    const s = S.settings;
    for (const within of [shownPages().has('settings') && $('settings'), shownPages().has('welcome') && $('welcome'), drawerOpen && $('ntp-drawer')]) {
      if (!within) continue;
      for (const group of all('[data-setting]', within)) {
        for (const btn of group.children) btn.setAttribute('aria-checked', btn.dataset.value === s[group.dataset.setting]);
      }
      for (const own of all('.swatches [data-value="look"]', within)) own.dataset.look = s.look;
      for (const toggle of all('[data-toggle]', within)) toggle.setAttribute('aria-checked', !!s[toggle.dataset.toggle]);
      for (const select of all('[data-select]', within)) {
        const value = String(s[select.dataset.select]);
        // A value from an older version that is not in the list any more is shown as it is.
        if (![...select.options].some((o) => o.value === value)) select.append(h('option', { value }, value));
        select.value = value;
      }
      for (const box of all('[data-list]', within)) box.checked = (s[box.dataset.list] || []).includes(box.value);
    }
    if (shownPages().has('settings')) made.settings.renderControls();
    if (built.has('ntp-controls')) renderNtpControls();
  }

  function toggleAwake(url) {
    const site = hostOf(url), sites = S.settings.awake_sites || [];
    const isAwake = sites.includes(site);
    pushSettings({ awake_sites: isAwake ? sites.filter((s) => s !== site) : [...sites, site] });
    toast(isAwake ? `Tabs from ${site} can sleep again` : `Tabs from ${site} stay awake`);
  }
  PAGES.settings = () => {
    buildNtpControls();
    bindControls($('settings'));

    // Navigation
    $('settings-nav').append(...SETTINGS_NAV.flatMap(([group, list]) => [
      group && h('h2', null, group),
      ...list.map(([section, icon, label]) => h('button', { type: 'button', 'data-section': section }, svg(icon), h('span', null, label))),
    ]).filter(Boolean));
    $('settings-nav').addEventListener('click', (e) => {
      const btn = e.target.closest('[data-section]');
      if (btn) goTo(btn.dataset.section);
    });
    function goTo(section) {
      $('settings-filter').value = '';
      send('navigate', { input: `${SETTINGS}/${section}` });
      render();
    }

    // The last swatch is the user's own color.
    $('own-accent').oninput = (e) => {
      const [light, dark] = accentPair(e.target.value);
      root.style.setProperty('--own-light', light);
      root.style.setProperty('--own-dark', dark);
      root.dataset.accent = 'own';
    };
    $('own-accent').onchange = (e) => pushSettings({ accent: 'own', own_accent: accentPair(e.target.value) });
    /** `color` made dark enough for light windows, and light enough for dark ones. */
    function accentPair(color) {
      const parts = (hex) => [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16));
      const light = (rgb) => rgb.map((v) => (v / 255) ** 2.2).reduce((sum, v, i) => sum + v * [0.2126, 0.7152, 0.0722][i], 0);
      const contrast = (a, b) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
      const until = (toward, behind) => {
        let rgb = parts(color);
        for (let i = 0; i < 40 && contrast(light(rgb), light(parts(behind))) < 4.6; i++) rgb = rgb.map((v) => v + (toward - v) * 0.08);
        return `#${rgb.map((v) => Math.round(v).toString(16).padStart(2, '0')).join('')}`;
      };
      return [until(0, '#eeeef2'), until(255, '#33333c')];
    }
    for (const select of all('.engines')) {
      select.append(...Object.entries(ENGINES).map(([id, name]) => h('option', { value: id }, id === 'custom' ? 'Custom address' : name)));
    }

    function showMotion() {
      setText($('motion-hint'), S.settings.motion === 'system' && windowsIsCalm.matches ? 'Windows has animation effects turned off, so there are none here either' : 'Menus, tabs and pages glide into place');
    }
    function renderOwnControls() {
      renderOwnFilters();
      showMotion();
      showGaming();
      const s = S.settings;
      $('own-accent').value = s.own_accent?.[0] || '#4550d6';
      $('own-accent').parentElement.classList.toggle('chosen', s.accent === 'own');
      const kind = s.search_engine?.kind || 'google';
      $('search-engine').value = kind;
      $('search-engine-use').setAttribute('href', `#${engineMark(kind)}`);
      $('search-custom').hidden = kind !== 'custom';
      if (document.activeElement !== $('search-custom-url')) $('search-custom-url').value = s.search_engine?.url_template || '';
      $('restart-note').hidden = !S.restartNeeded;
      $('narrow-row').hidden = s.tab_layout !== 'vertical';
      $('auto-update-row').hidden = !s.check_updates;
      renderSearchWords();
      renderStartupPages();
      renderAwakeSites();
      renderDownloadFolder();
      renderDns();
      renderPermissionDefaults();
      renderShortcutList();
      renderOverview();
      renderZoom();
    }
    $('btn-privacy-report').onclick = () => openBuiltin('privacy');
    $('btn-restart').onclick = () => send('restart_browser');
    $('set-default-zoom-reset').onclick = () => send('set_zoom', { delta: 0 });
    $('set-zoom-out').onclick = () => send('set_zoom', { delta: -10 });
    $('set-zoom-in').onclick = () => send('set_zoom', { delta: 10 });

    // Overview: what is worth knowing, each with the way to change it
    function renderOverview() {
      const news = updateNews();
      const count = S.passwords.length;
      const rows = [
        ['i-info', news.title, news.text, 'about'],
        S.isDefault != null && ['i-globe', S.isDefault ? 'Your default browser' : 'Not your default browser', S.isDefault ? 'Links in other programs open here' : 'Links in other programs open somewhere else', 'about'],
        ['i-shield', { off: 'Shields are off', standard: 'Shields are up', strict: 'Shields are up, and strict' }[S.settings.shields_level], `${plural(S.stats.total_blocked, 'ad or tracker', 'ads and trackers')} blocked so far`, 'privacy'],
        ['i-key', count ? `${plural(count, 'saved password', 'saved passwords')}` : 'No saved passwords', count ? 'Encrypted with your Windows account' : 'You can import them from Brave', 'passwords'],
        ['i-gauge', S.memory ? `${megabytes(S.memory.total_private_mb)} of memory in use` : 'Memory', S.memory ? `${plural(S.memory.active_tabs, 'tab', 'tabs')} awake, ${number(S.memory.suspended_tabs + S.memory.unloaded_tabs)} asleep` : '', 'performance'],
      ].filter(Boolean);
      $('overview-list').replaceChildren(...rows.map(([icon, title, text, section]) => h('li', null,
        h('button', { class: 'entry', type: 'button', onclick: () => goTo(section) },
          h('span', { class: 'icon' }, svg(icon)),
          h('span', { class: 'text' }, h('span', null, title), h('small', null, text)), svg('i-next')))));
    }

    // Search
    $('search-engine').onchange = (e) => {
      const kind = e.target.value;
      if (kind === 'custom') { $('search-custom').hidden = false; $('search-custom-url').focus(); }
      else pushSettings({ search_engine: { kind } });
    };
    const isSearchAddress = (url) => isWeb(url) && url.includes('{query}');
    $('search-custom').onsubmit = (e) => {
      e.preventDefault();
      const template = $('search-custom-url').value.trim();
      if (!isSearchAddress(template)) { toast('Enter an address that contains {query}'); return; }
      pushSettings({ search_engine: { kind: 'custom', url_template: template } });
      toast('Search engine saved');
    };
    function renderSearchWords() {
      const words = S.settings.search_keywords || [];
      $('keyword-list').replaceChildren(...words.map((k) => h('li', null,
        h('span', { class: 'entry' }, h('code', { class: 'word' }, k.keyword), h('span', { class: 'text' }, h('span', null, k.name), h('small', null, k.url))),
        removeButton(`Remove ${k.name}`, () => pushSettings({ search_keywords: words.filter((x) => x !== k) })))));
    }
    $('keyword-form').onsubmit = (e) => {
      e.preventDefault();
      const keyword = $('keyword-word').value.trim().toLowerCase();
      const url = $('keyword-url').value.trim();
      if (!keyword || /\s/.test(keyword)) { toast('Choose a short word without spaces'); return; }
      if (!isSearchAddress(url)) { toast('Enter an address that contains {query}'); return; }
      const rest = (S.settings.search_keywords || []).filter((k) => k.keyword !== keyword);
      pushSettings({ search_keywords: [...rest, { keyword, name: hostOf(url), url }] });
      $('keyword-form').reset();
    };

    // Startup
    function renderStartupPages() {
      const pages = S.settings.startup_pages || [];
      $('startup-pages').hidden = S.settings.startup_mode !== 'pages';
      $('startup-list').replaceChildren(...pages.map((url, i) => h('li', null,
        h('span', { class: 'entry' }, siteIcon(url), h('span', { class: 'text' }, h('span', null, shortUrl(url)))),
        removeButton('Remove', () => pushSettings({ startup_pages: pages.filter((_, at) => at !== i) })))));
    }
    $('startup-form').onsubmit = (e) => {
      e.preventDefault();
      const url = typedAddress($('startup-url').value.trim());
      if (!url) { toast('Enter the address of a website'); return; }
      pushSettings({ startup_pages: [...(S.settings.startup_pages || []), url] });
      $('startup-form').reset();
    };
    $('btn-startup-current').onclick = () => {
      const urls = [...new Set(S.tabs.map((t) => t.url).filter(isWeb))].slice(0, 12);
      if (urls.length) pushSettings({ startup_pages: urls }); else toast('No website is open');
    };

    // Downloads
    function renderDownloadFolder() {
      const dir = S.settings.download_dir;
      setText($('download-dir'), dir || 'Your Downloads folder');
      $('btn-download-dir-reset').hidden = !dir;
    }
    $('btn-download-dir').onclick = () => send('pick_download_dir');
    $('btn-download-dir-reset').onclick = () => pushSettings({ download_dir: null });

    // Browsing data
    $('clear-form').onsubmit = (e) => {
      e.preventDefault();
      const picked = { clear_history: $('clear-history').checked, clear_cache: $('clear-cache').checked, clear_cookies: $('clear-cookies').checked };
      if (!Object.values(picked).some(Boolean)) { toast('Choose what to delete first'); return; }
      const hours = Number($('clear-range').value) || null;
      send('delete_browsing_data', { ...picked, hours });
    };

    // Privacy and security
    function renderDns() {
      const custom = S.settings.dns_provider === 'custom';
      $('dns-custom').hidden = !custom;
      if (document.activeElement !== $('dns-custom-url')) $('dns-custom-url').value = S.settings.dns_custom || '';
    }
    $('dns-custom').onsubmit = (e) => {
      e.preventDefault();
      const url = $('dns-custom-url').value.trim();
      if (!url.startsWith('https://') || !parseUrl(url)) { toast('Enter an address that starts with https://'); return; }
      pushSettings({ dns_custom: url });
    };

    const blockedKinds = () => S.settings.blocked_permissions || [];
    const permissionDefaults = Object.entries(PERMISSIONS).map(([kind, [icon, label]]) => {
      const select = h('select', { class: 'field', 'aria-label': label }, h('option', { value: 'ask' }, 'Sites can ask'), h('option', { value: 'block' }, 'Always block'));
      select.onchange = () => pushSettings({ blocked_permissions: select.value === 'block' ? [...blockedKinds(), kind] : blockedKinds().filter((k) => k !== kind) });
      $('permission-defaults').append(h('li', null, h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg(icon)), h('span', { class: 'text' }, h('span', null, label))), select));
      return [kind, select];
    });
    function renderPermissionDefaults() {
      for (const [kind, select] of permissionDefaults) select.value = blockedKinds().includes(kind) ? 'block' : 'ask';
    }
    function renderPermissions() {
      const sites = new Map();
      for (const p of S.permissions) sites.set(p.origin, [...(sites.get(p.origin) || []), p]);
      $('permission-list').replaceChildren(...[...sites].flatMap(([origin, list]) => list.map((p, i) => h('li', null,
        h('span', { class: 'entry' }, i ? h('span', { class: 'icon' }) : siteIcon(origin),
          h('span', { class: 'text' }, h('span', null, i ? '' : shortUrl(origin)), h('small', null, PERMISSIONS[p.kind]?.[1] || p.kind))),
        permissionSelect(p)))));
      $('permission-empty').hidden = S.permissions.length > 0;
    }

    // Keyboard shortcuts
    const CODE_NAMES = { Equal: 'Plus', NumpadAdd: 'Plus', NumpadSubtract: 'Minus', ArrowLeft: 'Left', ArrowRight: 'Right', ArrowUp: 'Up', ArrowDown: 'Down' };
    const NAMED = ['Tab', 'Space', 'PageUp', 'PageDown', 'End', 'Home', 'Insert', 'Delete', 'Comma', 'Minus', 'Period', 'Slash'];
    let recording = null;

    /** The combination of a key press as `shortcuts.rs` spells it, '' while incomplete. */
    function keysFrom(e) {
      const key = /^Key[A-Z]$/.test(e.code) ? e.code[3] : /^(Digit|Numpad)\d$/.test(e.code) ? e.code.at(-1)
        : /^F([1-9]|1[0-2])$/.test(e.code) ? e.code : CODE_NAMES[e.code] || (NAMED.includes(e.code) ? e.code : '');
      return key && [e.ctrlKey && 'Ctrl', e.shiftKey && 'Shift', e.altKey && 'Alt', key].filter(Boolean).join('+');
    }
    function keysProblem(keys) {
      const parts = keys.split('+');
      const key = parts.at(-1);
      const [ctrl, shift, alt] = ['Ctrl', 'Shift', 'Alt'].map((m) => parts.includes(m));
      const f = /^F\d+$/.test(key);
      if (ctrl && alt) return 'Ctrl and Alt together type letters on many keyboards';
      if (!ctrl && !alt && !f) return 'Hold Ctrl or Alt as well';
      if (ctrl && !shift && 'ACVXYZ'.includes(key)) return 'That one is needed for editing text';
      if (ctrl && !shift && /^[1-8]$/.test(key)) return 'Ctrl+1 to Ctrl+8 switch tabs';
      return '';
    }

    /** The command that starts each part of the list, and the name of the part. */
    const SHORTCUT_PARTS = { new_tab: 'Tabs', new_window: 'Windows', address_bar: 'Find your way', back: 'Pages', bookmark: 'Your things' };
    function renderShortcutList() {
      const own = S.settings.shortcuts || {};
      $('shortcut-list').replaceChildren(...S.commandKeys.flatMap(([id, label]) => {
        const keys = keysOf(id);
        const field = h('button', { class: 'keys', type: 'button', title: 'Click, then press the new keys', 'aria-label': `Keys for ${label}` },
          ...(recording === id ? ['Press keys…'] : keys.length ? keys.map((k) => h('kbd', null, showKeys(k))) : ['None']));
        field.onclick = () => (recording === id ? stopRecording() : startRecording(id));
        if (recording === id) field.classList.add('recording');
        const row = h('li', null, h('span', { class: 'entry' }, h('span', { class: 'text' }, h('span', null, label))),
          id in own && iconButton('i-undo', 'Use the default', () => {
            const { [id]: _, ...rest } = own;
            pushSettings({ shortcuts: rest });
          }),
          keys.length > 0 && iconButton('i-close', 'Remove these keys', () => pushSettings({ shortcuts: { ...own, [id]: '' } })), field);
        return id in SHORTCUT_PARTS ? [h('li', { class: 'part' }, h('h3', null, SHORTCUT_PARTS[id])), row] : [row];
      }));
      $('btn-shortcuts-reset').hidden = !Object.keys(own).length;
    }
    function startRecording(id) {
      recording = id;
      send('record_keys', { on: true });
      renderShortcutList();
    }
    function stopRecording() {
      if (!recording) return;
      recording = null;
      send('record_keys', { on: false });
      renderShortcutList();
    }
    addEventListener('blur', stopRecording);
    addEventListener('keydown', (e) => {
      if (!recording) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === 'Escape') { stopRecording(); return; }
      const keys = keysFrom(e);
      if (!keys) return;
      const problem = keysProblem(keys);
      if (problem) { toast(problem); return; }
      const own = { ...S.settings.shortcuts };
      const label = (id) => S.commandKeys.find(([known]) => known === id)[1];
      const before = S.commandKeys.map(([id]) => id).find((id) => id !== recording && keysOf(id).includes(keys));
      if (before && before in own) own[before] = '';
      own[recording] = keys;
      if (before) toast(`${showKeys(keys)} no longer runs “${label(before)}”`);
      stopRecording();
      pushSettings({ shortcuts: own });
    }, true);
    $('btn-shortcuts-reset').onclick = () => pushSettings({ shortcuts: {} });

    // Performance
    $('btn-sleep').onclick = () => send('sleep_inactive_tabs');
    function renderAwakeSites() {
      const sites = S.settings.awake_sites || [];
      $('awake-hint').textContent = sites.length ? 'They keep running in the background, so they use more memory' : 'None yet. Right-click a tab to add its site';
      $('awake-list').replaceChildren(...sites.map((site) => h('li', null,
        h('span', { class: 'entry' }, siteIcon(`https://${site}/`), h('span', { class: 'text' }, h('span', null, site))),
        removeButton('Remove', () => pushSettings({ awake_sites: sites.filter((s) => s !== site) })))));
    }
    function showMemory() {
      const m = S.memory;
      if (!m) return;
      setText($('mem-private'), megabytes(m.total_private_mb));
      setText($('mem-active'), number(m.active_tabs));
      setText($('mem-asleep'), number(m.suspended_tabs + m.unloaded_tabs));
      renderOverview();
    }
    function showGaming() {
      const { is_on: on, is_asked: asked } = S.gaming;
      setText($('gaming-title'), on ? 'Gaming mode is on' : 'Gaming mode');
      setText($('gaming-text'), gamingState());
      setText($('game-mode-hint'), GAME_HINTS[S.settings.game_mode]);
      renderGames();
      $('gaming-now').dataset.on = on;
      setText($('btn-gaming-now'), on ? (asked ? 'End' : 'End for this game') : 'Start now');
    }
    const GAME_HINTS = {
      light: 'The browser works on slow, efficient cores and holds downloads back. All tabs go on, for a guide or a stream beside the game',
      usual: 'Tabs in the background sleep too, except those with sound, calls or something you typed. Those you just used are only paused',
      strong: 'The same, and tabs you just used give all their memory back. Coming back to them takes a moment',
    };
    const ruleFor = (program, change) => pushSettings({ games: S.settings.games.map((g) => (g.program === program ? { ...g, ...change } : g)) });
    /** Every game that ran, with what is different for it. */
    function renderGames() {
      const games = S.settings.games || [];
      $('game-none').hidden = games.length > 0;
      const choice = (label, options, value, pick) => {
        const select = h('select', { class: 'field', 'aria-label': label }, ...options.map(([id, text]) => h('option', { value: id }, text)));
        select.value = value;
        select.onchange = () => pick(select.value);
        return select;
      };
      renderList($('game-list'), games, (g) => JSON.stringify([g, S.gaming.program === g.program]), (g) => h('li', { class: 'game', 'aria-current': S.gaming.program === g.program ? 'true' : null },
        h('span', { class: 'entry' }, siteIcon('', null, 'icon', g.name), h('span', { class: 'text' }, h('span', null, g.name),
          h('small', null, `${g.program}.exe${S.gaming.program === g.program ? ', running now' : ''}`))),
        choice(`Step aside for ${g.name}`, [['', 'As for all games'], ['light', 'A little'], ['usual', 'Normally'], ['strong', 'All the way'], ['off', 'Not a game']], g.mode, (mode) => ruleFor(g.program, { mode })),
        choice(`Downloads during ${g.name}`, [['', 'Usual downloads'], ['0', 'Full speed'], ...GAME_LIMITS], g.limit_kb ?? '', (kb) => ruleFor(g.program, { limit_kb: kb === '' ? null : Number(kb) })),
        removeButton(`Forget ${g.name}`, () => pushSettings({ games: games.filter((x) => x.program !== g.program) }))));
    }
    $('btn-game-add').onclick = () => send('list_programs');
    /** The programs that run now, to choose a game from. */
    function offerPrograms(programs) {
      if (!programs.length) { toast('Start the game first, then add it here'); return; }
      menuAt(['Which one is the game?', ...programs.slice(0, 14).map((p) => ['i-window', p.name, () => pushSettings({
        games: [{ program: p.program, name: p.name, mode: '', limit_kb: null, is_added: true }, ...(S.settings.games || [])],
      }), `${p.program}.exe`])], $('btn-game-add'));
    }
    $('btn-gaming-now').onclick = () => send('set_gaming', { on: !S.gaming.is_on });
    function renderCosts() {
      const tabs = S.resources.tabs
        .filter((r, i, list) => list.findIndex((x) => x.tab_id === r.tab_id) === i)
        .map((r) => ({ name: tabById(r.tab_id)?.title, ...r })).filter((r) => r.name);
      const rows = [...tabs, ...S.resources.other.map((p) => ({ name: p.kind, ...p }))].sort((a, b) => b.memory_mb - a.memory_mb);
      $('cost-list').replaceChildren(...rows.map((r) => h('tr', null, h('td', null, r.name), h('td', null, megabytes(r.memory_mb)), h('td', null, percent(r.cpu_percent)))));
      $('cost-shared').hidden = !tabs.some((r) => r.shared_with);
    }

    // About and updates
    setText($('app-version'), `Version ${S.version}${S.isPortable ? ', portable' : ''}`);
    const { version: engine, built_at: built } = S.engine;
    const since = built ? new Date(built * 1000).toLocaleDateString([], { month: 'long', year: 'numeric' }) : '';
    setText($('engine-version'), `Runs on WebView2 ${engine}${since && `, from ${since}`}`);
    $('engine-old').hidden = !S.engine.is_old;
    setText($('engine-old-text'), `WebView2 shows the websites and comes with Windows. Yours is from ${since}, so it misses the security repairs made since.${S.engine.updates_off ? ' Its updates are turned off on this PC.' : ''}`);
    $('btn-engine').onclick = () => send('new_tab', { url: ENGINE_PAGE });
    setText($('data-dir'), S.dataDir);
    $('btn-source').onclick = () => send('new_tab', { url: 'https://github.com/strykertyler0-cloud/brave-rust' });
    $('btn-default').onclick = () => send('make_default_browser');
    confirmTwice($('btn-reset'), 'Reset all settings?', () => send('reset_settings'));

    function renderUpdate() {
      const { title, text, action, share } = updateNews();
      setText($('update-title'), title);
      setText($('update-text'), text);
      $('update-action').hidden = !action;
      if (action) {
        setText($('update-action'), action[0]);
        $('update-action').onclick = action[1];
        $('update-action').classList.toggle('primary', action[0] !== 'Check now');
      }
      $('update-bar').hidden = share === undefined;
      if (share !== undefined) $('update-bar').querySelector('i').style.width = `${Math.round(share * 100)}%`;
      setText($('notes-title'), `New in version ${S.update.version || S.version}`);
      if (notesShown !== S.update.notes) { notesShown = S.update.notes; $('notes').replaceChildren(...markdown(notesShown)); }
      $('notes-title').hidden = $('notes-card').hidden = !notesShown;
      renderOverview();
    }
    let notesShown = null;
    function renderDefault() {
      const is = S.isDefault;
      setText($('default-text'), is == null ? 'Only an installed copy can be the default. This one runs from its own folder.' : is ? 'Links in other programs open here' : 'Links in other programs open somewhere else');
      $('btn-default').hidden = is !== false;
      renderOverview();
    }

    // Passwords
    function renderPasswords() {
      const matches = wordsIn($('passwords-filter'));
      const list = S.passwords.filter((p) => matches(`${p.origin} ${p.username}`));
      $('passwords-list').replaceChildren(...list.map((p) => {
        const secret = S.revealed.get(p.id);
        const remove = iconButton('i-trash', 'Delete', () => {
          if (remove.classList.contains('sure')) { send('delete_password', { id: p.id }); return; }
          remove.classList.add('sure');
          remove.title = 'Press again to delete';
          remove.setAttribute('aria-label', remove.title);
        });
        remove.addEventListener('blur', () => { remove.classList.remove('sure'); remove.title = 'Delete'; });
        return h('li', null,
          h('span', { class: 'entry' }, siteIcon(p.origin), h('span', { class: 'text' }, h('span', null, shortUrl(p.origin)), h('small', null, p.username || 'No username'))),
          h('code', { class: 'secret' }, secret ?? '••••••••'),
          iconButton('i-eye', secret === undefined ? 'Show password' : 'Hide password', () => {
            if (secret === undefined) { send('reveal_password', { id: p.id }); return; }
            S.revealed.delete(p.id);
            renderPasswords();
          }),
          iconButton('i-copy', 'Copy password', () => send('copy_password', { id: p.id })),
          remove);
      }));
      $('passwords-empty').hidden = list.length > 0;
      emptyNote($('passwords-empty'), 'i-key', S.passwords.length ? 'No password matches that.' : 'No passwords yet. Import them from Brave or add one.');
      $('passwords-foot').hidden = !S.passwords.length;
      setText($('passwords-count'), S.passwords.length === 1 ? '1 password' : `${number(S.passwords.length)} passwords`);
      $('never-card').hidden = !S.never.length;
      $('never-list').replaceChildren(...S.never.map((origin) => h('li', null,
        h('span', { class: 'entry' }, siteIcon(origin), h('span', { class: 'text' }, h('span', null, shortUrl(origin)))),
        iconButton('i-close', 'Offer to save here again', () => send('allow_password_site', { origin })))));
      renderOverview();
    }
    $('passwords-filter').addEventListener('input', renderPasswords);
    $('btn-import').onclick = () => { $('import-done').hidden = true; send('import_passwords'); };
    $('btn-import-delete').onclick = () => { $('import-done').hidden = true; send('delete_import_file'); };
    confirmTwice($('btn-passwords-clear'), 'Delete every password?', () => send('delete_all_passwords'));
    $('btn-password-add').onclick = () => { $('password-form').reset(); showDialog($('password-dialog'), $('password-url')); };
    $('password-cancel').onclick = () => $('password-dialog').close();
    $('password-form').onsubmit = () => {
      send('add_password', { url: $('password-url').value.trim(), username: $('password-user').value.trim(), password: $('password-value').value });
      $('password-form').reset();
    };

    function showImport(e) {
      const parts = [e.added && `${number(e.added)} added`, e.updated && `${number(e.updated)} updated`, e.unchanged && `${number(e.unchanged)} already here`, e.skipped && `${number(e.skipped)} skipped (apps and empty entries)`].filter(Boolean);
      setText($('import-result'), parts.length ? `Passwords imported: ${parts.join(', ')}.` : 'That file had no passwords in it.');
      $('btn-import-delete').title = e.file;
      $('import-done').hidden = false;
    }

    function renderLists() {
      const { updated_at: at, is_busy: busy, has_failed: failed } = S.lists;
      setText($('lists-text'), busy ? 'Getting the newest lists…'
        : failed ? 'The lists could not be reached. The ones from before are in use.'
        : at ? `EasyList, EasyPrivacy and uBlock filters, updated ${whenShort(at)}` : 'Only the short list that comes with the browser, until the others are here');
      $('btn-lists').disabled = busy;
    }
    $('btn-lists').onclick = () => send('update_filter_lists');

    const own = $('own-filters');
    function renderOwnFilters() {
      // What is being written stays.
      if (document.activeElement !== own) own.value = S.settings.own_filters ?? '';
      own.oninput();
    }
    own.oninput = () => { $('own-filters-save').disabled = own.value === (S.settings.own_filters ?? ''); };
    $('own-filters-form').onsubmit = (e) => {
      e.preventDefault();
      pushSettings({ own_filters: own.value });
      toast('Your rules are in use');
    };

    // What is left of the profiles that earlier versions had
    function renderFormer() {
      const done = S.former.filter((p) => p.is_merged);
      const open = S.former.filter((p) => !p.is_merged);
      $('former-card').hidden = !S.former.length;
      const names = (list) => list.map((p) => p.name).join(', ');
      setText($('former-text'), [
        done.length && `${names(done)}: everything is part of this browser now. The old folders take ${bytes(done.reduce((sum, p) => sum + p.bytes, 0))}.`,
        open.length && `${names(open)}: still to be brought over, at the next start.`,
      ].filter(Boolean).join(' '));
      $('btn-former-delete').hidden = !done.length;
    }
    confirmTwice($('btn-former-delete'), 'Delete them for good?', () => send('delete_former_profiles'));

    // One section at a time, or everything that matches while searching.
    const blocks = all('.block', $('settings-body'));
    const found = window.Highlight && CSS.highlights ? new Highlight() : null;
    if (found) CSS.highlights.set('found', found);
    let shownSection = '';

    function currentSection() {
      const wanted = sectionOf('settings');
      const section = MOVED[wanted] || wanted;
      return SECTIONS.some(([known]) => known === section) ? section : 'overview';
    }

    function render() {
      const words = $('settings-filter').value.toLowerCase().split(/\s+/).filter(Boolean);
      const current = currentSection();
      for (const b of all('[data-section]', $('settings-nav'))) {
        if (!words.length && b.dataset.section === current) b.setAttribute('aria-current', 'page');
        else b.removeAttribute('aria-current');
      }
      found?.clear();
      for (const el of all('.miss', $('settings-body'))) el.classList.remove('miss');
      for (const block of blocks) block.hidden = words.length ? !narrow(block, words) : block.dataset.section !== current;
      $('settings-none').hidden = blocks.some((b) => !b.hidden);
      emptyNote($('settings-none'), 'i-search', 'No setting matches that.');
      placeNtpControls();
      if (current !== shownSection || words.length) { shownSection = words.length ? '' : current; $('settings-body').scrollTop = 0; }
      watchResources();
    }
    /** Whether the table of what tabs use is in sight. */
    const showsCosts = () => !$('settings').hidden && !blocks.find((b) => b.dataset.section === 'performance').hidden;

    /** Leave only the rows of a section that have all the words. */
    function narrow(block, words) {
      if (block.dataset.section === 'overview') return false;
      const has = (text) => words.every((w) => text.toLowerCase().includes(w));
      const title = block.querySelector('h2').textContent;
      if (has(title)) { mark(block, words); return true; }
      let any = false;
      for (const card of all('.card', block)) {
        const head = card.previousElementSibling?.matches('h3') ? card.previousElementSibling : null;
        const rows = [...card.children].flatMap((row) => (row.matches('ul.rows') ? [...row.children] : [row]));
        const hits = head && has(head.textContent) ? rows : rows.filter((row) => !row.hidden && has(`${row.textContent} ${row.dataset.words || ''}`));
        for (const row of rows) row.classList.toggle('miss', !hits.includes(row));
        card.classList.toggle('miss', !hits.length);
        head?.classList.toggle('miss', !hits.length);
        any ||= hits.length > 0;
        for (const row of hits) mark(row, words);
      }
      if (any) for (const hint of all('.hint', block)) hint.classList.add('miss');
      return any;
    }
    function mark(el, words) {
      if (!found) return;
      const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
      for (let node = walk.nextNode(); node; node = walk.nextNode()) {
        const text = node.data.toLowerCase();
        for (const w of words) {
          for (let at = text.indexOf(w); at >= 0; at = text.indexOf(w, at + w.length)) {
            const range = new Range();
            range.setStart(node, at);
            range.setEnd(node, at + w.length);
            found.add(range);
          }
        }
      }
    }
    $('settings-filter').addEventListener('input', render);

    return {
      opened() {
        $('settings-filter').value = '';
        renderControls();
        renderPasswords();
        renderPermissions();
        renderFormer();
        renderLists();
        renderOwnFilters();
        showGaming();
        renderUpdate();
        renderDefault();
        send('settings_ready');
      },
      closed() {
        S.revealed.clear();
        $('import-done').hidden = true;
        renderPasswords();
        stopRecording();
        shownSection = '';
        found?.clear();
        watchResources();
      },
      render, renderControls: renderOwnControls, renderOverview, renderPasswords, renderPermissions, renderFormer, renderLists, renderUpdate, renderDefault,
      renderCosts, offerPrograms, showMemory, showGaming, showImport, showsCosts,
    };
  };

