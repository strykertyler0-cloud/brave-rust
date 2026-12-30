  // State, helpers, popovers and the window frame. The files in this folder are joined
  // into one script, in the order `ui/mod.rs` lists them.

  const ICONS_KEY = 'brave_rust_site_icons';
  /** Longest name of a site that the address bar shows in full. */
  const MAX_HOST = 50;
  const NEWTAB = 'brave://newtab';
  const INSECURE = 'brave://insecure/';
  const ENGINES = {
    google: 'Google', brave: 'Brave Search', duck_duck_go: 'DuckDuckGo', bing: 'Bing',
    ecosia: 'Ecosia', startpage: 'Startpage', custom: 'your search engine',
  };
  const COLORS = { iris: 'Iris', oxide: 'Orange', amber: 'Amber', fern: 'Fern', tide: 'Tide', plum: 'Plum', rose: 'Rose', slate: 'Slate' };

  const S = {
    isPrivate: false,
    maximized: false,
    fullscreen: false,
    tabs: [],
    groups: [],
    splits: [],
    activeId: null,
    bookmarked: false,
    panel: 'none',
    settings: {},
    restartNeeded: false,
    commandKeys: [],
    stats: {},
    shields: { tab_id: null, domain: '', level: 'standard', default_level: 'standard', rule: {}, tab_blocked: 0 },
    gaming: { is_on: false, is_asked: false, game: null, program: null, has_room: false, freed_mb: null },
    lists: { updated_at: null, is_busy: false, has_failed: false },
    zoom: 100,
    bookmarks: [],
    downloads: [],
    extensions: [],
    canExtend: false,
    extensionsNote: '',
    adding: '',
    frequent: [],
    recent: [],
    restorable: 0,
    closed: [],
    sessions: [],
    resources: { tabs: [], other: [], pc_memory_percent: 0 },
    former: [],
    permissions: [],
    weather: null,
    weatherError: '',
    passwords: [],
    never: [],
    revealed: new Map(),
    pageLogins: [],
    wallpaperUrl: null,
    update: { stage: 'idle', notes: '', checked_at: 0 },
    memory: null,
    isDefault: null,
    icons: {},
  };

  // ---------------------------------------------------------------- helpers

  const root = document.documentElement;
  const $ = (id) => document.getElementById(id);
  const all = (selector, within = document) => [...within.querySelectorAll(selector)];
  const send = (cmd, args) => window.ipc && window.ipc.postMessage(JSON.stringify({ cmd, ...args }));
  const setText = (el, text) => { if (el.textContent !== text) el.textContent = text; };
  /** Small numbers look the same everywhere, and the first `toLocaleString` takes 5 ms. */
  const number = (n) => (n >= 1000 ? Number(n).toLocaleString() : String(n || 0));
  const plural = (n, one, many) => `${number(n)} ${n === 1 ? one : many}`;
  const clamp = (v, low, high) => Math.max(low, Math.min(v, high));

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

  const iconButton = (icon, label, onclick, cls = 'tool small') => h('button', { class: cls, type: 'button', title: label, 'aria-label': label, onclick }, svg(icon));
  const removeButton = (label, action) => iconButton('i-close', label, action, 'tool small act');
  const textButton = (label, onclick, cls = 'btn quiet') => h('button', { class: cls, type: 'button', onclick }, label);

  function parseUrl(url) {
    try { return new URL(url); } catch { return null; }
  }
  const hostOf = (url) => (parseUrl(url)?.hostname || '').replace(/^www\./, '');
  const isWeb = (url) => /^https?:\/\//i.test(url || '');
  const isNewTab = (url) => !url || url === NEWTAB;
  /** Which of the browser's own pages an address names: `history` for `brave://history/x`. */
  const pageOf = (url) => /^brave:\/\/(settings|history|downloads|extensions|privacy|welcome)(?=\/|$)/i.exec(url || '')?.[1].toLowerCase();
  const PAGE_ICONS = { settings: 'i-settings', history: 'i-history', downloads: 'i-download', extensions: 'i-puzzle', privacy: 'i-shield', welcome: 'i-star' };
  const isInsecure = (url) => (url || '').startsWith(INSECURE);
  const isBuiltin = (url) => isNewTab(url) || isInsecure(url) || !!pageOf(url);
  const shortUrl = (url) => url.replace(/^https?:\/\/(www\.)?/, '').replace(/\/$/, '');
  /** What the user typed as an address, or null if it cannot be one. */
  function typedAddress(raw) {
    const url = parseUrl(isWeb(raw) ? raw : `https://${raw}`);
    return url && (url.hostname.includes('.') || url.hostname === 'localhost') ? url.href : null;
  }

  function bytes(n) {
    if (!n) return '0 KB';
    const units = ['KB', 'MB', 'GB'];
    let v = n / 1024;
    let i = 0;
    while (v >= 1000 && i < units.length - 1) { v /= 1024; i++; }
    return `${v < 10 && i ? v.toFixed(1) : Math.max(1, Math.round(v))} ${units[i]}`;
  }
  const megabytes = (mb) => bytes(mb * 1024 * 1024);

  function wordsIn(input) {
    const words = input.value.toLowerCase().split(/\s+/).filter(Boolean);
    return (text) => words.every((w) => text.toLowerCase().includes(w));
  }

  /** Always the same one of the named colors for the same text. */
  function colorOf(text) {
    let sum = 7;
    for (const c of text) sum = (sum * 31 + c.codePointAt(0)) >>> 0;
    return Object.keys(COLORS)[sum % 8];
  }

  /** For websites that have no icon themselves: the one of `mail.` and the like below them. */
  let iconsBelow = null;
  function iconOf(host) {
    if (!host || S.icons[host]) return S.icons[host];
    if (!iconsBelow) {
      iconsBelow = new Map();
      for (const [known, icon] of Object.entries(S.icons)) {
        for (let at = known.indexOf('.'); at > 0; at = known.indexOf('.', at + 1)) {
          if (!iconsBelow.has(known.slice(at + 1))) iconsBelow.set(known.slice(at + 1), icon);
        }
      }
    }
    return iconsBelow.get(host);
  }

  /** Drawn here, so that these websites do not have to be asked. */
  const MARKS = {
    'youtube.com': 'm-youtube', 'github.com': 'm-github', 'wikipedia.org': 'm-wikipedia', 'rust-lang.org': 'm-rust',
    'search.brave.com': 'e-brave', 'google.com': 'e-google', 'duckduckgo.com': 'e-duck_duck_go',
  };
  /** Not for `docs.google.com` and the like, which have icons of their own. */
  const markOf = (host) => MARKS[host] || MARKS[host.replace(/^(www|m|doc|docs|[a-z]{2})\.(?!google)/, '')];

  /** Show the picture in `box`, or the first letter of its name while there is none. */
  function fillIcon(box, icon, onMissing) {
    const letter = () => {
      const mark = box.dataset.site && markOf(box.dataset.site);
      if (mark) { box.replaceChildren(svg(mark)); return; }
      box.classList.add('letter');
      box.dataset.color = colorOf(box.dataset.site || box.dataset.name);
      box.replaceChildren([...(box.dataset.name || '?')][0]);
      onMissing?.();
    };
    if (!icon) { letter(); return; }
    const img = h('img', { alt: '', draggable: 'false' });
    const isLater = !!box.firstChild;
    img.addEventListener('error', letter, { once: true });
    const show = () => { box.classList.remove('letter'); box.replaceChildren(img); };
    // What is there stays until the new picture can be drawn.
    if (isLater) img.addEventListener('load', () => { show(); arrive(img); }, { once: true });
    img.src = icon;
    if (!isLater) show();
  }

  /** Site icon, falling back to the first letter of the site's name. */
  function siteIcon(url, src, cls = 'icon', name = hostOf(url), onMissing) {
    const host = hostOf(url);
    const box = h('span', { class: cls, 'aria-hidden': 'true', 'data-name': name, 'data-site': src ? null : host });
    fillIcon(box, src || iconOf(host), onMissing);
    return box;
  }

  /** The icon of something the user keeps, such as a bookmark: its website is asked for the
      icon if it never was open here. */
  const missing = new Set();
  let missingTimer = 0;
  const keptIcon = (url, cls, name) => siteIcon(url, null, cls, name, () => {
    if (S.isPrivate || !S.settings.find_icons || !isWeb(url)) return;
    missing.add(url);
    clearTimeout(missingTimer);
    missingTimer = setTimeout(() => { send('find_icons', { urls: [...missing] }); missing.clear(); }, 900);
  });

  function takeIcons(icons) {
    S.icons = icons;
    iconsBelow = null;
    for (const box of all('[data-site]')) fillIcon(box, iconOf(box.dataset.site));
  }
  /** An icon that was missing or has changed takes its place wherever its website is shown. */
  function takeIcon(host, icon) {
    S.icons[host] = icon;
    iconsBelow = null;
    for (const box of all('[data-site]')) {
      const site = box.dataset.site;
      if (site !== host && !(box.classList.contains('letter') && host.endsWith(`.${site}`))) continue;
      fillIcon(box, icon);
    }
  }

  function tabIcon(tab) {
    if (isNewTab(tab.url)) return h('span', { class: 'icon' }, svg('i-window'));
    if (pageOf(tab.url)) return h('span', { class: 'icon' }, svg(PAGE_ICONS[pageOf(tab.url)]));
    if (isInsecure(tab.url)) return h('span', { class: 'icon' }, svg('i-warning'));
    return siteIcon(tab.url, tab.favicon);
  }

  function load(key, fallback) {
    try { return JSON.parse(localStorage.getItem(key)) ?? fallback; } catch { return fallback; }
  }
  function store(key, value) {
    if (S.isPrivate) return;
    try { localStorage.setItem(key, JSON.stringify(value)); } catch { /* storage full or blocked */ }
  }

  /** What this page kept itself before 0.9 moves into the browser. */
  function adoptIcons() {
    const old = S.isPrivate ? null : load(ICONS_KEY, null);
    if (!old) return;
    localStorage.removeItem(ICONS_KEY);
    const kept = Object.entries(old).filter(([host, icon]) => !isWeb(icon) && !S.icons[host]);
    if (kept.length) takeIcons({ ...Object.fromEntries(kept), ...S.icons });
    send('adopt_icons', { icons: old });
  }

  // ---------------------------------------------------------------- movement

  const isCalm = () => root.dataset.calm === 'true';
  const SETTLE = 'cubic-bezier(0, 0, 0, 1)';
  const GLIDE = { duration: 200, easing: SETTLE };

  /** Something new comes into view where it is. */
  function arrive(el, from = { opacity: 0, transform: 'scale(0.7)' }) {
    if (!isCalm() && !booting) el.animate([from, { opacity: 1, transform: 'none' }], GLIDE);
  }

  /** A nod to a press that did something. */
  const nod = (el) => { if (!isCalm() && !booting) el.animate({ scale: [1, 1.28, 1] }, { duration: 260, easing: 'ease-out' }); };

  /** With more than this, measuring them costs more than the movement is worth. */
  const MOST_GLIDING = 60;
  const placesOf = (els) => new Map(els.map((el) => [el, el.getBoundingClientRect()]));
  /** Elements slide from where they were; `enter` says how far away a new one starts. */
  function glide(els, before, enter = [0, 0]) {
    for (const el of els) for (const a of el.getAnimations()) if (a.id === 'glide') a.cancel();
    const moves = els.map((el) => [el, before.get(el), el.getBoundingClientRect()]);
    for (const [el, old, now] of moves) {
      const [x, y] = old ? [old.left - now.left, old.top - now.top] : enter;
      if (old && !x && !y) continue;
      el.animate([{ transform: `translate(${x}px, ${y}px)`, ...(!old && { opacity: 0 }) }, { transform: 'none' }], GLIDE).id = 'glide';
    }
  }

  /** Put `wanted` into `list` in order, moving as little as possible. */
  function reconcile(list, wanted) {
    wanted.forEach((el, at) => { if (list.children[at] !== el) list.insertBefore(el, list.children[at] || null); });
    while (list.children.length > wanted.length) list.lastChild.remove();
  }

  /** Show `items` in `box`. `keyOf` names everything that is drawn of an item, so that the
      element of one that is still the same stays, with its pictures and the focus. */
  const drawn = new WeakMap();
  function renderList(box, items, keyOf, make, { moves = true, enter = [0, -6] } = {}) {
    const old = drawn.get(box);
    const now = new Map();
    let changed = !old || old.size !== items.length;
    for (const item of items) {
      let key = keyOf(item);
      while (now.has(key)) key += '+';
      const el = old?.get(key);
      if (!el) changed = true;
      now.set(key, el || make(item));
    }
    const wanted = [...now.values()];
    drawn.set(box, now);
    if (!changed && wanted.every((el, at) => box.children[at] === el)) return;
    const slides = moves && old?.size && !booting && !isCalm() && box.offsetParent && wanted.length <= MOST_GLIDING;
    const before = slides && placesOf([...box.children]);
    reconcile(box, wanted);
    if (before) glide(wanted, before, enter);
  }

  const tabById = (id) => S.tabs.find((t) => t.id === id);
  const activeTab = () => tabById(S.activeId);
  const splitNow = () => S.splits.find((s) => s.left === S.activeId || s.right === S.activeId);
  const shownIds = () => { const s = splitNow(); return s ? [s.left, s.right] : [S.activeId]; };
  const onPage = () => { const t = activeTab(); return !!t && !isBuiltin(t.url); };
  const engineName = () => ENGINES[S.settings.search_engine?.kind] || 'Google';

  const engineMark = (kind) => (kind === 'custom' ? 'i-globe' : `e-${kind in ENGINES ? kind : 'google'}`);
  const engineIcon = () => engineMark(S.settings.search_engine?.kind);
  /** The engines to choose from, below the control `at`. */
  function engineMenu(at, then) {
    const now = S.settings.search_engine?.kind;
    menuAt(['Search with', ...Object.entries(ENGINES).filter(([kind]) => kind !== 'custom' || now === kind).map(([kind, name]) => [
      engineMark(kind), kind === 'custom' ? hostOf(S.settings.search_engine.url_template) : name,
      () => { if (kind !== now) pushSettings({ search_engine: { kind } }); then(); }, kind === now ? '✓' : '',
    ]), '-', ['i-settings', 'More choices', () => openSettings('search')]], at);
  }

  function pushSettings(patch) {
    Object.assign(S.settings, patch);
    renderSettings();
    send('update_settings', { settings: patch });
  }

  /** Follow a link: plain click here, Ctrl or middle click in a background tab. */
  function follow(url, event) {
    if (event && (event.ctrlKey || event.button === 1)) send('new_tab', { url, background: true });
    else send('navigate', { input: url });
  }
  /** The user is about to open a website: have the host get a page ready for it. */
  let warmedAt = -Infinity;
  function warmUp() {
    if (performance.now() - warmedAt < 10000) return;
    warmedAt = performance.now();
    send('warm_up');
  }
  const linkEvents = (url, after) => ({
    onpointerenter: warmUp,
    onpointerdown: (e) => { if (e.button === 0 && !e.ctrlKey && isWeb(url)) send('warm_up', { url }); },
    onclick: (e) => { follow(url, e); after?.(); },
    onauxclick: (e) => { if (e.button === 1) { follow(url, e); after?.(); } },
  });

  function copyText(text) {
    const area = h('textarea', { style: 'position:fixed;opacity:0' });
    area.value = text;
    document.body.append(area);
    area.select();
    document.execCommand('copy');
    area.remove();
  }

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
    return btn;
  }

  /** A row of colored dots to choose from. */
  function colorPicker(box, chosen, pick) {
    box.replaceChildren(...Object.entries(COLORS).map(([id, name]) => h('button', {
      type: 'button', role: 'radio', 'data-color': id, 'aria-checked': id === chosen, title: name, 'aria-label': name,
      onclick: () => { for (const b of box.children) b.setAttribute('aria-checked', b.dataset.color === id); pick(id); },
    })));
  }

  // ---------------------------------------------------------------- the browser's own pages

  const SETTINGS = 'brave://settings';
  /** Name to the function that wires the page up and returns its `opened`, `closed` and
      `render`. The markup is inert and the function does not run until the page is opened
      for the first time, so that pages nobody opens cost nothing. */
  const PAGES = {};
  const made = {};
  const built = new Set();

  /** Put the markup of a part into the page. False when it is there already. */
  function build(name) {
    if (built.has(name)) return false;
    built.add(name);
    const template = document.querySelector(`#tpl-${name}`);
    template.replaceWith(template.content);
    return true;
  }

  /** The names of the pages on screen, with the tabs they are in. */
  const shownPages = () => new Map(shownIds().map(tabById).filter((t) => t && pageOf(t.url)).map((t) => [pageOf(t.url), t]));
  /** `yesterday` when `brave://history/yesterday` is on screen. */
  const sectionOf = (page) => (shownPages().get(page)?.url || '').split('/')[3]?.toLowerCase() || '';

  function renderOwnPages() {
    const shown = shownPages();
    for (const name of Object.keys(PAGES)) {
      const show = shown.has(name);
      if (!show && !made[name]) continue;
      if (!made[name]) {
        build(name);
        made[name] = PAGES[name]();
        watchPresses(document.querySelector(`#${name}`));
      }
      const el = document.querySelector(`#${name}`);
      const was = !el.hidden;
      el.hidden = !show;
      if (show && !was) made[name].opened?.();
      if (show) made[name].render?.();
      else if (was) made[name].closed?.();
    }
  }
  const openBuiltin = (page, section = '') => { closeMenus(); send('open_builtin', { page, section }); };
  const openSettings = (section = '') => openBuiltin('settings', section);

  // ---------------------------------------------------------------- shortcuts

  const KEY_NAMES = { Plus: '+', Comma: ',', Minus: '−', Period: '.', Slash: '/', Left: '←', Right: '→', Up: '↑', Down: '↓' };
  const showKeys = (keys) => keys.split('+').map((k) => KEY_NAMES[k] || k).join('+');

  /** The keys that run a command now: the user's own, or the defaults left over. */
  function keysOf(id) {
    const own = S.settings.shortcuts || {};
    if (id in own) return own[id] ? [own[id]] : [];
    const taken = new Set(Object.values(own));
    return (S.commandKeys.find(([known]) => known === id)?.[2] || []).filter((k) => !taken.has(k));
  }
  const keyOf = (id) => { const [first] = keysOf(id); return first ? showKeys(first) : ''; };

  /** Tooltips that name a shortcut follow the user's own keys. */
  let hinted = '';
  function renderKeyHints() {
    const now = JSON.stringify([S.settings.shortcuts, S.commandKeys.length]);
    if (now === hinted) return;
    hinted = now;
    for (const el of all('[data-key]')) {
      el.dataset.label ??= el.title;
      const key = keyOf(el.dataset.key);
      el.title = key ? `${el.dataset.label} (${key})` : el.dataset.label;
    }
  }
  const relabel = (el, label) => {
    el.dataset.label = label;
    el.setAttribute('aria-label', label);
    const key = el.dataset.key && keyOf(el.dataset.key);
    el.title = key ? `${label} (${key})` : label;
  };

  // ---------------------------------------------------------------- popovers

  const pops = {
    suggest: $('pop-suggest'),
    shields: $('pop-shields'),
    menu: $('pop-menu'),
    tab: $('pop-tab'),
    group: $('pop-group'),
    preview: $('pop-preview'),
    drop: $('pop-drop'),
    find: $('pop-find'),
    zoom: $('pop-zoom'),
    palette: $('pop-palette'),
    logins: $('pop-logins'),
    save: $('pop-save'),
    permission: $('pop-permission'),
    download: $('pop-download'),
    install: $('pop-install'),
    extensions: $('pop-extensions'),
    downloads: $('pop-downloads'),
    performance: $('pop-performance'),
    toast: $('pop-toast'),
  };
  // These stay when focus moves to the page; the rest close like menus do.
  const STICKY = new Set(['find', 'save', 'permission', 'download', 'install', 'toast']);
  const anchors = {
    shields: $('btn-shields'), menu: $('btn-menu'), zoom: $('btn-zoom'), logins: $('btn-passwords'),
    extensions: $('btn-extensions'),
    downloads: $('btn-downloads'),
    performance: $('btn-gaming'),
  };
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
          r: Math.round(px('--radius-lg') * scale),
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
      style.left = `${Math.round(clamp(left, 8, Math.max(8, innerWidth - el.offsetWidth - 8)))}px`;
      style.top = `${Math.round(clamp(top, 8, Math.max(8, innerHeight - el.offsetHeight - 8)))}px`;
    };
    if (name === 'suggest') {
      const box = fieldBox().getBoundingClientRect();
      style.width = `${Math.round(box.width)}px`;
      put(box.left, box.bottom + (field === omni ? 3 : 8));
    } else if (name === 'logins' && loginField) {
      const zoom = S.zoom / 100;
      const below = page.top + (loginField.y + loginField.h) * zoom + 4;
      const above = page.top + loginField.y * zoom - el.offsetHeight - 4;
      put(page.left + loginField.x * zoom, below + el.offsetHeight > page.bottom ? above : below);
    } else if (name === 'permission') {
      put(page.left + 12, page.top + 8);
    } else if (name === 'save' || name === 'find' || name === 'download') {
      put(page.right - el.offsetWidth - 16, page.top + 8);
    } else if (anchors[name]) {
      // Its button is not shown on every page and in every width. The menu always is.
      const button = anchors[name].offsetWidth ? anchors[name] : anchors.menu;
      const a = button.getBoundingClientRect();
      style.maxHeight = `${Math.round(innerHeight - a.bottom - 16)}px`;
      put(a.right - el.offsetWidth, a.bottom + 5);
    } else if (name === 'palette' || name === 'install') {
      put((innerWidth - el.offsetWidth) / 2, Math.max(page.top + 16, innerHeight * 0.14));
    } else if (name === 'toast') {
      put(page.left + (page.width - el.offsetWidth) / 2, page.bottom - el.offsetHeight - 20);
    }
  }

  let cssPixels = {};
  /** A size from the style sheet, kept until `renderSettings` finds other corners. */
  const px = (name) => (cssPixels[name] ??= parseFloat(getComputedStyle(root).getPropertyValue(name)));

  /** Everything below the toolbar that is not a panel: one page or two side by side. */
  function contentRect() {
    if (S.fullscreen) return new DOMRect(0, 0, innerWidth, innerHeight);
    const top = $('toolbar').getBoundingClientRect().bottom + $('bookmarks-bar').offsetHeight;
    const inset = S.maximized ? 0 : px('--inset');
    const left = root.dataset.layout === 'vertical' ? $('tabbar').offsetWidth : inset;
    const right = S.panel !== 'none' ? px('--panel-w') : inset;
    return new DOMRect(left, top, innerWidth - left - right, innerHeight - top - inset);
  }

  /** Where one tab's page sits, the active one's by default. Mirrors `split_area`. */
  function pageRect(id = S.activeId) {
    const whole = contentRect();
    const split = S.splits.find((s) => s.left === id || s.right === id);
    if (!split) return whole;
    const gap = px('--inset');
    const usable = Math.max(0, whole.width - gap);
    const left = Math.round(usable * split.ratio / 1000);
    return id === split.left
      ? new DOMRect(whole.left, whole.top, left, whole.height)
      : new DOMRect(whole.left + left + gap, whole.top, usable - left, whole.height);
  }

  function openPop(name) {
    for (const other of Object.keys(pops)) {
      if (other !== name && !STICKY.has(other)) closePop(other);
    }
    showPop(name);
    anchors[name]?.setAttribute('aria-expanded', 'true');
  }
  function showPop(name) {
    pops[name].hidden = false;
    place(name);
    syncOverlays();
  }

  function closePop(name) {
    if (pops[name].hidden) return;
    pops[name].hidden = true;
    anchors[name]?.setAttribute('aria-expanded', 'false');
    if (name === 'suggest') field.setAttribute('aria-expanded', 'false');
    if (name === 'performance') watchResources();
    syncOverlays();
  }

  function closeMenus() {
    for (const name of Object.keys(pops)) if (!STICKY.has(name)) closePop(name);
  }
  function placeSticky() {
    for (const name of STICKY) if (!pops[name].hidden) { place(name); syncOverlays(); }
  }

  const togglePop = (name) => (pops[name].hidden ? openPop(name) : closePop(name));

  // A panel can grow while it is open, step by step when things move.
  const growing = new ResizeObserver(syncOverlays);
  for (const el of Object.values(pops)) growing.observe(el);
  // A shortcut pressed here gives the keyboard to this page once more, which looks like leaving.
  addEventListener('blur', () => setTimeout(() => { if (!document.hasFocus()) closeMenus(); }, 50));
  addEventListener('resize', () => {
    closeMenus();
    renderPanes();
    placeSticky();
    syncOverlays();
  });
  addEventListener('mousedown', (e) => {
    if (e.target.closest('.pop') || e.target.closest('[aria-haspopup], #btn-zoom, #omnibox-wrap')) return;
    closeMenus();
  }, true);
  addEventListener('contextmenu', (e) => { if (!e.target.closest('input, textarea')) e.preventDefault(); });
  addEventListener('keydown', (e) => {
    if (e.key !== 'Escape' || e.defaultPrevented) return;
    const open = Object.keys(pops).some((n) => !STICKY.has(n) && !pops[n].hidden);
    if (open) { closeMenus(); send('focus_page'); }
    else if (!pops.find.hidden) closeFind();
  });

  let toastTimer = 0;
  /** What a list says while there is nothing in it. */
  function emptyNote(el, icon, text) {
    if (el.textContent !== text) el.replaceChildren(svg(icon), text);
  }

  /** A short message, optionally with something to press. */
  function toast(message, label, action, duration = label ? 6000 : 2800) {
    clearTimeout(toastTimer);
    pops.toast.replaceChildren(h('span', null, message));
    if (label) pops.toast.append(h('button', { type: 'button', onclick: () => { closePop('toast'); action(); } }, label));
    showPop('toast');
    toastTimer = setTimeout(() => closePop('toast'), duration);
  }

  // Menus: arrow keys move, Enter activates.
  function buildMenu(name, items) {
    const el = pops[name];
    el.replaceChildren(...items.filter(Boolean).map((item) => {
      if (item === '-') return h('hr');
      if (typeof item === 'string') return h('p', { class: 'menu-title' }, item);
      if (item instanceof Node) return item;
      const [icon, label, action, key, disabled] = item;
      return h('button', {
        class: 'item', type: 'button', role: 'menuitem', disabled,
        onclick: () => { closePop(name); action(); },
      }, icon instanceof Node ? icon : svg(icon), h('span', null, label), key && h('kbd', null, key));
    }));
  }
  for (const el of [pops.menu, pops.tab]) {
    el.addEventListener('keydown', (e) => {
      if (e.key !== 'ArrowDown' && e.key !== 'ArrowUp') return;
      e.preventDefault();
      const items = all('button:not(:disabled)', el);
      const at = items.indexOf(document.activeElement);
      const step = e.key === 'ArrowDown' ? 1 : -1;
      items[(at + step + items.length) % items.length]?.focus();
    });
  }

  /** A menu at the pointer, or below the control it belongs to. */
  function menuAt(items, x, y) {
    if (x instanceof Element) {
      const r = x.getBoundingClientRect();
      [x, y] = [r.left, r.bottom + 4];
    }
    buildMenu('tab', items);
    openPop('tab');
    putAt(pops.tab, x, y);
    pops.tab.querySelector('button')?.focus({ preventScroll: true });
  }
  function putAt(el, x, y) {
    el.style.left = `${Math.round(clamp(x, 8, innerWidth - el.offsetWidth - 8))}px`;
    el.style.top = `${Math.round(clamp(y, 8, innerHeight - el.offsetHeight - 8))}px`;
    syncOverlays();
  }

  /** Dialogs belong to built-in pages and stay within them. */
  function showDialog(dialog, focus) {
    dialog.showModal();
    const page = pageRect(builtinTab()?.id);
    dialog.style.margin = '0';
    dialog.style.left = `${Math.round(Math.max(8, page.left + (page.width - dialog.offsetWidth) / 2))}px`;
    dialog.style.top = `${Math.round(Math.max(8, page.top + (page.height - dialog.offsetHeight) * 0.35))}px`;
    focus.focus();
  }

  // ---------------------------------------------------------------- window

  // Empty toolbar and tab-bar space drags the window.
  for (const area of all('.toolbar, .tabbar')) {
    area.addEventListener('mousedown', (e) => {
      if (e.button !== 0 || !e.target.matches('[data-drag], .group, .foot')) return;
      if (e.detail === 2) send('toggle_maximize_window');
      else send('start_window_drag');
    });
  }
  for (const edge of all('.edges i')) {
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
    renderPanes();
    placeSticky();
  }

