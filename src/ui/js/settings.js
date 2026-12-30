  // ---------------------------------------------------------------- settings

  /** `[section, icon, label]` in the order of the page. */
  const SECTIONS = [
    ['appearance', 'i-brush', 'Appearance'], ['newtab', 'i-image', 'New tab page'], ['startup', 'i-exit', 'On startup'],
    ['search', 'i-search', 'Search engine'], ['tabs', 'i-tabs-side', 'Tabs'], ['downloads', 'i-download', 'Downloads'],
    ['privacy', 'i-shield', 'Shields and privacy'], ['security', 'i-lock', 'Security'], ['permissions', 'i-camera', 'Site permissions'],
    ['passwords', 'i-key', 'Passwords'], ['profiles', 'i-user', 'Profiles'], ['extensions', 'i-puzzle', 'Extensions'],
    ['shortcuts', 'i-keyboard', 'Keyboard shortcuts'], ['performance', 'i-gauge', 'Performance'], ['about', 'i-info', 'About'],
  ];
  // Sections that were renamed; old addresses still work.
  const MOVED = { shields: 'privacy' };
  $('settings-nav').append(...SECTIONS.map(([section, icon, label]) => h('button', { type: 'button', 'data-section': section }, svg(icon), label)));

  for (const box of all('.swatches[data-setting]')) {
    box.append(...Object.keys(COLORS).map((id) => h('button', { type: 'button', role: 'radio', 'data-value': id, 'data-color': id, title: COLORS[id], 'aria-label': COLORS[id] })));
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
    return [until(0, '#f7f8fc'), until(255, '#2c2c3a')];
  }
  for (const select of all('.engines')) {
    select.append(...Object.entries(ENGINES).map(([id, name]) => h('option', { value: id }, id === 'custom' ? 'Custom address' : name)));
  }

  /** What a setting changes outside the settings page, which draws itself once it is open. */
  function renderSettings() {
    const s = S.settings;
    root.dataset.theme = S.isPrivate ? 'dark' : s.theme;
    root.dataset.accent = s.accent;
    root.dataset.tint = s.tint;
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
    if (document.activeElement !== omni) showAddress();
    renderExtensionButtons();
    renderWallpaper();
    if (ntpShown) renderNtpSections();
    renderNtpStats();
    if (settingsShown || drawerOpen) renderControls();
    renderPanes();
    placeSticky();
  }

  /** The controls of the settings page and of the drawer on the new tab page. */
  function renderControls() {
    const s = S.settings;
    for (const group of all('[data-setting]')) {
      for (const btn of group.children) btn.setAttribute('aria-checked', btn.dataset.value === s[group.dataset.setting]);
    }
    for (const toggle of all('[data-toggle]')) toggle.setAttribute('aria-checked', !!s[toggle.dataset.toggle]);
    for (const select of all('[data-select]')) select.value = String(s[select.dataset.select]);
    for (const box of all('[data-list]')) box.checked = (s[box.dataset.list] || []).includes(box.value);

    $('own-accent').value = s.own_accent?.[0] || '#4550d6';
    $('own-accent').parentElement.classList.toggle('chosen', s.accent === 'own');
    const kind = s.search_engine?.kind || 'google';
    $('search-engine').value = kind;
    $('search-engine-use').setAttribute('href', `#${engineMark(kind)}`);
    $('search-custom').hidden = kind !== 'custom';
    if (document.activeElement !== $('search-custom-url')) $('search-custom-url').value = s.search_engine?.url_template || '';
    $('restart-note').hidden = !S.restartNeeded;
    renderSearchWords();
    renderStartupPages();
    renderAwakeSites();
    renderDownloadFolder();
    renderDns();
    renderPermissionDefaults();
    renderShortcutList();
    renderNtpControls();
  }

  for (const group of all('[data-setting]')) {
    group.addEventListener('click', (e) => {
      const btn = e.target.closest('[data-value]');
      if (btn) pushSettings({ [group.dataset.setting]: btn.dataset.value });
    });
  }
  for (const toggle of all('[data-toggle]')) {
    toggle.onclick = () => pushSettings({ [toggle.dataset.toggle]: !S.settings[toggle.dataset.toggle] });
  }
  for (const select of all('[data-select]')) {
    select.onchange = () => pushSettings({ [select.dataset.select]: 'number' in select.dataset ? Number(select.value) : select.value });
  }
  for (const box of all('[data-list]')) {
    box.onchange = () => {
      const rest = (S.settings[box.dataset.list] || []).filter((v) => v !== box.value);
      pushSettings({ [box.dataset.list]: box.checked ? [...rest, box.value] : rest });
    };
  }
  $('btn-restart').onclick = () => send('restart_browser');
  $('set-default-zoom-reset').onclick = () => send('set_zoom', { delta: 0 });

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

  // Privacy and security
  $('clear-form').onsubmit = (e) => {
    e.preventDefault();
    const picked = { clear_history: $('clear-history').checked, clear_cache: $('clear-cache').checked, clear_cookies: $('clear-cookies').checked };
    if (!Object.values(picked).some(Boolean)) { toast('Choose what to delete first'); return; }
    if (picked.clear_history) forgetIcons();
    send('delete_browsing_data', picked);
  };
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

  function renderPermissionDefaults() {
    const blocked = S.settings.blocked_permissions || [];
    $('permission-defaults').replaceChildren(...Object.entries(PERMISSIONS).map(([kind, [icon, label]]) => {
      const select = h('select', { class: 'field', 'aria-label': label }, h('option', { value: 'ask' }, 'Sites can ask'), h('option', { value: 'block' }, 'Always block'));
      select.value = blocked.includes(kind) ? 'block' : 'ask';
      select.onchange = () => pushSettings({ blocked_permissions: select.value === 'block' ? [...blocked, kind] : blocked.filter((k) => k !== kind) });
      return h('li', null, h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg(icon)), h('span', { class: 'text' }, h('span', null, label))), select);
    }));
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

  function renderShortcutList() {
    const own = S.settings.shortcuts || {};
    $('shortcut-list').replaceChildren(...S.commandKeys.map(([id, label]) => {
      const keys = keysOf(id);
      const field = h('button', { class: 'keys', type: 'button', title: 'Click, then press the new keys', 'aria-label': `Keys for ${label}` },
        ...(recording === id ? ['Press keys…'] : keys.length ? keys.map((k) => h('kbd', null, showKeys(k))) : ['None']));
      field.onclick = () => (recording === id ? stopRecording() : startRecording(id));
      if (recording === id) field.classList.add('recording');
      return h('li', null, h('span', { class: 'entry' }, h('span', { class: 'text' }, h('span', null, label))),
        id in own && iconButton('i-undo', 'Use the default', () => {
          const { [id]: _, ...rest } = own;
          pushSettings({ shortcuts: rest });
        }),
        keys.length > 0 && iconButton('i-close', 'Remove these keys', () => pushSettings({ shortcuts: { ...own, [id]: '' } })), field);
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
  function toggleAwake(url) {
    const site = hostOf(url), sites = S.settings.awake_sites || [];
    const isAwake = sites.includes(site);
    pushSettings({ awake_sites: isAwake ? sites.filter((s) => s !== site) : [...sites, site] });
    toast(isAwake ? `Tabs from ${site} can sleep again` : `Tabs from ${site} stay awake`);
  }
  function renderMemory(m) {
    setText($('mem-private'), megabytes(m.total_private_mb));
    setText($('mem-active'), number(m.active_tabs));
    setText($('mem-asleep'), number(m.suspended_tabs + m.unloaded_tabs));
  }
  function renderCosts() {
    const tabs = S.resources.tabs
      .filter((r, i, list) => list.findIndex((x) => x.tab_id === r.tab_id) === i)
      .map((r) => ({ name: tabById(r.tab_id)?.title, ...r })).filter((r) => r.name);
    const rows = [...tabs, ...S.resources.other.map((p) => ({ name: p.kind, ...p }))].sort((a, b) => b.memory_mb - a.memory_mb);
    $('cost-list').replaceChildren(...rows.map((r) => h('tr', null, h('td', null, r.name), h('td', null, megabytes(r.memory_mb)), h('td', null, `${r.cpu_percent < 10 ? r.cpu_percent.toFixed(1) : Math.round(r.cpu_percent)}%`))));
    $('cost-shared').hidden = !tabs.some((r) => r.shared_with);
  }

  // The settings page: one section at a time, or every match while searching.
  let settingsShown = false;

  const settingsTab = () => shownIds().map(tabById).find((t) => t && isSettings(t.url));
  function currentSection() {
    const wanted = (settingsTab()?.url || '').slice(SETTINGS.length + 1).toLowerCase();
    const section = MOVED[wanted] || wanted;
    return SECTIONS.some(([known]) => known === section) ? section : 'appearance';
  }

  function renderSettingsPage() {
    const show = !!settingsTab();
    $('settings').hidden = !show;
    const [opened, closed] = [show && !settingsShown, !show && settingsShown];
    settingsShown = show;
    if (opened) { $('settings-filter').value = ''; renderControls(); send('settings_ready'); }
    if (closed) { S.revealed.clear(); $('import-done').hidden = true; renderPasswords(); stopRecording(); }
    if (!show) return;

    const current = currentSection();
    const searching = !!$('settings-filter').value.trim();
    const matches = wordsIn($('settings-filter'));
    for (const b of all('[data-section]', $('settings-nav'))) {
      if (!searching && b.dataset.section === current) b.setAttribute('aria-current', 'page');
      else b.removeAttribute('aria-current');
    }
    let shown = 0;
    for (const block of all('.block', $('settings-body'))) {
      block.hidden = searching ? !matches(block.textContent) : block.dataset.section !== current;
      if (!block.hidden) shown++;
    }
    $('settings-none').hidden = shown > 0;
    placeNtpControls();
    if (current !== watchedSection) { watchedSection = current; watchResources(); }
  }
  let watchedSection = '';
  $('settings-filter').addEventListener('input', renderSettingsPage);
  $('settings-nav').addEventListener('click', (e) => {
    const btn = e.target.closest('[data-section]');
    if (!btn) return;
    $('settings-filter').value = '';
    $('settings-body').scrollTop = 0;
    send('navigate', { input: `${SETTINGS}/${btn.dataset.section}` });
    renderSettingsPage();
  });

