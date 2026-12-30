(() => {
  'use strict';

  const SHORTCUTS_KEY = 'brave_rust_ntp_shortcuts_v2';
  const ICONS_KEY = 'brave_rust_site_icons';
  const MAX_SHORTCUTS = 12;
  const MAX_ICONS = 120;
  const MAX_WALLPAPER_BYTES = 8 * 1024 * 1024;
  const NEWTAB = 'brave://newtab';
  const SETTINGS = 'brave://settings';
  /** Rough cost of one blocked request, the figure Brave uses for its estimate. */
  const MS_PER_BLOCKED = 50;
  const DEFAULT_SHORTCUTS = [
    { name: 'YouTube', url: 'https://www.youtube.com' },
    { name: 'GitHub', url: 'https://github.com' },
    { name: 'Wikipedia', url: 'https://www.wikipedia.org' },
    { name: 'Brave Search', url: 'https://search.brave.com' },
    { name: 'Rust docs', url: 'https://doc.rust-lang.org' },
  ];
  const ENGINES = { google: 'Google', brave: 'Brave Search', duck_duck_go: 'DuckDuckGo', custom: 'your search engine' };
  const PANELS = { bookmarks: 'Bookmarks', history: 'History', downloads: 'Downloads' };

  const S = {
    isPrivate: false,
    maximized: false,
    fullscreen: false,
    tabs: [],
    activeId: null,
    bookmarked: false,
    panel: 'none',
    settings: {},
    stats: {},
    shields: { tab_id: null, domain: '', site_enabled: true, tab_blocked: 0 },
    zoom: 100,
    bookmarks: [],
    history: [],
    downloads: [],
    frequent: [],
    restorable: 0,
    passwords: [],
    never: [],
    revealed: new Map(),
    pageLogins: [],
    wallpaperUrl: null,
    shortcuts: [],
    icons: {},
  };

  // ---------------------------------------------------------------- helpers

  const root = document.documentElement;
  const $ = (id) => document.getElementById(id);
  const send = (cmd, args) => window.ipc && window.ipc.postMessage(JSON.stringify({ cmd, ...args }));
  const setText = (el, text) => { if (el.textContent !== text) el.textContent = text; };
  const number = (n) => Number(n || 0).toLocaleString();

  function h(tag, props, ...children) {
    const el = document.createElement(tag);
    for (const [key, value] of Object.entries(props || {})) {
      if (key.startsWith('aria-') && value != null) { el.setAttribute(key, String(value)); continue; }
      if (value === undefined || value === null || value === false) continue;
      if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
      else if (key === 'class') el.className = value;
      else el.setAttribute(key, value === true ? '' : value);
    }
    el.append(...children.filter((c) => c !== null && c !== undefined && c !== false));
    return el;
  }

  function svg(name) {
    const el = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
    use.setAttribute('href', '#' + name);
    el.append(use);
    return el;
  }

  function parseUrl(url) {
    try { return new URL(url); } catch { return null; }
  }
  const hostOf = (url) => (parseUrl(url)?.hostname || '').replace(/^www\./, '');
  const isWeb = (url) => /^https?:\/\//i.test(url || '');
  const isNewTab = (url) => !url || url === NEWTAB;
  const isSettings = (url) => /^brave:\/\/settings(\/|$)/i.test(url || '');
  const shortUrl = (url) => url.replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '');

  function bytes(n) {
    if (!n) return '0 KB';
    const units = ['KB', 'MB', 'GB'];
    let v = n / 1024;
    let i = 0;
    while (v >= 1000 && i < units.length - 1) { v /= 1024; i++; }
    return `${v < 10 && i ? v.toFixed(1) : Math.round(v)} ${units[i]}`;
  }

  /** Site icon, falling back to the first letter of the site's name. */
  function siteIcon(url, src, cls = 'icon', name = hostOf(url)) {
    const box = h('span', { class: cls, 'aria-hidden': 'true' });
    const letter = () => {
      box.classList.add('letter');
      box.replaceChildren([...(name || '?')][0]);
    };
    const host = hostOf(url);
    const icon = src || S.icons[host] || S.icons[Object.keys(S.icons).find((known) => host && known.endsWith(`.${host}`))];
    if (!icon) { letter(); return box; }
    const img = h('img', { alt: '', draggable: 'false', referrerpolicy: 'no-referrer' });
    img.addEventListener('error', letter, { once: true });
    img.src = icon;
    box.append(img);
    return box;
  }

  function load(key, fallback) {
    try { return JSON.parse(localStorage.getItem(key)) ?? fallback; } catch { return fallback; }
  }
  function store(key, value) {
    if (S.isPrivate) return false;
    try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* storage full or blocked */ }
  }

  function rememberIcons() {
    if (S.isPrivate) return false;
    let changed = false;
    for (const tab of S.tabs) {
      const host = hostOf(tab.url);
      // Only plain addresses: inline icons would fill the storage quota.
      if (!host || !isWeb(tab.favicon) || S.icons[host] === tab.favicon) continue;
      delete S.icons[host];
      S.icons[host] = tab.favicon;
      changed = true;
    }
    if (!changed) return false;
    const hosts = Object.keys(S.icons);
    for (const host of hosts.slice(0, Math.max(0, hosts.length - MAX_ICONS))) delete S.icons[host];
    store(ICONS_KEY, S.icons);
    return true;
  }

  /** Remembered icons name the sites they came from, so they go with history. */
  function forgetIcons() {
    S.icons = {};
    store(ICONS_KEY, S.icons);
  }

  const activeTab = () => S.tabs.find((t) => t.id === S.activeId);
  const onPage = () => { const t = activeTab(); return !!t && !isNewTab(t.url) && !isSettings(t.url); };
  const engineName = () => ENGINES[S.settings.search_engine?.kind] || 'Google';

  /** Follow a link: plain click here, Ctrl or middle click in a background tab. */
  function follow(url, event) {
    if (event && (event.ctrlKey || event.button === 1)) send('new_tab', { url, background: true });
    else send('navigate', { input: url });
  }
  const linkEvents = (url, after) => ({
    onclick: (e) => { follow(url, e); after?.(); },
    onauxclick: (e) => { if (e.button === 1) { follow(url, e); after?.(); } },
  });

  // ---------------------------------------------------------------- popovers

  const pops = {
    suggest: $('pop-suggest'),
    shields: $('pop-shields'),
    menu: $('pop-menu'),
    tab: $('pop-tab'),
    find: $('pop-find'),
    zoom: $('pop-zoom'),
    palette: $('pop-palette'),
    logins: $('pop-logins'),
    save: $('pop-save'),
    toast: $('pop-toast'),
  };
  // These stay when focus moves to the page; the rest close like menus do.
  const STICKY = new Set(['find', 'save', 'toast']);
  const anchors = { shields: $('btn-shields'), menu: $('btn-menu'), zoom: $('btn-zoom'), logins: $('btn-passwords') };
  /** The login field of the page the logins popover hangs from, if any. */
  let loginField = null;
  let overlayFrame = 0;

  /** Tell the host which boxes must show above the page. */
  function syncOverlays() {
    if (overlayFrame) return;
    overlayFrame = requestAnimationFrame(() => {
      overlayFrame = 0;
      const scale = window.devicePixelRatio || 1;
      const rects = Object.values(pops).filter((el) => !el.hidden).map((el) => {
        const r = el.getBoundingClientRect();
        const x = Math.round(r.left * scale);
        const y = Math.round(r.top * scale);
        return {
          x, y,
          w: Math.round(r.right * scale) - x,
          h: Math.round(r.bottom * scale) - y,
          r: Math.round(10 * scale),
        };
      });
      send('set_overlay', { rects });
    });
  }

  function place(name) {
    const el = pops[name];
    const style = el.style;
    const page = pageRect();
    const put = (left, top) => {
      const maxLeft = innerWidth - el.offsetWidth - 8;
      style.left = `${Math.round(Math.max(8, Math.min(left, maxLeft)))}px`;
      style.top = `${Math.round(top)}px`;
    };
    if (name === 'suggest') {
      const box = $('omnibox-wrap').getBoundingClientRect();
      style.width = `${Math.round(box.width)}px`;
      put(box.left, box.bottom + 3);
    } else if (name === 'logins' && loginField) {
      const zoom = S.zoom / 100;
      const below = page.top + (loginField.y + loginField.h) * zoom + 4;
      const above = page.top + loginField.y * zoom - el.offsetHeight - 4;
      put(page.left + loginField.x * zoom, below + el.offsetHeight > page.bottom ? above : below);
    } else if (name === 'save') {
      put(page.right - el.offsetWidth - 16, page.top + 8);
    } else if (anchors[name]) {
      const a = anchors[name].getBoundingClientRect();
      style.maxHeight = `${Math.round(innerHeight - page.top - 12)}px`;
      put(a.right - el.offsetWidth, a.bottom + 5);
    } else if (name === 'find') {
      put(page.right - el.offsetWidth - 16, page.top + 8);
    } else if (name === 'palette') {
      put((innerWidth - el.offsetWidth) / 2, Math.max(page.top + 16, innerHeight * 0.14));
    } else if (name === 'toast') {
      put(page.left + (page.width - el.offsetWidth) / 2, page.bottom - el.offsetHeight - 20);
    }
  }

  /** Where the page sits. The New Tab Page has the same box, but may be hidden. */
  function pageRect() {
    if (S.fullscreen && onPage()) return new DOMRect(0, 0, innerWidth, innerHeight);
    const css = getComputedStyle(root);
    const px = (v) => parseFloat(css.getPropertyValue(v));
    const top = $('toolbar').getBoundingClientRect().bottom + $('bookmarks-bar').offsetHeight;
    const inset = S.maximized ? 0 : px('--inset');
    const left = root.dataset.layout === 'vertical' ? $('tabbar').offsetWidth : inset;
    const right = S.panel !== 'none' ? px('--panel-w') : inset;
    return new DOMRect(left, top, innerWidth - left - right, innerHeight - top - inset);
  }

  function openPop(name) {
    for (const other of Object.keys(pops)) {
      if (other !== name && !STICKY.has(other)) closePop(other);
    }
    pops[name].hidden = false;
    anchors[name]?.setAttribute('aria-expanded', 'true');
    place(name);
    syncOverlays();
  }

  function closePop(name) {
    if (pops[name].hidden) return;
    pops[name].hidden = true;
    anchors[name]?.setAttribute('aria-expanded', 'false');
    if (name === 'suggest') $('omnibox').setAttribute('aria-expanded', 'false');
    syncOverlays();
  }

  function closeMenus() {
    for (const name of Object.keys(pops)) if (!STICKY.has(name)) closePop(name);
  }

  const togglePop = (name) => (pops[name].hidden ? openPop(name) : closePop(name));

  addEventListener('blur', closeMenus);
  addEventListener('resize', () => {
    closeMenus();
    for (const name of STICKY) if (!pops[name].hidden) place(name);
    syncOverlays();
  });
  addEventListener('mousedown', (e) => {
    if (e.target.closest('.pop') || e.target.closest('[aria-haspopup], #btn-zoom, #omnibox-wrap')) return;
    closeMenus();
  }, true);
  addEventListener('contextmenu', (e) => e.preventDefault());
  addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    const open = Object.keys(pops).some((n) => !STICKY.has(n) && !pops[n].hidden);
    if (open) { closeMenus(); send('focus_page'); }
    else if (!pops.find.hidden) closeFind();
  });

  let toastTimer = 0;
  function toast(message) {
    clearTimeout(toastTimer);
    setText(pops.toast, message);
    openPopQuietly('toast');
    toastTimer = setTimeout(() => closePop('toast'), 2800);
  }
  function openPopQuietly(name) {
    pops[name].hidden = false;
    place(name);
    syncOverlays();
  }

  // Menus: arrow keys move, Enter activates.
  function buildMenu(name, items) {
    const el = pops[name];
    el.replaceChildren(...items.map((item) => {
      if (item === '-') return h('hr');
      if (item instanceof Node) return item;
      const [icon, label, action, key, disabled] = item;
      return h('button', {
        class: 'item', type: 'button', role: 'menuitem', disabled,
        onclick: () => { closePop(name); action(); },
      }, svg(icon), h('span', null, label), key && h('kbd', null, key));
    }));
  }
  for (const el of [pops.menu, pops.tab]) {
    el.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      e.preventDefault();
      const items = [...el.querySelectorAll('button:not(:disabled)')];
      const at = items.indexOf(document.activeElement);
      const step = e.key === 'ArrowDown' ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    });
  }

  // ---------------------------------------------------------------- window

  // Empty toolbar and tab-bar space drags the window.
  for (const area of document.querySelectorAll('.toolbar, .tabbar')) {
    area.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || !e.target.matches('[data-drag], .group, .foot')) return;
      if (e.detail === 2) send('toggle_maximize_window');
      else send('start_window_drag');
    });
  }
  for (const edge of document.querySelectorAll('.edges i')) {
    edge.addEventListener('mousedown', (e) => {
      if (e.button === 0) send('start_window_resize', { edge: edge.dataset.edge });
    });
  }
  $('btn-min').onclick = () => send('minimize_window');
  $('btn-max').onclick = () => send('toggle_maximize_window');
  $('btn-close').onclick = () => send('close_window');

  function renderWindowState() {
    document.body.classList.toggle('maximized', S.maximized);
    document.body.classList.toggle('fullscreen', S.fullscreen);
    $('max-icon').setAttribute('href', S.maximized ? '#i-restore' : '#i-maximize');
    $('btn-max').title = S.maximized ? 'Restore' : 'Maximize';
  }

  // ---------------------------------------------------------------- tabs

  const nodes = new Map();
  let drag = null;

  function tabNode(tab) {
    const title = h('span', { class: 'title' });
    const sound = h('button', { class: 'sound', type: 'button', tabindex: '-1' });
    const close = h('button', { class: 'close', type: 'button', tabindex: '-1', title: 'Close tab (Ctrl+W)', 'aria-label': 'Close tab' }, svg('i-close'));
    const el = h('div', { class: 'tab', role: 'tab', tabindex: '0' }, h('span', { class: 'icon' }), title, sound, close);
    const id = tab.id;
    sound.onclick = (e) => { e.stopPropagation(); send('toggle_mute_tab', { tab_id: id }); };
    close.onclick = (e) => { e.stopPropagation(); send('close_tab', { tab_id: id }); };
    el.onauxclick = (e) => { if (e.button === 1) send('close_tab', { tab_id: id }); };
    el.oncontextmenu = (e) => tabMenu(id, e.clientX, e.clientY);
    el.onkeydown = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); send('select_tab', { tab_id: id }); } };
    el.onpointerdown = (e) => startTabDrag(e, id, el);
    return { el, title, sound, key: '', iconKey: '' };
  }

  function renderTabs() {
    const seen = new Set();
    const lists = { true: $('tabs-pinned'), false: $('tabs') };
    const position = { true: 0, false: 0 };
    for (const tab of S.tabs) {
      seen.add(tab.id);
      let node = nodes.get(tab.id);
      if (!node) nodes.set(tab.id, (node = tabNode(tab)));
      paintTab(node, tab);
      if (drag) continue;
      const list = lists[tab.is_pinned];
      const at = position[tab.is_pinned]++;
      if (list.children[at] !== node.el) list.insertBefore(node.el, list.children[at] || null);
    }
    for (const [id, node] of nodes) {
      if (!seen.has(id)) { node.el.remove(); nodes.delete(id); }
    }
  }

  function paintTab(node, tab) {
    const active = tab.id === S.activeId;
    const title = tab.title || shortUrl(tab.url);
    const key = [active, title, tab.sleep_state, tab.is_audible, tab.is_muted].join('\u0001');
    if (node.key !== key) {
      const wasActive = node.el.getAttribute('aria-selected') === 'true';
      node.key = key;
      node.el.setAttribute('aria-selected', active);
      node.el.classList.toggle('asleep', tab.sleep_state !== 'active');
      node.el.title = title;
      setText(node.title, title);
      node.sound.hidden = !(tab.is_audible || tab.is_muted);
      node.sound.replaceChildren(svg(tab.is_muted ? 'i-muted' : 'i-sound'));
      node.sound.title = tab.is_muted ? 'Unmute tab (Ctrl+M)' : 'Mute tab (Ctrl+M)';
      node.sound.setAttribute('aria-label', node.sound.title);
      if (active && !wasActive) requestAnimationFrame(() => node.el.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
    }
    const iconKey = tab.is_loading ? 'loading' : `${tab.favicon || ''}|${hostOf(tab.url)}`;
    if (node.iconKey !== iconKey) {
      node.iconKey = iconKey;
      let icon;
      if (tab.is_loading) icon = h('span', { class: 'icon spin' });
      else if (isNewTab(tab.url)) icon = h('span', { class: 'icon' }, svg('i-window'));
      else if (isSettings(tab.url)) icon = h('span', { class: 'icon' }, svg('i-settings'));
      else icon = siteIcon(tab.url, tab.favicon);
      node.el.firstChild.replaceWith(icon);
    }
  }

  /** Select on press; past a few pixels the press becomes a reorder. */
  function startTabDrag(e, id, el) {
    if (e.button !== 0 || e.target.closest('button')) return;
    if (id !== S.activeId) send('select_tab', { tab_id: id });
    const start = { x: e.clientX, y: e.clientY };
    const vertical = root.dataset.layout === 'vertical' && getComputedStyle(el.parentElement).display !== 'grid';
    let moved = false;
    el.setPointerCapture(e.pointerId);
    const move = (ev) => {
      if (!moved && Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
      if (!moved) { moved = true; drag = id; el.classList.add('dragging'); }
      for (const other of el.parentElement.children) {
        if (other === el) continue;
        const r = other.getBoundingClientRect();
        const inside = vertical
          ? ev.clientY > r.top && ev.clientY < r.bottom
          : ev.clientX > r.left && ev.clientX < r.right && ev.clientY > r.top - 40 && ev.clientY < r.bottom + 40;
        if (!inside) continue;
        const after = el.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING;
        other[after ? 'after' : 'before'](el);
        break;
      }
    };
    const end = () => {
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', end);
      el.removeEventListener('pointercancel', end);
      if (!moved) return;
      el.classList.remove('dragging');
      drag = null;
      const order = [...document.querySelectorAll('.tab')];
      send('move_tab', { tab_id: id, to_index: order.indexOf(el) });
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', end);
    el.addEventListener('pointercancel', end);
  }

  $('tabs').addEventListener('wheel', (e) => {
    if (root.dataset.layout === 'top' && e.deltaY) $('tabs').scrollLeft += e.deltaY;
  }, { passive: true });
  $('btn-new-tab').onclick = () => send('new_tab');

  function copyText(text) {
    const area = h('textarea', { style: 'position:fixed;opacity:0' });
    area.value = text;
    document.body.append(area);
    area.select();
    document.execCommand('copy');
    area.remove();
  }

  function tabMenu(id, x, y) {
    const tab = S.tabs.find((t) => t.id === id);
    if (!tab) return;
    const at = S.tabs.indexOf(tab);
    const args = { tab_id: id };
    const others = S.tabs.some((t) => t.id !== id && !t.is_pinned);
    const later = S.tabs.some((t, i) => i > at && !t.is_pinned);
    buildMenu('tab', [
      ['i-pin', tab.is_pinned ? 'Unpin' : 'Pin', () => send('toggle_pin_tab', args)],
      [tab.is_muted ? 'i-sound' : 'i-muted', tab.is_muted ? 'Unmute' : 'Mute', () => send('toggle_mute_tab', args), 'Ctrl+M'],
      ['i-plus', 'Duplicate', () => send('duplicate_tab', args)],
      ['i-copy', 'Copy address', () => { copyText(tab.url); toast('Address copied'); }, '', isNewTab(tab.url)],
      '-',
      ['i-close', 'Close', () => send('close_tab', args), 'Ctrl+W'],
      ['i-close', 'Close other tabs', () => send('close_other_tabs', args), '', !others],
      ['i-close', root.dataset.layout === 'vertical' ? 'Close tabs below' : 'Close tabs to the right', () => send('close_tabs_after', args), '', !later],
      ['i-undo', 'Reopen closed tab', () => send('reopen_closed_tab'), 'Ctrl+Shift+T'],
    ]);
    openPop('tab');
    const el = pops.tab;
    el.style.left = `${Math.round(Math.min(x, innerWidth - el.offsetWidth - 8))}px`;
    el.style.top = `${Math.round(Math.min(y, innerHeight - el.offsetHeight - 8))}px`;
    el.querySelector('button').focus({ preventScroll: true });
  }

  // ---------------------------------------------------------------- toolbar

  $('btn-sidebar').onclick = () => pushSettings({ sidebar_collapsed: !S.settings.sidebar_collapsed });
  $('btn-back').onclick = () => send('go_back');
  $('btn-forward').onclick = () => send('go_forward');
  $('btn-reload').onclick = () => send(activeTab()?.is_loading ? 'stop_loading' : 'reload');
  $('btn-star').onclick = () => send('toggle_current_bookmark');
  $('btn-downloads').onclick = () => togglePanel('downloads');
  $('btn-shields').onclick = () => togglePop('shields');
  $('btn-zoom').onclick = () => togglePop('zoom');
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
      ['i-plus', 'New tab', () => send('new_tab'), 'Ctrl+T'],
      ['i-window', 'New window', () => send('new_window'), 'Ctrl+N'],
      ['i-private', 'New private window', () => send('new_private_window'), 'Ctrl+Shift+N'],
      ['i-undo', 'Reopen closed tab', () => send('reopen_closed_tab'), 'Ctrl+Shift+T'],
      '-',
      ['i-bookmarks', 'Bookmarks', () => togglePanel('bookmarks'), 'Ctrl+Shift+O'],
      ['i-history', 'History', () => togglePanel('history'), 'Ctrl+H'],
      ['i-download', 'Downloads', () => togglePanel('downloads'), 'Ctrl+J'],
      ['i-key', 'Passwords', () => openSettings('passwords')],
      ['i-puzzle', 'Extensions', () => openSettings('extensions')],
      '-',
      h('div', { class: 'zoom' },
        h('span', null, 'Zoom'),
        zoomButton('i-minimize', 'Zoom out', -10), zoomValue, zoomButton('i-plus', 'Zoom in', 10),
        h('button', { class: 'tool small', type: 'button', title: 'Full screen (F11)', 'aria-label': 'Full screen', onclick: () => { closePop('menu'); send('toggle_fullscreen'); } }, svg('i-fullscreen'))),
      '-',
      ['i-search', 'Find in page', openFind, 'Ctrl+F', !page],
      ['i-print', 'Print', () => send('print_page'), 'Ctrl+P', !page],
      ['i-code', 'Developer tools', () => send('open_dev_tools'), 'F12', !page],
      ['i-sleep', 'Put background tabs to sleep', () => send('sleep_inactive_tabs')],
      '-',
      ['i-search', 'Commands', openPalette, 'Ctrl+Shift+P'],
      ['i-settings', 'Settings', () => openSettings()],
      ['i-exit', 'Exit', () => send('exit_app')],
    ];
  }

  function renderToolbar() {
    const tab = activeTab();
    const page = onPage();
    const secure = page && tab.url.startsWith('https:');
    $('btn-back').disabled = !tab?.can_go_back;
    $('btn-forward').disabled = !tab?.can_go_forward;
    const loading = !!tab?.is_loading;
    $('reload-icon').setAttribute('href', loading ? '#i-close' : '#i-reload');
    $('btn-reload').title = loading ? 'Stop loading' : 'Reload (Ctrl+R)';
    $('btn-reload').disabled = !page;
    $('progress').classList.toggle('on', loading);

    const insecure = page && tab.url.startsWith('http:');
    $('omnibox-icon-use').setAttribute('href', secure ? '#i-lock' : insecure ? '#i-warning' : '#i-search');
    $('omnibox-icon').classList.toggle('insecure', insecure);
    $('omnibox-wrap').title = insecure ? 'Not secure: others on the network can read this page' : '';

    $('btn-star').hidden = !page || S.isPrivate;
    $('btn-star').setAttribute('aria-pressed', S.bookmarked);
    $('btn-star').title = S.bookmarked ? 'Remove bookmark (Ctrl+D)' : 'Bookmark this page (Ctrl+D)';

    if (document.activeElement !== omni) showAddress();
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
    $('shields-count').hidden = !on || !here;
    setText($('shields-count'), here > 999 ? '999+' : String(here));
    if (!web) { closePop('shields'); return; }
    setText($('shields-site'), S.shields.domain || hostOf(tab.url));
    setText($('shields-state'), on ? 'Ads and trackers are blocked' : 'Nothing is blocked on this site');
    $('shields-toggle').setAttribute('aria-checked', on);
    setText($('shields-here'), number(here));
    setText($('shields-ads'), number(S.stats.ads_blocked));
    setText($('shields-trackers'), number(S.stats.trackers_blocked));
  }
  $('shields-toggle').onclick = () => {
    const domain = S.shields.domain || parseUrl(activeTab()?.url)?.hostname;
    if (domain) send('toggle_site_shields', { domain, enabled: $('shields-toggle').getAttribute('aria-checked') !== 'true' });
  };

  function renderZoom() {
    const label = `${S.zoom}%`;
    $('btn-zoom').hidden = S.zoom === 100 && pops.zoom.hidden;
    setText($('btn-zoom'), label);
    setText($('zoom-value'), label);
    setText($('set-zoom'), label);
    const inMenu = document.getElementById('menu-zoom-value');
    if (inMenu) setText(inMenu, label);
  }
  for (const id of ['zoom-out', 'set-zoom-out']) document.getElementById(id).onclick = () => send('set_zoom', { delta: -10 });
  for (const id of ['zoom-in', 'set-zoom-in']) document.getElementById(id).onclick = () => send('set_zoom', { delta: 10 });
  $('zoom-reset').onclick = () => { send('set_zoom', { delta: 0 }); closePop('zoom'); };

  // ---------------------------------------------------------------- pick lists (address bar, palette)

  /** A list driven from a text field: arrows move, Enter picks. */
  function pickList(list, input) {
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
  const suggestions = pickList($('suggest-list'), omni);
  let typed = '';
  let deleting = false;

  function showAddress() {
    const url = activeTab()?.url;
    const display = $('omnibox-display');
    if (isNewTab(url)) {
      omni.value = '';
      display.replaceChildren(`Search ${engineName()} or enter an address`);
      return;
    }
    omni.value = url;
    const u = isSettings(url) ? null : parseUrl(url);
    if (!u || !u.host) { display.replaceChildren(h('b', null, url)); return; }
    const rest = url.slice(url.indexOf(u.host) + u.host.length).replace(/^\/$/, '');
    let tail = rest;
    try { tail = decodeURI(rest); } catch { /* keep it encoded */ }
    display.replaceChildren(h('b', null, u.host.replace(/^www\./, '')), tail);
  }

  function showSuggestions(query, found) {
    const go = (input) => (e) => {
      closePop('suggest');
      if (e?.altKey || e?.ctrlKey || e?.button === 1) send('new_tab', { url: input, background: !e.altKey });
      else send('navigate', { input });
    };
    const text = omni.value;
    const items = [looksLikeAddress(text)
      ? { icon: 'i-forward', main: text, sub: 'Go to address', run: go(text) }
      : { icon: 'i-search', main: text, sub: `Search ${engineName()}`, run: go(text) }];
    const needle = query.toLowerCase();
    for (const tab of S.tabs) {
      if (items.length > 2 || tab.id === S.activeId || isNewTab(tab.url)) continue;
      if (!`${tab.title} ${tab.url}`.toLowerCase().includes(needle)) continue;
      items.push({
        url: tab.url, icon: siteIcon(tab.url, tab.favicon), main: tab.title, sub: 'Switch to this tab',
        run: () => { closePop('suggest'); send('select_tab', { tab_id: tab.id }); },
      });
    }
    for (const s of found) {
      if (items.length >= 8) break;
      if (s.url === text || items.some((i) => i.url === s.url)) continue;
      items.push({ icon: siteIcon(s.url), main: s.title, sub: shortUrl(s.url), fill: s.url, run: go(s.url) });
    }
    suggestions.set(items);
    omni.setAttribute('aria-expanded', 'true');
    openPop('suggest');
  }

  /** Complete the site name of the best match, selected so typing replaces it. */
  function completeInline(query, found) {
    if (deleting || !query || /[\s/]/.test(query) || omni.selectionStart !== query.length) return;
    for (const s of found) {
      const host = hostOf(s.url);
      if (host.startsWith(query.toLowerCase()) && host.length > query.length) {
        omni.value = query + host.slice(query.length);
        omni.setSelectionRange(query.length, host.length);
        return;
      }
    }
  }

  omni.addEventListener('focus', () => {
    typed = '';
    closePop('palette');
    if (!isNewTab(activeTab()?.url)) omni.value = activeTab().url;
    requestAnimationFrame(() => { if (document.activeElement === omni && !typed) omni.select(); });
  });
  omni.addEventListener('blur', () => { closePop('suggest'); showAddress(); });
  omni.addEventListener('input', (e) => {
    typed = omni.value;
    deleting = (e.inputType || '').startsWith('delete');
    if (!typed.trim()) { closePop('suggest'); return; }
    send('autocomplete_query', { query: typed });
  });
  omni.addEventListener('keydown', (e) => {
    const open = !pops.suggest.hidden;
    if ((e.key === 'ArrowDown' || e.key === 'ArrowUp') && open) {
      e.preventDefault();
      suggestions.move(e.key === 'ArrowDown' ? 1 : -1);
      omni.value = suggestions.current().fill || typed;
    } else if (e.key === 'Enter' && !e.isComposing) {
      e.preventDefault();
      const picked = open && suggestions.at > 0 ? suggestions.current() : null;
      const input = omni.value.trim();
      if (picked) picked.run(e);
      else if (input) {
        closePop('suggest');
        if (e.altKey) send('new_tab', { url: input });
        else send('navigate', { input });
      }
      omni.blur();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      if (open) { closePop('suggest'); omni.value = typed; return; }
      omni.blur();
      send('focus_page');
    }
  });

  function focusAddress() {
    // In full screen the toolbar is out of sight; the palette takes addresses too.
    if (S.fullscreen && onPage()) { openPalette(); return; }
    omni.focus();
    omni.select();
  }

  // ---------------------------------------------------------------- command palette

  const paletteInput = $('palette-input');
  const palette = pickList($('palette-list'), paletteInput);

  function commands() {
    const tab = activeTab();
    const page = onPage();
    const vertical = S.settings.tab_layout === 'vertical';
    const id = { tab_id: S.activeId };
    const theme = (value) => () => pushSettings({ theme: value });
    return [
      ['i-plus', 'New tab', () => send('new_tab'), 'Ctrl+T'],
      ['i-window', 'New window', () => send('new_window'), 'Ctrl+N'],
      ['i-private', 'New private window', () => send('new_private_window'), 'Ctrl+Shift+N'],
      ['i-undo', 'Reopen closed tab', () => send('reopen_closed_tab'), 'Ctrl+Shift+T'],
      S.restorable && ['i-undo', 'Reopen tabs from last time', () => send('restore_session')],
      page && ['i-star', S.bookmarked ? 'Remove bookmark' : 'Bookmark this page', () => send('toggle_current_bookmark'), 'Ctrl+D'],
      page && ['i-search', 'Find in page', openFind, 'Ctrl+F'],
      ['i-pin', tab?.is_pinned ? 'Unpin this tab' : 'Pin this tab', () => send('toggle_pin_tab', id)],
      ['i-muted', tab?.is_muted ? 'Unmute this tab' : 'Mute this tab', () => send('toggle_mute_tab', id), 'Ctrl+M'],
      ['i-plus', 'Duplicate this tab', () => send('duplicate_tab', id)],
      ['i-close', 'Close other tabs', () => send('close_other_tabs', id)],
      ['i-sleep', 'Put background tabs to sleep', () => send('sleep_inactive_tabs')],
      ['i-bookmarks', 'Bookmarks', () => togglePanel('bookmarks'), 'Ctrl+Shift+O'],
      ['i-history', 'History', () => togglePanel('history'), 'Ctrl+H'],
      ['i-download', 'Downloads', () => togglePanel('downloads'), 'Ctrl+J'],
      ['i-key', 'Passwords', () => openSettings('passwords')],
      ['i-puzzle', 'Extensions', () => openSettings('extensions')],
      ['i-settings', 'Settings', () => openSettings()],
      ['i-tabs-side', vertical ? 'Move tabs to the top' : 'Move tabs to the side', () => pushSettings({ tab_layout: vertical ? 'top' : 'vertical' })],
      vertical && ['i-sidebar', S.settings.sidebar_collapsed ? 'Expand sidebar' : 'Collapse sidebar', () => pushSettings({ sidebar_collapsed: !S.settings.sidebar_collapsed }), 'Ctrl+Shift+B'],
      ['i-settings', 'Use light theme', theme('light')],
      ['i-settings', 'Use dark theme', theme('dark')],
      ['i-settings', 'Use system theme', theme('system')],
      ['i-fullscreen', S.fullscreen ? 'Leave full screen' : 'Full screen', () => send('toggle_fullscreen'), 'F11'],
      page && ['i-print', 'Print', () => send('print_page'), 'Ctrl+P'],
      page && ['i-code', 'Developer tools', () => send('open_dev_tools'), 'F12'],
    ].filter(Boolean);
  }

  function openPalette() {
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
        icon: isNewTab(tab.url) ? 'i-window' : siteIcon(tab.url, tab.favicon), main: tab.title, sub: 'Open tab',
        run: pick(() => send('select_tab', { tab_id: tab.id })),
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
        icon: address ? 'i-forward' : 'i-search', main: query, sub: address ? 'Go to address' : `Search ${engineName()}`,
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

  // ---------------------------------------------------------------- side panel

  const togglePanel = (panel) => send('toggle_side_panel', { panel });
  for (const btn of document.querySelectorAll('.foot [data-panel]')) btn.onclick = () => togglePanel(btn.dataset.panel);
  $('btn-panel-close').onclick = () => { if (S.panel !== 'none') togglePanel(S.panel); };

  const openSettings = (section = '') => { closeMenus(); send('open_settings', { section }); };
  for (const btn of document.querySelectorAll('[data-open]')) btn.onclick = () => openSettings(btn.dataset.open);

  function renderPanel() {
    const open = S.panel !== 'none';
    $('panel').hidden = !open;
    document.body.classList.toggle('panel-open', open);
    for (const btn of document.querySelectorAll('.foot [data-panel]')) btn.setAttribute('aria-pressed', btn.dataset.panel === S.panel);
    for (const view of document.querySelectorAll('.view')) view.hidden = view.dataset.view !== S.panel;
    if (!open) return;
    setText($('panel-title'), PANELS[S.panel]);
    for (const name of STICKY) if (!pops[name].hidden) { place(name); syncOverlays(); }
  }

  function entry(url, title, sub, icon) {
    return h('button', { class: 'entry', type: 'button', title: `${title}\n${url}`, ...linkEvents(url) },
      icon || siteIcon(url), h('span', { class: 'text' }, h('span', null, title), h('small', null, sub)));
  }
  const removeButton = (label, action) => h('button', { class: 'tool small act', type: 'button', title: label, 'aria-label': label, onclick: action }, svg('i-close'));

  function renderBookmarks() {
    const words = $('bookmarks-filter').value.toLowerCase().split(/\s+/).filter(Boolean);
    const list = S.bookmarks.filter((b) => words.every((w) => `${b.title} ${b.url}`.toLowerCase().includes(w)));
    $('bookmarks-list').replaceChildren(...list.map((b) => h('li', null,
      entry(b.url, b.title, shortUrl(b.url)),
      !S.isPrivate && removeButton('Remove bookmark', () => send('remove_bookmark', { id: b.id })))));
    $('bookmarks-empty').hidden = list.length > 0;
    setText($('bookmarks-empty'), S.bookmarks.length ? 'No bookmark matches that.' : 'Press Ctrl+D on a page to bookmark it.');
  }
  $('bookmarks-filter').addEventListener('input', renderBookmarks);

  function dayLabel(date) {
    const start = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    const days = Math.round((start(new Date()) - start(date)) / 864e5);
    if (days <= 0) return 'Today';
    if (days === 1) return 'Yesterday';
    return date.toLocaleDateString(undefined, { weekday: days < 7 ? 'long' : undefined, day: 'numeric', month: 'long', year: days > 300 ? 'numeric' : undefined });
  }

  function renderHistory() {
    const out = [];
    let day = '';
    let rows = null;
    for (const e of S.history) {
      const date = new Date(e.last_visited_at * 1000);
      const label = dayLabel(date);
      if (label !== day) {
        day = label;
        rows = h('ul', { class: 'rows' });
        out.push(h('h4', { class: 'day' }, label), rows);
      }
      const time = date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
      const li = h('li', null, entry(e.url, e.title, `${time}  ${shortUrl(e.url)}`));
      if (!S.isPrivate) {
        li.append(removeButton('Remove from history', () => {
          send('delete_history_entry', { id: e.id });
          S.history = S.history.filter((x) => x.id !== e.id);
          renderHistory();
        }));
      }
      rows.append(li);
    }
    $('history-list').replaceChildren(...out);
    $('history-empty').hidden = out.length > 0;
    setText($('history-empty'), $('history-filter').value ? 'Nothing in your history matches that.' : 'Pages you visit show up here.');
    $('history-private').hidden = !S.isPrivate;
    $('btn-history-clear').hidden = S.isPrivate || !S.history.length;
  }
  const queryHistory = () => send('list_history', { query: $('history-filter').value, limit: 200 });
  $('history-filter').addEventListener('input', queryHistory);
  confirmTwice($('btn-history-clear'), 'Delete all history?', () => { $('history-filter').value = ''; forgetIcons(); send('clear_history'); });

  /** First press asks, second press within a few seconds does it. */
  function confirmTwice(btn, question, action) {
    const label = btn.textContent;
    let timer = 0;
    const reset = () => { clearTimeout(timer); timer = 0; btn.textContent = label; };
    btn.addEventListener('click', () => {
      if (timer) { reset(); action(); return; }
      btn.textContent = question;
      timer = setTimeout(reset, 4000);
    });
    btn.addEventListener('blur', reset);
  }

  function renderDownloads() {
    const busy = S.downloads.filter((d) => d.state === 'in_progress');
    $('btn-downloads').hidden = !S.downloads.length;
    const known = busy.filter((d) => d.total_bytes > 0);
    const total = known.reduce((n, d) => n + d.total_bytes, 0);
    const done = known.reduce((n, d) => n + d.received_bytes, 0);
    $('downloads-meter').hidden = !busy.length;
    $('downloads-meter').style.transform = `scaleX(${total ? Math.max(0.05, done / total) : 1})`;
    if (S.panel !== 'downloads') return;
    $('downloads-list').replaceChildren(...S.downloads.map((d) => {
      const part = d.total_bytes ? Math.min(1, d.received_bytes / d.total_bytes) : 0;
      const status = d.state === 'completed' ? `${bytes(d.received_bytes)} from ${hostOf(d.url) || 'this page'}`
        : d.state === 'interrupted' ? 'Stopped before it finished'
          : d.total_bytes ? `${bytes(d.received_bytes)} of ${bytes(d.total_bytes)}` : bytes(d.received_bytes);
      const progress = h('i');
      progress.style.width = `${part * 100}%`;
      return h('li', null, h('button', {
        class: 'entry', type: 'button', title: `Show in folder\n${d.save_path}`,
        onclick: () => send('open_download_folder', { path: d.save_path }),
      }, h('span', { class: 'icon' }, svg(d.state === 'interrupted' ? 'i-warning' : 'i-folder')),
      h('span', { class: 'text' }, h('span', null, d.filename), d.state === 'in_progress' && h('div', { class: 'bar' }, progress), h('small', null, status))));
    }));
    $('downloads-empty').hidden = S.downloads.length > 0;
    $('btn-downloads-clear').hidden = S.downloads.length === busy.length;
  }
  $('btn-downloads-clear').onclick = () => send('clear_downloads');

  function renderExtensions({ extensions, webview_extensions_supported: supported, error }) {
    const row = (x) => {
      const toggle = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': x.enabled, 'aria-label': x.name });
      toggle.onclick = () => {
        x.enabled = !x.enabled;
        toggle.setAttribute('aria-checked', x.enabled);
        send('toggle_extension', { id: x.id, enabled: x.enabled });
      };
      return h('li', null,
        h('span', { class: 'entry' }, h('span', { class: 'text' }, h('span', null, x.name), h('small', { class: 'wrap' }, x.description || x.path || ''))),
        !x.is_builtin && removeButton('Remove extension', () => send('remove_extension', { id: x.id })), toggle);
    };
    $('ext-builtin').replaceChildren(...extensions.filter((x) => x.is_builtin).map(row));
    $('ext-unpacked').replaceChildren(...extensions.filter((x) => !x.is_builtin).map(row));
    $('btn-load-unpacked').disabled = !supported;
    const note = error || (supported ? '' : 'This version of WebView2 cannot run extensions.');
    $('ext-note').hidden = !note;
    setText($('ext-note'), note);
  }
  $('btn-load-unpacked').onclick = () => send('load_unpacked_extension');

  // ---------------------------------------------------------------- settings

  function pushSettings(patch) {
    Object.assign(S.settings, patch);
    renderSettings();
    send('update_settings', { settings: patch });
  }

  function renderSettings() {
    const s = S.settings;
    root.dataset.theme = S.isPrivate ? 'dark' : s.theme;
    root.dataset.accent = s.accent;
    root.dataset.layout = s.tab_layout;
    root.dataset.collapsed = s.sidebar_collapsed;
    root.dataset.bookmarks = s.show_bookmarks_bar;
    const label = s.sidebar_collapsed ? 'Expand sidebar' : 'Collapse sidebar';
    $('btn-sidebar').title = `${label} (Ctrl+Shift+B)`;
    $('btn-sidebar').setAttribute('aria-label', label);

    for (const group of document.querySelectorAll('[data-setting]')) {
      for (const btn of group.children) btn.setAttribute('aria-checked', btn.dataset.value === s[group.dataset.setting]);
    }
    for (const toggle of document.querySelectorAll('[data-toggle]')) toggle.setAttribute('aria-checked', !!s[toggle.dataset.toggle]);

    const kind = s.search_engine?.kind || 'google';
    $('search-engine').value = kind;
    $('search-custom').hidden = kind !== 'custom';
    if (document.activeElement !== $('search-custom-url')) $('search-custom-url').value = s.search_engine?.url_template || '';
    setText($('ntp-engine'), kind === 'custom' ? 'Custom' : ENGINES[kind]);
    if (document.activeElement !== omni) showAddress();
    renderWallpaper();
    for (const name of STICKY) if (!pops[name].hidden) { place(name); syncOverlays(); }
  }

  for (const group of document.querySelectorAll('[data-setting]')) {
    group.addEventListener('click', (e) => {
      const btn = e.target.closest('[data-value]');
      if (btn) pushSettings({ [group.dataset.setting]: btn.dataset.value });
    });
  }
  for (const toggle of document.querySelectorAll('[data-toggle]')) {
    toggle.onclick = () => pushSettings({ [toggle.dataset.toggle]: !S.settings[toggle.dataset.toggle] });
  }
  $('search-engine').onchange = (e) => {
    const kind = e.target.value;
    if (kind === 'custom') { $('search-custom').hidden = false; $('search-custom-url').focus(); }
    else pushSettings({ search_engine: { kind } });
  };
  $('search-custom').onsubmit = (e) => {
    e.preventDefault();
    const template = $('search-custom-url').value.trim();
    if (!isWeb(template) || !template.includes('{query}')) { toast('Enter an address that contains {query}'); return; }
    pushSettings({ search_engine: { kind: 'custom', url_template: template } });
    toast('Search engine saved');
  };
  $('clear-form').onsubmit = (e) => {
    e.preventDefault();
    const picked = { clear_history: $('clear-history').checked, clear_cache: $('clear-cache').checked, clear_cookies: $('clear-cookies').checked };
    if (!Object.values(picked).some(Boolean)) { toast('Choose what to delete first'); return; }
    if (picked.clear_history) forgetIcons();
    send('delete_browsing_data', picked);
  };
  $('btn-sleep').onclick = () => send('sleep_inactive_tabs');

  function renderMemory(m) {
    setText($('mem-private'), bytes(m.total_private_mb * 1024 * 1024));
    setText($('mem-active'), number(m.active_tabs));
    setText($('mem-asleep'), number(m.suspended_tabs + m.unloaded_tabs));
  }

  // The settings page: one section at a time, or every match while searching.
  let settingsShown = false;

  function renderSettingsPage() {
    const url = activeTab()?.url;
    const show = isSettings(url);
    $('settings').hidden = !show;
    if (show && !settingsShown) { $('settings-filter').value = ''; send('settings_ready'); }
    if (!show && settingsShown) { S.revealed.clear(); $('import-done').hidden = true; renderPasswords(); }
    settingsShown = show;
    if (!show) return;

    const known = [...$('settings-nav').querySelectorAll('[data-section]')];
    const wanted = url.slice(SETTINGS.length + 1).toLowerCase();
    const current = known.some((b) => b.dataset.section === wanted) ? wanted : 'appearance';
    const words = $('settings-filter').value.toLowerCase().split(/\s+/).filter(Boolean);
    for (const b of known) {
      if (!words.length && b.dataset.section === current) b.setAttribute('aria-current', 'page');
      else b.removeAttribute('aria-current');
    }
    let shown = 0;
    for (const block of $('settings-body').querySelectorAll('.block')) {
      const text = block.textContent.toLowerCase();
      block.hidden = words.length ? !words.every((w) => text.includes(w)) : block.dataset.section !== current;
      if (!block.hidden) shown++;
    }
    $('settings-none').hidden = shown > 0;
  }
  $('settings-filter').addEventListener('input', renderSettingsPage);
  $('settings-nav').addEventListener('click', (e) => {
    const btn = e.target.closest('[data-section]');
    if (!btn) return;
    $('settings-filter').value = '';
    $('settings-body').scrollTop = 0;
    send('navigate', { input: `${SETTINGS}/${btn.dataset.section}` });
    renderSettingsPage();
  });

  // ---------------------------------------------------------------- passwords

  const iconButton = (icon, label, onclick) => h('button', { class: 'tool small', type: 'button', title: label, 'aria-label': label, onclick }, svg(icon));

  function renderPasswords() {
    const words = $('passwords-filter').value.toLowerCase().split(/\s+/).filter(Boolean);
    const list = S.passwords.filter((p) => words.every((w) => `${p.origin} ${p.username}`.toLowerCase().includes(w)));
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
    setText($('passwords-empty'), S.passwords.length ? 'No password matches that.' : 'No passwords yet. Import them from Brave or add one.');
    $('passwords-foot').hidden = !S.passwords.length;
    setText($('passwords-count'), S.passwords.length === 1 ? '1 password' : `${number(S.passwords.length)} passwords`);
    $('never-card').hidden = !S.never.length;
    $('never-list').replaceChildren(...S.never.map((origin) => h('li', null,
      h('span', { class: 'entry' }, siteIcon(origin), h('span', { class: 'text' }, h('span', null, shortUrl(origin)))),
      iconButton('i-close', 'Offer to save here again', () => send('allow_password_site', { origin })))));
  }
  $('passwords-filter').addEventListener('input', renderPasswords);
  $('btn-import').onclick = () => { $('import-done').hidden = true; send('import_passwords'); };
  $('btn-import-delete').onclick = () => { $('import-done').hidden = true; send('delete_import_file'); };
  confirmTwice($('btn-passwords-clear'), 'Delete every password?', () => send('delete_all_passwords'));
  $('btn-password-add').onclick = () => { $('password-form').reset(); $('password-dialog').showModal(); $('password-url').focus(); };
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

  // Which logins fit the page: asked once per tab and site.
  let askedFor = '';
  function askPageLogins(tab, again = false) {
    const key = `${tab?.id} ${isWeb(tab?.url) ? parseUrl(tab.url)?.origin : ''}`;
    if (key === askedFor && !again) return;
    askedFor = key;
    if (isWeb(tab?.url)) send('list_page_logins');
    else { S.pageLogins = []; $('btn-passwords').hidden = true; }
  }

  function fillLogins(logins) {
    const here = hostOf(activeTab()?.url);
    $('logins-list').replaceChildren(...logins.map((p) => {
      const host = hostOf(p.origin);
      // Pressing already moves focus out of the page's field, so act on the press.
      const pick = (e) => { e.preventDefault(); quietUntil = Date.now() + 1000; closePop('logins'); send('fill_password', { id: p.id }); };
      return h('li', null, h('button', { class: 'entry', type: 'button', onmousedown: (e) => { if (e.button === 0) pick(e); }, onkeydown: (e) => { if (e.key === 'Enter') pick(e); } },
        siteIcon(p.origin), h('span', { class: 'text' }, h('span', null, p.username || 'No username'), h('small', null, host === here ? '••••••••' : `Saved for ${host}`))));
    }));
  }

  let quietUntil = 0;
  let fieldTimer = 0;
  function showLoginField(e) {
    clearTimeout(fieldTimer);
    if (!e.field) {
      if (loginField) fieldTimer = setTimeout(() => { loginField = null; closePop('logins'); }, 200);
      return;
    }
    if (e.tab_id !== S.activeId || !e.logins.length || Date.now() < quietUntil) return;
    loginField = e.field;
    fillLogins(e.logins);
    openPop('logins');
  }
  $('btn-passwords').onclick = () => {
    loginField = null;
    if (!pops.logins.hidden) { closePop('logins'); return; }
    fillLogins(S.pageLogins);
    openPop('logins');
    $('logins-list').querySelector('button')?.focus({ preventScroll: true });
  };
  $('logins-manage').onmousedown = (e) => { e.preventDefault(); openSettings('passwords'); };
  $('logins-manage').onclick = () => openSettings('passwords');

  function askSave(e) {
    setText($('save-title'), `${e.update ? 'Update' : 'Save'} password for ${hostOf(e.origin)}?`);
    setText($('save-user'), e.username || 'No username');
    setText($('save-yes'), e.update ? 'Update' : 'Save');
    openPopQuietly('save');
  }
  const answerSave = (answer) => () => { closePop('save'); send('answer_save_password', { answer }); };
  $('save-yes').onclick = answerSave('save');
  $('save-never').onclick = answerSave('never');
  $('save-later').onclick = answerSave('not_now');

  // ---------------------------------------------------------------- wallpaper

  for (const btn of $('wallpapers').children) {
    const preset = btn.dataset.value;
    if (preset !== 'none' && preset !== 'custom') btn.classList.add(`wp-${preset}`);
    btn.onclick = () => {
      if (preset === 'custom' && !S.settings.custom_wallpaper_file) { $('wallpaper-file').click(); return; }
      S.settings.wallpaper_preset = preset;
      renderWallpaper();
      send('set_wallpaper_preset', { preset });
    };
  }
  $('btn-wallpaper-replace').onclick = () => $('wallpaper-file').click();
  $('wallpaper-file').onchange = (e) => {
    const file = e.target.files[0];
    e.target.value = '';
    if (!file) return;
    if (file.size > MAX_WALLPAPER_BYTES) { toast('Choose an image under 8 MB'); return; }
    const reader = new FileReader();
    reader.onload = () => send('upload_custom_wallpaper', { filename: file.name, data_base64: reader.result });
    reader.onerror = () => toast('That image could not be read');
    reader.readAsDataURL(file);
  };
  $('wallpaper-dim').oninput = (e) => { S.settings.wallpaper_dim = Number(e.target.value); renderWallpaper(); };
  $('wallpaper-dim').onchange = (e) => pushSettings({ wallpaper_dim: Number(e.target.value) });

  function renderWallpaper() {
    const preset = S.settings.wallpaper_preset || 'none';
    const custom = preset === 'custom' && /^\/wallpaper\?v=\d+$/.test(S.wallpaperUrl || '');
    const el = $('ntp-wallpaper');
    const shown = !S.isPrivate && (custom || (preset !== 'none' && preset !== 'custom'));
    $('ntp').classList.toggle('wallpaper', shown);
    el.className = `ntp-wallpaper${shown && !custom ? ` wp-${preset}` : ''}`;
    const dim = (S.settings.wallpaper_dim || 0) / 100;
    el.style.backgroundImage = shown && custom
      ? `linear-gradient(rgb(12 16 20 / ${dim}), rgb(12 16 20 / ${dim})), url("${S.wallpaperUrl}")` : '';
    for (const btn of $('wallpapers').children) btn.setAttribute('aria-checked', btn.dataset.value === preset);
    $('dim-row').hidden = preset !== 'custom';
    $('replace-row').hidden = !S.settings.custom_wallpaper_file;
    $('wallpaper-dim').value = S.settings.wallpaper_dim ?? 30;
  }

  // ---------------------------------------------------------------- new tab page

  let ntpShown = false;

  function renderNtp() {
    const show = !!activeTab() && isNewTab(activeTab().url);
    $('ntp').hidden = !show;
    if (show && !ntpShown) {
      $('ntp-input').value = '';
      renderShortcuts();
      send('ntp_ready');
    }
    if (show && document.activeElement === document.body) $('ntp-input').focus({ preventScroll: true });
    ntpShown = show;
    $('ntp-private').hidden = !S.isPrivate;
    renderNtpStats();
  }

  function renderNtpStats() {
    const n = S.stats.total_blocked || 0;
    setText($('stat-blocked'), number(n));
    setText($('stat-https'), number(S.stats.https_upgrades));
    setText($('stat-time'), duration(n * MS_PER_BLOCKED / 1000));
    $('ntp-stats').hidden = S.isPrivate;
  }

  function duration(seconds) {
    if (seconds < 60) return `${Math.round(seconds)} s`;
    if (seconds < 3600) return `${Math.round(seconds / 60)} min`;
    return `${(seconds / 3600).toFixed(1)} h`;
  }

  function tickClock() {
    const now = new Date();
    setText($('ntp-clock'), now.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }).replace(/\s?[AP]M$/i, ''));
    setTimeout(tickClock, 60000 - (now % 60000) + 20);
  }
  tickClock();
  $('bookmarks-bar-all').onclick = () => togglePanel('bookmarks');

  function renderBookmarksBar() {
    // Oldest first, so a new bookmark does not move the ones you are used to.
    $('bookmarks-bar-empty').hidden = S.bookmarks.length > 0;
    $('bookmarks-bar-list').replaceChildren(...S.bookmarks.slice().reverse().slice(0, 40).map((b) => h('button', { type: 'button', title: b.url, ...linkEvents(b.url) }, siteIcon(b.url), h('span', null, b.title))));
  }

  function renderNtpData() {
    $('ntp-frequent').hidden = !S.frequent.length;
    $('ntp-frequent-list').replaceChildren(...S.frequent.map((e) => h('li', null, entry(e.url, e.title, shortUrl(e.url)))));
    $('ntp-restore').hidden = !S.restorable;
    setText($('ntp-restore-label'), S.restorable === 1 ? 'Reopen the tab from last time' : `Reopen ${S.restorable} tabs from last time`);
  }

  function renderShortcuts() {
    const items = S.shortcuts.map((s, i) => h('div', { class: 'shortcut' },
      h('button', { type: 'button', title: s.url, ...linkEvents(s.url) }, siteIcon(s.url, null, 'tile', s.name), h('span', { class: 'name' }, s.name)),
      !S.isPrivate && h('button', { class: 'tool small remove', type: 'button', title: `Remove ${s.name}`, 'aria-label': `Remove ${s.name}`, onclick: () => { S.shortcuts.splice(i, 1); saveShortcuts(); } }, svg('i-close'))));
    if (!S.isPrivate && items.length < MAX_SHORTCUTS) {
      items.push(h('div', { class: 'shortcut' }, h('button', { type: 'button', onclick: addShortcut }, h('span', { class: 'tile' }, svg('i-plus')), h('span', { class: 'name' }, 'Add'))));
    }
    $('ntp-shortcuts').replaceChildren(...items);
  }

  function saveShortcuts() {
    store(SHORTCUTS_KEY, S.shortcuts);
    renderShortcuts();
  }

  function addShortcut() {
    $('shortcut-form').reset();
    $('shortcut-dialog').showModal();
    $('shortcut-name').focus();
  }
  $('shortcut-cancel').onclick = () => $('shortcut-dialog').close();
  $('shortcut-form').onsubmit = (e) => {
    const raw = $('shortcut-url').value.trim();
    const url = parseUrl(isWeb(raw) ? raw : `https://${raw}`);
    const name = $('shortcut-name').value.trim();
    if (!url || !name || !url.hostname.includes('.')) { e.preventDefault(); $('shortcut-url').select(); return; }
    S.shortcuts.push({ name, url: url.href });
    saveShortcuts();
  };

  $('ntp-form').onsubmit = (e) => {
    e.preventDefault();
    const input = $('ntp-input').value.trim();
    if (input) send('navigate', { input });
  };
  $('ntp-engine').onclick = () => {
    const kinds = ['google', 'brave', 'duck_duck_go'];
    const next = kinds[(kinds.indexOf(S.settings.search_engine?.kind) + 1) % kinds.length];
    pushSettings({ search_engine: { kind: next } });
    $('ntp-input').focus();
  };
  $('ntp-restore').onclick = () => send('restore_session');
  $('ntp-customize').onclick = () => openSettings('newtab');

  // ---------------------------------------------------------------- events from the host

  const named = (tab) => (isNewTab(tab.url) ? { ...tab, title: 'New tab' } : tab);

  function applyTabs(e) {
    const switched = e.active_tab_id !== S.activeId;
    S.tabs = e.tabs.map(named);
    S.activeId = e.active_tab_id;
    S.bookmarked = e.is_current_bookmarked;
    if (switched) {
      closeMenus();
      if (S.activeId !== findTab) closeFind(false);
    }
    renderTabs();
    renderToolbar();
    renderNtp();
    renderSettingsPage();
    if (rememberIcons()) renderBookmarksBar();
  }

  const handlers = {
    init_state(e) {
      S.isPrivate = e.is_private;
      S.maximized = e.is_maximized;
      S.stats = e.stats;
      S.settings = e.settings;
      S.panel = e.side_panel;
      S.icons = load(ICONS_KEY, {});
      const saved = load(SHORTCUTS_KEY, null);
      S.shortcuts = (Array.isArray(saved) ? saved : DEFAULT_SHORTCUTS)
        .filter((s) => s && typeof s.name === 'string' && isWeb(s.url))
        .slice(0, MAX_SHORTCUTS)
        .map((s) => ({ name: s.name, url: s.url }));
      setText($('data-dir'), e.data_dir);
      setText($('app-version'), `Version ${e.version}`);
      renderWindowState();
      renderSettings();
      renderPanel();
      ntpShown = false; // a tab event may have drawn the page before this state arrived
      applyTabs(e);
    },
    tabs_updated: applyTabs,
    tab_updated({ tab }) {
      const at = S.tabs.findIndex((t) => t.id === tab.id);
      if (at < 0) return;
      S.tabs[at] = named(tab);
      const node = nodes.get(tab.id);
      if (node) paintTab(node, S.tabs[at]);
      if (tab.id === S.activeId) { renderToolbar(); renderNtp(); renderSettingsPage(); }
      if (rememberIcons()) renderBookmarksBar();
    },
    shields_updated(e) {
      S.stats = e.stats;
      const tab = S.tabs.find((t) => t.id === e.tab_id);
      if (tab) { tab.shields_blocked = e.tab_blocked; if (e.domain) tab.shields_enabled = e.site_enabled; }
      if (e.tab_id === S.activeId) { S.shields = e; renderShields(); }
    },
    stats_updated(e) { S.stats = e.stats; renderNtpStats(); renderShields(); },
    autocomplete_results({ query, suggestions: found }) {
      if (!pops.palette.hidden) {
        if (query === paletteInput.value) { showPalette(found); place('palette'); syncOverlays(); }
        return;
      }
      if (document.activeElement !== omni || query !== typed) return;
      completeInline(query, found);
      showSuggestions(query, found);
    },
    bookmarks_list(e) { S.bookmarks = e.bookmarks; S.bookmarked = e.is_current_bookmarked; renderBookmarks(); renderBookmarksBar(); renderToolbar(); },
    history_list(e) { S.history = e.entries; renderHistory(); },
    side_panel_changed(e) {
      S.panel = e.panel;
      renderPanel();
      if (e.panel === 'history') { $('history-filter').value = ''; }
      if (e.panel === 'downloads') renderDownloads();
    },
    settings_updated(e) { S.settings = e.settings; renderSettings(); },
    window_state_changed(e) { S.maximized = e.is_maximized; renderWindowState(); },
    memory_updated(e) { renderMemory(e.memory); },
    zoom_changed(e) { S.zoom = e.zoom_percent; renderZoom(); },
    fullscreen_changed(e) { S.fullscreen = e.is_fullscreen; renderWindowState(); },
    downloads_list(e) { S.downloads = e.downloads; renderDownloads(); },
    extensions_list: renderExtensions,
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
    ntp_data(e) { S.frequent = e.frequent; S.restorable = e.restorable_tabs; renderNtpData(); },
    toast(e) { toast(e.message); },
    browsing_data_cleared(e) { toast(e.message); },
    focus_omnibox: focusAddress,
  };

  window.__BRAVE_EVENT__ = (event) => handlers[event.event]?.(event);
  send('ui_ready');
})();
