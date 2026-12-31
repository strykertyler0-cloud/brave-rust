  // ---------------------------------------------------------------- toolbar

  $('btn-sidebar').onclick = () => pushSettings({ sidebar_collapsed: !S.settings.sidebar_collapsed });
  $('btn-back').onclick = () => send('go_back');
  $('btn-forward').onclick = () => send('go_forward');
  $('btn-home').onclick = (e) => follow(NEWTAB, e);
  $('btn-home').onauxclick = (e) => { if (e.button === 1) follow(NEWTAB, e); };
  $('btn-reload').onclick = () => send(activeTab()?.is_loading ? 'stop_loading' : 'reload');
  $('btn-star').onclick = () => send('toggle_current_bookmark');
  $('btn-shields').onclick = () => { if (pops.shields.hidden) openBlocked(false); togglePop('shields'); };
  $('btn-zoom').onclick = () => togglePop('zoom');
  $('btn-tab-search').onclick = () => togglePanel('tabs');
  $('btn-menu').onclick = () => {
    if (!pops.menu.hidden) { closePop('menu'); return; }
    buildMenu('menu', mainMenu());
    openPop('menu');
    pops.menu.querySelector('button').focus({ preventScroll: true });
  };

  function mainMenu() {
    const page = onPage();
    const zoomValue = h('output', null, `${S.zoom}%`);
    const zoomButton = (icon, label, delta) => h('button', {
      class: 'tool small', type: 'button', 'aria-label': label, title: label,
      onclick: () => send('set_zoom', { delta }),
    }, svg(icon));
    zoomValue.id = 'menu-zoom-value';
    return [
      updateMenuItem(),
      updateMenuItem() && '-',
      menuTiles('menu', [
        ['i-plus', 'New tab', () => send('new_tab'), keyOf('new_tab')],
        ['i-window', 'Window', () => send('new_window'), keyOf('new_window')],
        ['i-private', 'Private', () => send('new_private_window'), keyOf('private_window')],
      ], 'wide'),
      menuTiles('menu', [
        ['i-bookmarks', 'Bookmarks', () => togglePanel('bookmarks'), keyOf('bookmarks')],
        ['i-history', 'History', () => openBuiltin('history'), keyOf('history')],
        ['i-download', 'Downloads', () => openBuiltin('downloads'), keyOf('downloads')],
        ['i-key', 'Passwords', () => openBuiltin('passwords')],
        ['i-shield', 'Privacy', () => openBuiltin('privacy'), keyOf('privacy')],
        ['i-puzzle', 'Extensions', () => openBuiltin('extensions')],
      ]),
      '-',
      ['i-tabs-side', 'Tabs and sessions', () => togglePanel('tabs'), keyOf('search_tabs')],
      S.restorable && ['i-undo', 'Reopen tabs from last time', () => send('restore_session')],
      splitNow()
        ? ['i-split', 'Close split view', () => send('unsplit'), keyOf('split_view')]
        : ['i-split', 'Split view', () => send('split_with'), keyOf('split_view'), !page],
      '-',
      h('div', { class: 'zoom' },
        h('span', null, 'Zoom'),
        zoomButton('i-minimize', 'Zoom out', -10), zoomValue, zoomButton('i-plus', 'Zoom in', 10),
        iconButton('i-fullscreen', 'Full screen', () => { closePop('menu'); send('toggle_fullscreen'); })),
      '-',
      ['i-search', 'Find in page', openFind, keyOf('find'), !page],
      ['i-print', 'Print', () => send('print_page'), keyOf('print'), !page],
      ['i-code', 'Developer tools', () => send('open_dev_tools'), keyOf('dev_tools'), !page],
      ['i-gauge', 'Performance', openPerformance, keyOf('performance')],
      ['i-sleep', 'Put background tabs to sleep', () => send('sleep_inactive_tabs')],
      '-',
      ['i-search', 'Commands', openPalette, keyOf('commands')],
      ['i-settings', 'Settings', () => openSettings(), keyOf('settings')],
      ['i-exit', 'Exit', () => send('exit_app')],
    ];
  }

  /** The star nods when it is pressed, not when another page comes up. */
  let starredTab = null;
  function renderToolbar() {
    const tab = activeTab();
    const page = onPage();
    $('btn-back').disabled = !tab?.can_go_back;
    $('btn-forward').disabled = !tab?.can_go_forward;
    const loading = !!tab?.is_loading;
    const reloadIcon = loading ? '#i-close' : '#i-reload';
    if ($('reload-icon').getAttribute('href') !== reloadIcon) {
      $('reload-icon').setAttribute('href', reloadIcon);
      arrive($('btn-reload').firstElementChild, { opacity: 0.3, transform: 'rotate(-90deg) scale(0.7)' });
    }
    relabel($('btn-reload'), loading ? 'Stop loading' : 'Reload');
    $('btn-reload').disabled = !page;
    $('btn-home').hidden = !S.settings.show_home;
    $('progress').classList.toggle('on', loading);

    const insecure = page && tab.url.startsWith('http:');
    $('omnibox-wrap').title = insecure ? 'Not secure: others on the network can read this page' : '';

    $('btn-star').hidden = !page || S.isPrivate;
    if (S.bookmarked && $('btn-star').getAttribute('aria-pressed') === 'false' && starredTab === tab?.id) nod($('btn-star').firstElementChild);
    starredTab = tab?.id;
    $('btn-star').setAttribute('aria-pressed', S.bookmarked);
    relabel($('btn-star'), S.bookmarked ? 'Remove bookmark' : 'Bookmark this page');

    if (document.activeElement !== omni) showAddress(); else renderAddressIcon();
    renderShields();
    askPageLogins(tab);
    document.title = tab ? `${tab.title} – Brave Rust` : 'Brave Rust';
  }

  function renderShields() {
    const tab = activeTab();
    const web = isWeb(tab?.url);
    const on = web && tab.shields_enabled;
    const here = tab?.shields_blocked || 0;
    $('btn-shields').hidden = !web;
    $('btn-shields').classList.toggle('off', !on);
    $('btn-shields').title = on ? `Shields: ${number(here)} blocked on this page` : 'Shields are off for this site';
    if ($('shields-count').hidden && on && here) requestAnimationFrame(() => arrive($('shields-count')));
    $('shields-count').hidden = !on || !here;
    setText($('shields-count'), here > 999 ? '999+' : String(here));
    if (!web) { closePop('shields'); return; }
    const { level, default_level: usual, rule } = S.shields;
    setText($('shields-site'), S.shields.domain || hostOf(tab.url));
    setText($('shields-state'), !on ? 'Nothing is blocked on this site' : level === 'strict' ? 'Shields are up, and strict' : 'Shields are up');
    pops.shields.dataset.level = level;
    for (const btn of $('shields-level').children) btn.setAttribute('aria-checked', btn.dataset.value === level);
    setText($('shields-hint'), on
      ? `${LEVEL_HINTS[level]}${level === usual ? '' : ' Only on this site.'}`
      : 'Shields stay up on all other sites.');
    $('shields-up').hidden = !on;
    setText($('shields-here'), number(here));
    $('shields-more').disabled = !here;
    drawSiteSwitches(rule, on);
    $('shields-forget').setAttribute('aria-checked', !!rule.forget);
    if (!pops.shields.hidden && !$('shields-hosts').hidden) send('list_blocked');
    renderSitePermissions(tab);
  }
  const LEVEL_HINTS = {
    standard: 'Ads and trackers are blocked. If a page looks broken, turn Shields off here.',
    strict: 'Ads, trackers and reports to other sites are blocked. If a page looks broken, try Standard.',
  };

  /** Who was kept out, the busiest first. */
  function renderBlocked(hosts) {
    $('shields-hosts').replaceChildren(...hosts.map((b) => h('li', null,
      h('span', { class: 'host' }, b.host || 'Tracker in a link'), h('small', null, { ad: 'Ad', tracker: 'Tracker', script: 'Script' }[b.kind]), h('b', null, number(b.count)))));
    place('shields');
    syncOverlays();
  }
  function openBlocked(open) {
    $('shields-hosts').hidden = !open;
    $('shields-more').setAttribute('aria-expanded', open);
    if (open) send('list_blocked');
    else { place('shields'); syncOverlays(); }
  }
  const siteRule = (change) => {
    const domain = S.shields.domain || parseUrl(activeTab()?.url)?.hostname;
    if (domain) send('set_site_shields', { domain, ...change });
  };

  const originOf = (url) => parseUrl(url)?.origin || '';
  const PERMISSIONS = {
    camera: ['i-camera', 'Camera', 'use your camera'],
    microphone: ['i-mic', 'Microphone', 'use your microphone'],
    location: ['i-location', 'Location', 'know your location'],
    notifications: ['i-bell', 'Notifications', 'show notifications'],
    clipboard: ['i-clipboard', 'Clipboard', 'read what you copied'],
    sensors: ['i-gauge', 'Motion sensors', 'use motion sensors'],
    downloads: ['i-download', 'Several downloads', 'download several files at once'],
    files: ['i-folder', 'Files on this PC', 'change files on this PC'],
    fonts: ['i-text', 'Installed fonts', 'see the fonts installed on this PC'],
    midi: ['i-music', 'MIDI devices', 'control your MIDI devices'],
  };

  /** Allow, block or go back to asking. */
  function permissionSelect(p) {
    const select = h('select', { class: 'field', 'aria-label': `${PERMISSIONS[p.kind]?.[1]} for ${hostOf(p.origin)}` },
      h('option', { value: 'ask' }, 'Ask'), h('option', { value: 'allow' }, 'Allow'), h('option', { value: 'block' }, 'Block'));
    select.value = p.allowed ? 'allow' : 'block';
    select.onchange = () => send('set_site_permission', {
      origin: p.origin, kind: p.kind, allowed: select.value === 'ask' ? null : select.value === 'allow',
    });
    return select;
  }

  function renderSitePermissions(tab) {
    const origin = originOf(tab.url);
    const mine = S.permissions.filter((p) => p.origin === origin);
    $('site-permissions').replaceChildren(...mine.map((p) => h('li', null,
      h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg(PERMISSIONS[p.kind]?.[0] || 'i-info')), h('span', { class: 'text' }, h('span', null, PERMISSIONS[p.kind]?.[1] || p.kind))),
      permissionSelect(p))));
    if (!pops.shields.hidden) { place('shields'); syncOverlays(); }
  }
  confirmTwice($('btn-site-data'), 'Delete and sign out here?', () => { closePop('shields'); send('clear_site_data'); });

  // ---------------------------------------------------------------- permission requests

  let asking = null;
  function askPermission(e) {
    asking = e;
    const [icon, , what] = PERMISSIONS[e.kind] || ['i-info', '', `use: ${e.kind}`];
    $('permission-icon').setAttribute('href', `#${icon}`);
    setText($('permission-site'), hostOf(e.origin) || e.origin);
    setText($('permission-what'), `wants to ${what}`);
    $('permission-remember').checked = !S.isPrivate;
    showPop('permission');
  }
  function withdrawPermission() { asking = null; closePop('permission'); }
  const answerPermission = (allow, remember) => () => {
    if (!asking) return;
    const { id } = asking;
    withdrawPermission();
    send('answer_permission', { id, allow, remember: remember ?? $('permission-remember').checked });
  };
  $('permission-allow').onclick = answerPermission(true);
  $('permission-block').onclick = answerPermission(false);
  $('permission-later').onclick = answerPermission(false, false);

  // ---------------------------------------------------------------- pages without encryption

  function renderInsecure() {
    const tab = shownIds().map(tabById).find((t) => t && isInsecure(t.url));
    $('insecure').hidden = !tab;
    if (!tab) return;
    const url = tab.url.slice(INSECURE.length);
    setText($('insecure-site'), hostOf(url));
    $('insecure-go').onclick = () => { selectTab(tab.id); send('open_insecure', { url }); };
    $('insecure-back').onclick = () => { selectTab(tab.id); send('navigate', { input: NEWTAB }); };
  }
  $('shields-level').onclick = (e) => {
    const level = e.target.closest('button')?.dataset.value;
    if (!level) return;
    nod(document.querySelector('.shields-sign svg'));
    siteRule({ level });
  };
  $('shields-more').onclick = () => openBlocked($('shields-hosts').hidden);
  const drawSiteSwitches = siteSwitches($('shields-switches'), siteRule);
  $('shields-fine').addEventListener('toggle', () => place('shields'));
  $('shields-forget').onclick = () => siteRule({ forget: !S.shields.rule.forget });
  $('btn-shields-report').onclick = () => { const site = S.shields.domain; closePop('shields'); openBuiltin('privacy', site); };
  $('btn-shields-settings').onclick = () => { closePop('shields'); openSettings('privacy'); };

  function renderZoom() {
    const label = `${S.zoom}%`;
    $('btn-zoom').hidden = S.zoom === 100 && pops.zoom.hidden;
    setText($('btn-zoom'), label);
    setText($('zoom-value'), label);
    if (built.has('settings')) setText($('set-zoom'), label);
    const inMenu = document.getElementById('menu-zoom-value');
    if (inMenu) setText(inMenu, label);
  }
  $('zoom-out').onclick = () => send('set_zoom', { delta: -10 });
  $('zoom-in').onclick = () => send('set_zoom', { delta: 10 });
  $('zoom-reset').onclick = () => { send('set_zoom', { delta: 0 }); closePop('zoom'); };

  // ---------------------------------------------------------------- pick lists (address bar, palette)

  /** A list driven from a text field: arrows move, Enter picks. */
  function pickList(list, box) {
    const self = {
      items: [],
      at: -1,
      set(items, at = 0) {
        self.items = items;
        self.at = items.length ? at : -1;
        list.replaceChildren(...items.map((item, i) => h('li', {
          role: 'option', id: `${list.id}-${i}`, 'aria-selected': i === self.at,
          onmousedown: (e) => e.preventDefault(),
          onclick: (e) => item.run(e),
          onauxclick: (e) => { if (e.button === 1) item.run(e); },
        }, item.icon instanceof Node ? item.icon : h('span', { class: 'icon' }, svg(item.icon)),
        h('span', { class: 'main' }, item.main), h('span', { class: 'sub' }, item.sub || ''),
        item.key && h('kbd', null, item.key))));
        self.mark();
      },
      mark() {
        const input = box();
        [...list.children].forEach((li, i) => li.setAttribute('aria-selected', i === self.at));
        if (self.at >= 0) {
          input.setAttribute('aria-activedescendant', `${list.id}-${self.at}`);
          list.children[self.at].scrollIntoView({ block: 'nearest' });
        } else input.removeAttribute('aria-activedescendant');
      },
      move(step) {
        if (!self.items.length) return;
        self.at = (self.at + step + self.items.length) % self.items.length;
        self.mark();
      },
      current: () => self.items[self.at],
    };
    return self;
  }

  /** Same rule of thumb the host uses to tell an address from a search. */
  function looksLikeAddress(text) {
    if (/\s/.test(text)) return false;
    return /^[a-z][a-z0-9+.-]*:\/\//i.test(text) || /^(localhost|\d{1,3}(\.\d{1,3}){3})(:\d+)?(\/|$)/i.test(text)
      || /^[^\s/?#@]+\.[a-z]{2,}(:\d+)?([/?#]|$)/i.test(text);
  }

  // ---------------------------------------------------------------- address bar

  const omni = $('omnibox');
  const suggestions = pickList($('suggest-list'), () => field);
  /** The box the suggestions are for: the address bar or the one on the new tab page. */
  let field = omni;
  const fieldBox = () => (field === omni ? $('omnibox-wrap') : $('ntp-form'));
  let typed = '';
  let deleting = false;

  /** What the address bar will do: search with an engine, open an address, or show a page. */
  function renderAddressIcon() {
    const url = activeTab()?.url;
    const isTyping = document.activeElement === omni && typed.trim() !== '';
    const insecure = !isTyping && onPage() && url.startsWith('http:');
    const searches = isTyping ? !looksLikeAddress(typed) : isNewTab(url);
    const icon = searches ? engineIcon() : isTyping ? 'i-globe'
      : insecure ? 'i-warning' : onPage() ? 'i-lock' : PAGE_ICONS[pageOf(url)] || 'i-warning';
    $('omnibox-icon-use').setAttribute('href', `#${icon}`);
    $('omnibox-icon').classList.toggle('insecure', insecure);
    $('omnibox-icon').disabled = !searches;
  }
  // Clicking it must not end the typing.
  $('omnibox-icon').onmousedown = (e) => e.preventDefault();
  $('omnibox-icon').onclick = () => {
    const text = typed;
    engineMenu($('omnibox-icon'), () => {
      omni.focus();
      if (text) omni.value = typed = text;
      renderAddressIcon();
    });
  };

  function showAddress() {
    renderAddressIcon();
    let url = activeTab()?.url;
    const display = $('omnibox-display');
    if (isNewTab(url)) {
      omni.value = '';
      omni.placeholder = `Search ${engineName()} or enter an address`;
      display.replaceChildren(omni.placeholder);
      return;
    }
    if (isInsecure(url)) url = url.slice(INSECURE.length);
    // A window that a page has opened shows no address before its site is there.
    if (url === 'about:blank' && activeTab().is_loading) url = '';
    omni.value = url;
    const u = pageOf(url) ? null : parseUrl(url);
    if (!u || !u.host) { display.replaceChildren(h('b', null, url)); return; }
    const rest = url.slice(url.indexOf(u.host) + u.host.length).replace(/^\/$/, '');
    let tail = rest;
    try { tail = decodeURI(rest); } catch { /* keep it encoded */ }
    // Spaces and invisible characters could push the site out of sight or turn it around.
    tail = tail.replace(/[\p{C}\p{Z}]/gu, encodeURIComponent);
    // The end of a long name says whose site it is.
    const host = u.host.replace(/^www\./, '');
    const name = host.length > MAX_HOST ? `…${host.slice(1 - MAX_HOST)}` : host;
    display.replaceChildren(h('b', null, name), h('span', null, tail));
  }

  function showSuggestions(query, found) {
    const go = (input) => (e) => {
      closePop('suggest');
      if (e?.altKey || e?.ctrlKey || e?.button === 1) send('new_tab', { url: input, background: !e.altKey });
      else send('navigate', { input });
    };
    const text = field.value;
    const keyword = keywordFor(text);
    const items = [keyword
      ? { icon: siteIcon(keyword.url), main: text.slice(text.indexOf(' ') + 1), sub: `Search ${keyword.name}`, run: go(text) }
      : looksLikeAddress(text)
      ? { icon: 'i-globe', main: text, sub: 'Go to address', run: go(text) }
      : { icon: engineIcon(), main: text, sub: `Search ${engineName()}`, run: go(text) }];
    const needle = query.toLowerCase();
    for (const tab of S.tabs) {
      if (items.length > 2 || tab.id === S.activeId || isNewTab(tab.url)) continue;
      if (!`${tab.title} ${tab.url}`.toLowerCase().includes(needle)) continue;
      items.push({
        url: tab.url, icon: siteIcon(tab.url, tab.favicon), main: tab.title, sub: 'Switch to this tab',
        run: () => { closePop('suggest'); selectTab(tab.id); },
      });
    }
    for (const s of found) {
      if (items.length >= 8) break;
      if (s.url === text || items.some((i) => i.url === s.url)) continue;
      items.push({ icon: siteIcon(s.url), main: s.title, sub: shortUrl(s.url), fill: s.url, run: go(s.url) });
    }
    suggestions.set(items);
    field.setAttribute('aria-expanded', 'true');
    openPop('suggest');
  }

  /** `yt cats` searches YouTube when `yt` is one of the user's search words. */
  function keywordFor(text) {
    const at = text.indexOf(' ');
    if (at < 1 || !text.slice(at).trim()) return null;
    const word = text.slice(0, at).toLowerCase();
    return (S.settings.search_keywords || []).find((k) => k.keyword.toLowerCase() === word);
  }

  /** Complete the site name of the best match, selected so typing replaces it. */
  function completeInline(query, found) {
    if (deleting || !query || /[\s/]/.test(query) || field.selectionStart !== query.length) return;
    for (const s of found) {
      const host = hostOf(s.url);
      if (host.startsWith(query.toLowerCase()) && host.length > query.length) {
        field.value = query + host.slice(query.length);
        field.setSelectionRange(query.length, host.length);
        return;
      }
    }
  }

  /** Typing, the arrow keys, Enter and Escape in a box with suggestions. */
  function searchBox(input, { typing, done }) {
    input.addEventListener('focus', () => { if (field !== input) typed = ''; field = input; });
    input.addEventListener('input', (e) => {
      typed = input.value;
      deleting = (e.inputType || '').startsWith('delete');
      typing();
      if (!typed.trim()) { closePop('suggest'); return; }
      if (!onPage()) warmUp();
      send('autocomplete_query', { query: typed });
    });
    input.addEventListener('keydown', (e) => {
      const open = !pops.suggest.hidden;
      if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && open) {
        e.preventDefault();
        suggestions.move(e.key === 'ArrowDown' ? 1 : -1);
        input.value = suggestions.current().fill || typed;
      } else if (e.key === 'Enter' && !e.isComposing) {
        e.preventDefault();
        const picked = open && suggestions.at > 0 ? suggestions.current() : null;
        const text = input.value.trim();
        if (picked) picked.run(e);
        else if (text) {
          closePop('suggest');
          if (e.altKey) send('new_tab', { url: text });
          else send('navigate', { input: text });
        }
        done(false);
      } else if (e.key === 'Escape') {
        e.preventDefault();
        if (open) { closePop('suggest'); input.value = typed; } else done(true);
      }
    });
  }
  searchBox(omni, {
    typing: renderAddressIcon,
    done: (isGivenUp) => { omni.blur(); if (isGivenUp) send('focus_page'); },
  });

  omni.addEventListener('focus', () => {
    closePop('palette');
    if (!typed && !isNewTab(activeTab()?.url) && !isInsecure(activeTab()?.url)) omni.value = activeTab().url;
    requestAnimationFrame(() => { if (document.activeElement === omni && !typed) omni.select(); });
  });
  /** There is no blur event when the page has the keyboard already. */
  function leaveAddress() {
    omni.blur();
    typed = '';
    closePop('suggest');
    showAddress();
  }
  omni.addEventListener('focus', () => { pageIsAhead = false; });
  omni.addEventListener('blur', () => {
    closePop('suggest');
    // Another window came to the front: what was typed is still there afterwards.
    if (document.activeElement === omni) return;
    typed = '';
    showAddress();
  });
  searchBox($('ntp-input'), { typing: () => {}, done: () => { $('ntp-input').value = ''; } });
  $('ntp-input').addEventListener('blur', () => { if (field === $('ntp-input')) closePop('suggest'); });

  function focusAddress() {
    // In full screen the toolbar is out of sight; the palette takes addresses too.
    if (S.fullscreen && onPage()) { openPalette(); return; }
    omni.focus();
    omni.select();
  }

  // ---------------------------------------------------------------- command palette

  const paletteInput = $('palette-input');
  const palette = pickList($('palette-list'), () => paletteInput);

  function commands() {
    const tab = activeTab();
    const page = onPage();
    const vertical = S.settings.tab_layout === 'vertical';
    const id = { tab_id: S.activeId };
    const theme = (value) => () => pushSettings({ theme: value });
    return [
      ['i-plus', 'New tab', () => send('new_tab'), keyOf('new_tab')],
      ['i-window', 'New window', () => send('new_window'), keyOf('new_window')],
      ['i-private', 'New private window', () => send('new_private_window'), keyOf('private_window')],
      ['i-undo', 'Reopen closed tab', () => send('reopen_closed_tab'), keyOf('reopen_tab')],
      S.restorable && ['i-undo', 'Reopen tabs from last time', () => send('restore_session')],
      page && ['i-star', S.bookmarked ? 'Remove bookmark' : 'Bookmark this page', () => send('toggle_current_bookmark'), keyOf('bookmark')],
      page && ['i-search', 'Find in page', openFind, keyOf('find')],
      ['i-pin', tab?.is_pinned ? 'Unpin this tab' : 'Pin this tab', () => send('toggle_pin_tab', id)],
      ['i-lock', tab?.is_locked ? 'Unlock this tab' : 'Lock this tab', () => send('toggle_lock_tab', id)],
      ['i-muted', tab?.is_muted ? 'Unmute this tab' : 'Mute this tab', () => send('toggle_mute_tab', id), keyOf('mute_tab')],
      tab?.group == null
        ? ['i-group', 'Add this tab to a new group', () => newGroup([S.activeId]), keyOf('group_tab')]
        : ['i-group', 'Remove this tab from its group', () => send('set_tab_group', id), keyOf('group_tab')],
      splitNow()
        ? ['i-split', 'Close split view', () => send('unsplit'), keyOf('split_view')]
        : page && ['i-split', 'Split view', () => send('split_with'), keyOf('split_view')],
      S.tabs.length > 1 && ['i-window', 'Move this tab to a new window', () => send('move_tab_to_new_window', id)],
      ['i-copy', 'Close duplicate tabs', () => send('close_duplicate_tabs')],
      ['i-plus', 'Duplicate this tab', () => send('duplicate_tab', id)],
      ['i-close', 'Close other tabs', () => send('close_other_tabs', id)],
      ['i-gauge', 'Performance', openPerformance, keyOf('performance')],
      ['i-game', S.gaming.is_on ? 'End gaming mode' : 'Start gaming mode', () => send('set_gaming', { on: !S.gaming.is_on })],
      ['i-sleep', 'Put background tabs to sleep', () => send('sleep_inactive_tabs')],
      ['i-tabs-side', 'Tabs and sessions', () => togglePanel('tabs'), keyOf('search_tabs')],
      ['i-bookmarks', 'Bookmarks', () => togglePanel('bookmarks'), keyOf('bookmarks')],
      ['i-history', 'History', () => openBuiltin('history'), keyOf('history')],
      ['i-download', 'Downloads', () => openBuiltin('downloads'), keyOf('downloads')],
      ['i-puzzle', 'Extensions', () => openBuiltin('extensions')],
      ['i-key', 'Passwords', () => openBuiltin('passwords')],
      ['i-key', 'Make a password', () => openBuiltin('passwords', 'generator')],
      ['i-shield', 'Check passwords', () => openBuiltin('passwords', 'checkup')],
      ['i-shield', 'Privacy report', () => openBuiltin('privacy'), keyOf('privacy')],
      ['i-cookie', 'Cookies', () => openBuiltin('privacy', 'cookies')],
      ['i-up', 'Look for updates', () => { openSettings('about'); send('check_for_updates'); }],
      ...SECTIONS.map(([section, icon, label]) => [icon, `Settings: ${label}`, () => openSettings(section)]),
      ['i-tabs-side', vertical ? 'Move tabs to the top' : 'Move tabs to the side', () => pushSettings({ tab_layout: vertical ? 'top' : 'vertical' })],
      vertical && ['i-sidebar', S.settings.sidebar_collapsed ? 'Expand sidebar' : 'Collapse sidebar', () => pushSettings({ sidebar_collapsed: !S.settings.sidebar_collapsed }), keyOf('sidebar')],
      ['i-settings', 'Use light theme', theme('light')],
      ['i-settings', 'Use dark theme', theme('dark')],
      ['i-settings', 'Use system theme', theme('system')],
      ['i-fullscreen', S.fullscreen ? 'Leave full screen' : 'Full screen', () => send('toggle_fullscreen'), keyOf('fullscreen')],
      page && ['i-print', 'Print', () => send('print_page'), keyOf('print')],
      page && ['i-code', 'Developer tools', () => send('open_dev_tools'), keyOf('dev_tools')],
    ].filter(Boolean);
  }

  function openPalette() {
    if (!pops.palette.hidden) { closePop('palette'); return; }
    paletteInput.value = '';
    showPalette([]);
    openPop('palette');
    paletteInput.focus();
  }

  function showPalette(found) {
    const query = paletteInput.value.trim();
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    const matches = (text) => words.every((w) => text.toLowerCase().includes(w));
    const pick = (run) => (e) => { closePop('palette'); run(e); };
    const items = [];
    for (const tab of S.tabs) {
      if (tab.id === S.activeId || !matches(`${tab.title} ${tab.url}`)) continue;
      if (items.length >= 5) break;
      items.push({
        icon: tabIcon(tab), main: tab.title, sub: 'Open tab',
        run: pick(() => selectTab(tab.id)),
      });
    }
    for (const [icon, main, run, key] of commands()) {
      if (matches(main)) items.push({ icon, main, key, run: pick(run) });
    }
    if (query) {
      for (const s of found.slice(0, 5)) {
        items.push({ icon: siteIcon(s.url), main: s.title, sub: shortUrl(s.url), run: pick((e) => follow(s.url, e)) });
      }
      const address = looksLikeAddress(query);
      const entry = {
        icon: address ? 'i-globe' : engineIcon(), main: query, sub: address ? 'Go to address' : `Search ${engineName()}`,
        run: pick((e) => follow(query, e)),
      };
      if (address) items.unshift(entry); else items.push(entry);
    }
    palette.set(items);
  }

  paletteInput.addEventListener('input', () => {
    showPalette([]);
    place('palette');
    syncOverlays();
    if (paletteInput.value.trim()) send('autocomplete_query', { query: paletteInput.value });
  });
  paletteInput.addEventListener('keydown', (e) => {
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') { e.preventDefault(); palette.move(e.key === 'ArrowDown' ? 1 : -1); }
    else if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); palette.current()?.run(e); }
  });

  // ---------------------------------------------------------------- find in page

  const findInput = $('find-input');
  let findTimer = 0;
  let findTab = null;

  function openFind() {
    if (!onPage()) return;
    findTab = S.activeId;
    openPop('find');
    findInput.focus();
    findInput.select();
    if (findInput.value) find(true);
  }
  function findAgain(forward) {
    if (!findInput.value || pops.find.hidden) openFind();
    else find(forward);
  }
  function find(forward) {
    if (findInput.value) send('find_in_page', { query: findInput.value, forward });
    else { send('stop_find_in_page'); showFindCount(0, 0); }
  }
  function closeFind(refocus = true) {
    clearTimeout(findTimer);
    if (pops.find.hidden) return;
    closePop('find');
    send('stop_find_in_page');
    showFindCount(0, 0);
    if (refocus) send('focus_page');
  }
  function showFindCount(active, total) {
    const none = !!findInput.value && !total;
    $('find-count').classList.toggle('none', none && !pops.find.hidden);
    setText($('find-count'), !findInput.value ? '' : total ? `${Math.max(1, active)} of ${number(total)}` : 'No matches');
  }
  findInput.addEventListener('input', () => {
    clearTimeout(findTimer);
    findTimer = setTimeout(() => find(true), 120);
  });
  findInput.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); clearTimeout(findTimer); find(!e.shiftKey); }
    else if (e.key === 'Escape') { e.preventDefault(); closeFind(); }
  });
  $('find-next').onclick = () => find(true);
  $('find-prev').onclick = () => find(false);
  $('find-close').onclick = () => closeFind();

