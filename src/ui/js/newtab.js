  // ---------------------------------------------------------------- new tab page

  const OLD_LINKS_KEY = 'brave_rust_ntp_shortcuts_v2';
  const MAX_LINKS = 24;
  const MAX_WALLPAPER_BYTES = 8 * 1024 * 1024;
  const SCENES = ['silk', 'ridge', 'nebula', 'dune', 'fold', 'horizon', 'contour', 'reed', 'borealis', 'pines', 'canyon', 'bloom'];
  const DEFAULT_LINKS = [
    { name: 'YouTube', url: 'https://www.youtube.com/' },
    { name: 'GitHub', url: 'https://github.com/' },
    { name: 'Wikipedia', url: 'https://www.wikipedia.org/' },
    { name: 'Brave Search', url: 'https://search.brave.com/' },
    { name: 'Rust docs', url: 'https://doc.rust-lang.org/' },
  ];
  const KINDS = {
    search: ['i-search', 'Search'], shortcuts: ['i-grid', 'Shortcuts'], weather: ['i-cloud', 'Weather'], bookmarks: ['i-bookmarks', 'Bookmarks'],
    frequent: ['i-star', 'Often visited'], recent: ['i-history', 'Recently visited'],
    note: ['i-edit', 'Note'], todo: ['i-check', 'To-do list'], countdown: ['i-calendar', 'Countdown'],
  };
  const WIDGETS = ['note', 'todo', 'countdown'];
  let ntpShown = false;
  let drawerOpen = false;

  const ntp = () => S.settings.ntp || { sections: [] };
  const pushNtp = (patch) => pushSettings({ ntp: { ...ntp(), ...patch } });
  const changeSection = (id, patch) => pushNtp({ sections: ntp().sections.map((s) => (s.id === id ? { ...s, ...patch } : s)) });
  const links = () => ntp().links || DEFAULT_LINKS;
  const sectionShown = (kind) => ntp().sections.some((s) => s.kind === kind && s.visible);

  /** Before 0.5 the shortcuts lived in the page's own storage. */
  function takeOldLinks() {
    if (S.isPrivate || ntp().links) return;
    const old = load(OLD_LINKS_KEY, null);
    if (!Array.isArray(old)) return;
    const good = old.filter((l) => l && typeof l.name === 'string' && isWeb(l.url)).map((l) => ({ name: l.name, url: l.url }));
    pushNtp({ links: good.slice(0, MAX_LINKS) });
    localStorage.removeItem(OLD_LINKS_KEY);
  }

  /** The new tab that has had the focus already. */
  let ntpTab = null;
  /** A page took the keyboard before this one heard that it is there. */
  let pageIsAhead = false;

  function renderNtp() {
    const tab = shownIds().map(tabById).find((t) => t && isNewTab(t.url));
    const show = !!tab;
    $('ntp').hidden = !show;
    if (show && !ntpShown) {
      $('ntp').classList.toggle('enters', !booting);
      $('ntp-input').value = '';
      renderNtpSections();
      renderWallpaper();
      if (!booting) send('ntp_ready');
    }
    // The address bar is ready to type in as soon as a new tab is there.
    const current = show && tab.id === S.activeId ? tab.id : null;
    const isFresh = current !== null && current !== ntpTab;
    // Unless something is being typed there; a page with the keyboard ends that.
    if (ntpTab !== null && current === null && (!typed || pageIsAhead)) leaveAddress();
    if (current === null) pageIsAhead = false;
    ntpTab = current;
    if (isFresh) {
      const focus = () => { if (ntpTab !== null) omni.focus({ preventScroll: true }); };
      // Taking the focus lays the page out, so at the start that waits until all is there.
      if (booting) requestAnimationFrame(focus); else focus();
    }
    if (!show && drawerOpen) openDrawer(false);
    ntpShown = show;
    $('ntp-private').hidden = !S.isPrivate;
    renderNtpStats();
    placeNtpControls();
  }

  // Sections: the built-in ones are in the page already, widgets are made as needed.
  const widgets = new Map();
  function sectionNode(section) {
    if (!WIDGETS.includes(section.kind)) return document.querySelector(`#ntp [data-kind="${section.kind}"]`);
    let widget = widgets.get(section.id);
    if (!widget) widgets.set(section.id, (widget = { note: noteWidget, todo: todoWidget, countdown: countdownWidget }[section.kind](section)));
    widget.update(section);
    return widget.el;
  }

  function renderNtpSections() {
    const n = ntp();
    $('ntp-engine-use').setAttribute('href', `#${engineIcon()}`);
    relabel($('ntp-engine'), `Search with ${engineName()}. Click to change`);
    const allowed = (s) => s.visible && (!S.isPrivate || s.kind === 'search' || s.kind === 'shortcuts');
    for (const s of n.sections) {
      const node = sectionNode(s);
      if (!node) continue;
      node.classList.toggle('off', !allowed(s));
      if ($('ntp-sections').children[n.sections.indexOf(s)] !== node) $('ntp-sections').insertBefore(node, $('ntp-sections').children[n.sections.indexOf(s)] || null);
    }
    for (const [id, widget] of widgets) if (!n.sections.some((s) => s.id === id)) { widget.el.remove(); widgets.delete(id); }
    $('ntp').dataset.arrange = n.layout || 'center';
    $('ntp').dataset.clock = n.clock_style;
    $('ntp').dataset.tiles = n.tiles;
    $('ntp').classList.toggle('no-names', !n.tile_names);
    renderLinks();
    renderNtpBookmarks();
    renderNtpData();
    renderWeather();
    tickClock();
  }

  function renderNtpData() {
    const list = (box, entries) => {
      renderList(box, entries, (e) => `${e.url} ${e.title}`, (e) => h('li', null, entry(e.url, e.title, shortUrl(e.url))));
      box.closest('section').hidden = !entries.length;
    };
    list($('ntp-frequent-list'), S.frequent);
    list($('ntp-recent-list'), S.recent);
  }

  function renderNtpBookmarks() {
    if (sectionShown('bookmarks')) renderList($('ntp-bookmarks-list'), S.bookmarks.slice(0, 12), bookmarkKey, (b) => h('li', null, entry(b.url, b.title, shortUrl(b.url), keptIcon(b.url))));
    $('ntp-bookmarks-empty').hidden = S.bookmarks.length > 0;
  }

  function renderNtpStats() {
    const n = S.stats.total_blocked || 0;
    setText($('stat-blocked'), number(n));
    relabel($('ntp-stats'), `${plural(n, 'ad or tracker', 'ads and trackers')} blocked so far`);
    // A zero says nothing, so a new profile starts without it.
    $('ntp-stats').hidden = S.isPrivate || !ntp().show_stats || !n;
  }
  $('ntp-stats').onclick = () => openBuiltin('privacy');

  const GREETINGS = {
    night: ['Still up', 'Hello, night owl', 'The quiet hours'],
    morning: ['Good morning', 'Morning', 'Fresh start'],
    day: ['Good afternoon', 'Hello', 'Good to see you'],
    evening: ['Good evening', 'Evening', 'Winding down'],
  };
  /** The day on this computer's clock, counted from 1970. */
  const dayOf = (date) => Math.floor((date - date.getTimezoneOffset() * 60000) / 864e5);
  function greeting(now, name) {
    const hour = now.getHours();
    const list = GREETINGS[hour < 5 ? 'night' : hour < 12 ? 'morning' : hour < 18 ? 'day' : 'evening'];
    // The friendliest one most of the time, another now and then.
    const day = dayOf(now);
    const text = list[day % 5 === 0 ? 1 : day % 7 === 0 ? 2 : 0];
    return name ? `${text}, ${name}` : text;
  }

  let clockTimer = 0;
  function tickClock() {
    clearTimeout(clockTimer);
    const now = new Date();
    const n = ntp();
    const hour12 = { 12: true, 24: false }[n.clock];
    turnTo($('ntp-clock'), now.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit', hour12 }).replace(/\s?[AP]M$/i, ''));
    setText($('ntp-date'), now.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' }));
    $('ntp-clock').hidden = !n.show_clock;
    $('ntp-date').hidden = !n.show_date;
    $('ntp-greeting').hidden = !n.greeting || S.isPrivate;
    setText($('ntp-greeting'), greeting(now, n.name));
    if (n.match_time) renderWallpaper();
    for (const s of n.sections) if (s.kind === 'countdown') widgets.get(s.id)?.update(s);
    // Nobody sees the clock while another page is shown.
    if (ntpShown || !$('ntp').hidden) clockTimer = setTimeout(tickClock, 60000 - (now % 60000) + 20);
  }

  // Search
  $('ntp-form').onsubmit = (e) => {
    e.preventDefault();
    const input = $('ntp-input').value.trim();
    if (!input) return;
    send('navigate', { input });
    $('ntp-input').value = '';
  };
  $('ntp-engine').onclick = () => engineMenu($('ntp-engine'), () => $('ntp-input').focus());

  // Shortcuts
  function renderLinks() {
    const list = links();
    const save = (next) => pushNtp({ links: next });
    const items = list.map((link, i) => {
      // The first set is not the user's choice, so those websites are not asked for anything.
      const picture = ntp().links ? keptIcon(link.url, 'tile', link.name) : siteIcon(link.url, null, 'tile', link.name);
      const main = h('button', { type: 'button', title: link.url, ...linkEvents(link.url) }, picture, h('span', { class: 'name' }, link.name));
      const tile = h('div', { class: 'shortcut' }, main);
      if (!S.isPrivate) {
        tile.append(iconButton('i-more', `Change ${link.name}`, (e) => menuAt([
          ['i-edit', 'Edit', () => editLink(i)],
          ['i-window', 'Open in a new tab', () => send('new_tab', { url: link.url, background: true })],
          ['i-trash', 'Remove', () => save(list.filter((_, at) => at !== i))],
        ], e.currentTarget), 'tool small more'));
        main.addEventListener('pointerdown', (e) => carry(e, tile, {
          url: link.url,
          title: link.name,
          area: $('ntp-shortcuts'),
          commit: () => {
            const next = links().slice();
            const [moved] = next.splice(i, 1);
            next.splice(all('.shortcut', $('ntp-shortcuts')).indexOf(tile), 0, moved);
            save(next);
          },
        }));
      }
      return tile;
    });
    if (!S.isPrivate && items.length < MAX_LINKS) {
      items.push(h('div', { class: 'shortcut add' }, h('button', { type: 'button', onclick: () => editLink(-1) }, h('span', { class: 'tile' }, svg('i-plus')), h('span', { class: 'name' }, 'Add'))));
    }
    $('ntp-shortcuts').replaceChildren(...items);
  }

  let editedLink = -1;
  function editLink(i) {
    editedLink = i;
    const link = links()[i];
    setText($('shortcut-title'), link ? 'Edit shortcut' : 'Add a shortcut');
    setText($('shortcut-save'), link ? 'Save' : 'Add');
    $('shortcut-name').value = link?.name || '';
    $('shortcut-url').value = link?.url || '';
    showDialog($('shortcut-dialog'), $('shortcut-name'));
  }
  $('shortcut-cancel').onclick = () => $('shortcut-dialog').close();
  $('shortcut-form').onsubmit = (e) => {
    const url = typedAddress($('shortcut-url').value.trim());
    const name = $('shortcut-name').value.trim();
    if (!url || !name) { e.preventDefault(); $(url ? 'shortcut-name' : 'shortcut-url').select(); return; }
    const next = links().slice();
    if (editedLink < 0) next.push({ name, url }); else next[editedLink] = { name, url };
    pushNtp({ links: next });
  };

  // Weather
  const WEATHER = [
    [[0], 'i-sun', 'Clear'], [[1, 2], 'i-suncloud', 'Partly cloudy'], [[3], 'i-cloud', 'Overcast'], [[45, 48], 'i-fog', 'Fog'],
    [[51, 53, 55, 56, 57], 'i-rain', 'Drizzle'], [[61, 63, 65, 66, 67], 'i-rain', 'Rain'], [[71, 73, 75, 77, 85, 86], 'i-snow', 'Snow'],
    [[80, 81, 82], 'i-rain', 'Showers'], [[95, 96, 99], 'i-storm', 'Thunderstorm'],
  ];
  const weatherOf = (code) => WEATHER.find(([codes]) => codes.includes(code)) || [[], 'i-cloud', 'Unknown'];
  const degrees = (t) => `${Math.round(t)}°`;

  function renderWeather() {
    const w = S.weather;
    const place = ntp().weather_place;
    const box = $('ntp-weather');
    if (!place) {
      box.replaceChildren(h('p', { class: 'quiet' }, 'Choose a place to see its weather.'), textButton('Choose place', () => { openDrawer(true); $('weather-place').focus(); }));
      return;
    }
    if (!w) {
      box.replaceChildren(h('p', { class: 'quiet' }, S.weatherError || 'Loading the weather…'), S.weatherError ? textButton('Try again', () => { S.weatherError = ''; renderWeather(); send('refresh_weather'); }) : '');
      return;
    }
    const [, icon, label] = weatherOf(w.code);
    box.replaceChildren(
      h('div', { class: 'now' }, svg(icon === 'i-sun' && !w.is_day ? 'i-sleep' : icon), h('b', null, degrees(w.temperature)),
        h('span', null, h('span', null, w.place.split(',')[0]), h('small', null, `${label}, feels like ${degrees(w.feels_like)}. High ${degrees(w.high)}, low ${degrees(w.low)}`))),
      h('ol', { class: 'days' }, ...w.days.slice(0, 5).map(([date, code, high, low]) => h('li', { title: weatherOf(code)[2] },
        h('small', null, new Date(`${date}T12:00`).toLocaleDateString(undefined, { weekday: 'short' })), svg(weatherOf(code)[1]), h('span', null, `${degrees(high)} `, h('small', null, degrees(low)))))));
  }

  // Widgets: each keeps its node, so typing is never interrupted.
  function widgetFrame(section, icon, body) {
    const title = h('input', { type: 'text', maxlength: '60', placeholder: KINDS[section.kind][1], 'aria-label': 'Title' });
    title.onchange = () => changeSection(section.id, { title: title.value.trim() });
    const el = h('section', { class: 'widget' }, h('header', null, svg(icon), title), body);
    return { el, title };
  }
  const setValue = (input, value) => { if (document.activeElement !== input && input.value !== value) input.value = value; };

  function noteWidget(section) {
    const text = h('textarea', { rows: '4', maxlength: '4000', placeholder: 'Write something down', 'aria-label': 'Note' });
    const { el, title } = widgetFrame(section, 'i-edit', text);
    let timer = 0;
    const save = () => { clearTimeout(timer); timer = 0; changeSection(section.id, { data: text.value }); };
    text.oninput = () => { clearTimeout(timer); timer = setTimeout(save, 600); };
    text.onblur = () => { if (timer) save(); };
    return { el, update: (s) => { setValue(title, s.title); if (!timer) setValue(text, s.data); } };
  }

  function todoItems(data) {
    try { return JSON.parse(data).filter((i) => typeof i.t === 'string'); } catch { return []; }
  }
  function todoWidget(section) {
    const list = h('ul');
    const input = h('input', { type: 'text', maxlength: '200', placeholder: 'Add something to do', 'aria-label': 'Add something to do' });
    const form = h('form', null, svg('i-plus'), input);
    const { el, title } = widgetFrame(section, 'i-check', h('div', null, list, form));
    let shown = null;
    const save = (items) => changeSection(section.id, { data: JSON.stringify(items) });
    form.onsubmit = (e) => {
      e.preventDefault();
      if (!input.value.trim()) return;
      const items = [...todoItems(shown), { t: input.value.trim(), d: false }];
      input.value = '';
      save(items);
    };
    return {
      el,
      update: (s) => {
        setValue(title, s.title);
        if (shown === s.data) return;
        shown = s.data;
        const items = todoItems(s.data);
        list.replaceChildren(...items.map((item, i) => {
          const box = h('input', { type: 'checkbox' });
          box.checked = item.d;
          box.onchange = () => save(items.map((x, at) => (at === i ? { ...x, d: box.checked } : x)));
          return h('li', { class: item.d ? 'done' : null }, h('label', null, box, h('span', null, item.t)), removeButton('Remove', () => save(items.filter((_, at) => at !== i))));
        }));
      },
    };
  }

  function countdownWidget(section) {
    const left = h('b');
    const unit = h('span');
    const date = h('input', { type: 'date', 'aria-label': 'Date' });
    const { el, title } = widgetFrame(section, 'i-calendar', h('div', { class: 'countdown' }, h('p', null, left, ' ', unit), date));
    date.onchange = () => changeSection(section.id, { data: date.value });
    return {
      el,
      update: (s) => {
        setValue(title, s.title);
        setValue(date, s.data);
        const to = s.data && new Date(`${s.data}T00:00`);
        const today = new Date();
        today.setHours(0, 0, 0, 0);
        const days = to ? Math.round((to - today) / 864e5) : null;
        setText(left, days == null ? '' : number(Math.abs(days)));
        setText(unit, days == null ? 'Choose a date' : days === 0 ? 'It is today' : `${Math.abs(days) === 1 ? 'day' : 'days'} ${days > 0 ? 'to go' : 'ago'}`);
        left.hidden = !days;
      },
    };
  }

  // ---------------------------------------------------------------- customizing the page

  /** The controls exist once, are made when they are first needed, and move to wherever
      they are shown: the drawer on this page or the settings page. */
  function placeNtpControls() {
    if (!built.has('ntp-controls')) return;
    const home = drawerOpen || !built.has('settings') ? $('ntp-drawer-slot') : $('ntp-settings-slot');
    if ($('ntp-controls').parentElement !== home) home.append($('ntp-controls'));
  }
  function openDrawer(open) {
    if (open) buildNtpControls();
    drawerOpen = open;
    makeRoom(document.querySelector('.ntp-sections'), () => {
      $('ntp-drawer').hidden = !open;
      $('ntp').classList.toggle('drawer-open', open);
    });
    $('ntp-customize').setAttribute('aria-expanded', open);
    placeNtpControls();
    if (open) renderControls();
  }
  $('ntp-customize').onclick = () => openDrawer(!drawerOpen);
  $('ntp-drawer-close').onclick = () => openDrawer(false);

  function buildNtpControls() {
    if (!build('ntp-controls')) return;
    bindControls($('ntp-drawer'));
    for (const group of all('[data-ntp-setting]')) {
      group.addEventListener('click', (e) => {
        const btn = e.target.closest('[data-value]');
        if (btn) pushNtp({ [group.dataset.ntpSetting]: btn.dataset.value });
      });
    }
    for (const toggle of all('[data-ntp-toggle]')) {
      toggle.onclick = () => pushNtp({ [toggle.dataset.ntpToggle]: !ntp()[toggle.dataset.ntpToggle] });
    }

    $('ntp-name').onchange = () => pushNtp({ name: $('ntp-name').value.trim() });
    for (const btn of all('[data-add-widget]')) {
      btn.onclick = () => {
        const kind = btn.dataset.addWidget;
        const { sections } = ntp();
        if (sections.length >= 24) { toast('Remove a section first'); return; }
        pushNtp({ sections: [...sections, { id: `${kind}-${Date.now().toString(36)}`, kind, visible: true, title: '', data: '' }] });
      };
    }

    // The place is typed and picked from a list; nothing looks up where the user is.
    let placeTimer = 0;
    $('weather-place').oninput = () => {
      clearTimeout(placeTimer);
      const query = $('weather-place').value.trim();
      if (query.length < 2) { $('weather-places').replaceChildren(); return; }
      placeTimer = setTimeout(() => send('find_place', { query }), 350);
    };
    $('btn-weather-clear').onclick = () => { S.weather = null; pushNtp({ weather_place: null }); };

    for (const btn of $('wallpapers').children) {
      const preset = btn.dataset.value;
      btn.classList.toggle('scene', SCENES.includes(preset));
      btn.onclick = () => {
        if (preset === 'custom' && !S.settings.custom_wallpaper_file) { $('wallpaper-file').click(); return; }
        pushSettings({ wallpaper_preset: preset });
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
    $('wallpaper-color').oninput = (e) => { S.settings.ntp.color = e.target.value; renderWallpaper(); };
    $('wallpaper-color').onchange = (e) => pushNtp({ color: e.target.value });
  }

  function renderNtpControls() {
    const n = ntp();
    for (const group of all('[data-ntp-setting]')) for (const btn of group.children) btn.setAttribute('aria-checked', btn.dataset.value === n[group.dataset.ntpSetting]);
    for (const toggle of all('[data-ntp-toggle]')) toggle.setAttribute('aria-checked', !!n[toggle.dataset.ntpToggle]);
    $('ntp-section-list').replaceChildren(...n.sections.map((s, i) => {
      const [icon, label] = KINDS[s.kind];
      const name = s.title || label;
      const move = (to) => { const next = n.sections.slice(); next.splice(i, 1); next.splice(to, 0, s); pushNtp({ sections: next }); };
      const up = iconButton('i-up', `Move ${name} up`, () => move(i - 1));
      const down = iconButton('i-down', `Move ${name} down`, () => move(i + 1));
      up.disabled = i === 0;
      down.disabled = i === n.sections.length - 1;
      return h('li', null, h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg(icon)), h('span', { class: 'text' }, h('span', null, name))),
        WIDGETS.includes(s.kind) && iconButton('i-trash', `Remove ${name}`, () => pushNtp({ sections: n.sections.filter((x) => x !== s) })),
        up, down,
        h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': s.visible, 'aria-label': `Show ${name}`, onclick: () => changeSection(s.id, { visible: !s.visible }) }));
    }));
    setText($('weather-now'), n.weather_place ? n.weather_place.name : 'No place chosen');
    $('btn-weather-clear').hidden = !n.weather_place;
    const chosen = S.settings.wallpaper_preset || 'none';
    const scene = SCENES.includes(chosen);
    for (const btn of $('wallpapers').children) {
      btn.setAttribute('aria-checked', btn.dataset.value === chosen);
      if (!SCENES.includes(btn.dataset.value)) continue;
      const small = `url("${sceneUrl(btn.dataset.value, 240, 150)}")`;
      if (btn.style.backgroundImage !== small) btn.style.backgroundImage = small;
    }
    $('dim-row').hidden = chosen !== 'custom';
    $('replace-row').hidden = !S.settings.custom_wallpaper_file;
    $('color-row').hidden = chosen !== 'color';
    $('wallpapers').style.setProperty('--chosen', n.color || '#24304a');
    $('rotate-row').hidden = !scene || n.match_time;
    $('time-row').hidden = !scene;
    $('wallpaper-dim').value = S.settings.wallpaper_dim ?? 30;
    $('wallpaper-color').value = n.color || '#24304a';
    if (document.activeElement !== $('ntp-name')) $('ntp-name').value = n.name;
    $('name-row').hidden = !n.greeting;
  }

  function showPlaces({ query, places }) {
    if (!built.has('ntp-controls') || query !== $('weather-place').value.trim()) return;
    $('weather-places').replaceChildren(...places.map((p) => h('li', null, h('button', {
      class: 'entry', type: 'button', onclick: () => {
        $('weather-place').value = '';
        $('weather-places').replaceChildren();
        S.weather = null;
        pushNtp({ weather_place: p, sections: ntp().sections.map((s) => (s.kind === 'weather' ? { ...s, visible: true } : s)) });
      },
    }, h('span', { class: 'icon' }, svg('i-location')), h('span', { class: 'text' }, h('span', null, p.name))))));
    if (!places.length) $('weather-places').replaceChildren(h('li', { class: 'empty' }, 'No place with that name'));
  }

  // ---------------------------------------------------------------- wallpaper

  function isDark(hex) {
    const [r, g, b] = [1, 3, 5].map((at) => (parseInt(hex.slice(at, at + 2), 16) / 255) ** 2.2);
    return 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.3;
  }

  /** `scene` in `settings.rs` chooses the same one for the moment before this runs. */
  function sceneNow(chosen, n) {
    const now = new Date();
    const hour = now.getHours();
    if (n.match_time) return hour < 5 ? 'nebula' : hour < 9 ? 'ridge' : hour < 17 ? 'fold' : hour < 21 ? 'dune' : 'nebula';
    return n.rotate ? SCENES[dayOf(now) % SCENES.length] : chosen;
  }

  /** These are painted by `scenery.rs` in the accent color, the others in their own. */
  const WEARS_ACCENT = ['silk', 'fold'];
  function sceneUrl(scene, width, height) {
    const accent = !WEARS_ACCENT.includes(scene) ? '000000'
      : getComputedStyle($('ntp-wallpaper')).color.match(/\d+/g).slice(0, 3).map((v) => Number(v).toString(16).padStart(2, '0')).join('');
    return `/scene/${scene}-${accent}-${Math.round(width)}x${Math.round(height)}`;
  }

  /** The picture that is there or on its way, and when it can be seen. */
  let paper = '';
  let paperShown = Promise.resolve();
  function renderWallpaper() {
    const chosen = S.settings.wallpaper_preset || 'none';
    const n = ntp();
    const scene = SCENES.includes(chosen);
    const custom = chosen === 'custom' && /^\/wallpaper\?v=\d+$/.test(S.wallpaperUrl || '');
    const plain = chosen === 'color' && !S.isPrivate;
    const picture = !S.isPrivate && (custom || scene);
    const el = $('ntp-wallpaper');
    $('ntp').classList.toggle('wallpaper', picture);
    $('ntp').style.colorScheme = plain ? (isDark(n.color) ? 'dark' : 'light') : '';
    $('ntp').classList.toggle('colored', plain);
    el.style.backgroundColor = plain ? n.color : '';
    el.style.setProperty('--dim', custom ? (S.settings.wallpaper_dim || 0) / 100 : 0);
    // Pages that nobody sees need no picture.
    if (picture && $('ntp').hidden) return;
    const url = !picture ? '' : custom ? S.wallpaperUrl : sceneUrl(sceneNow(chosen, n), screen.width * devicePixelRatio, screen.height * devicePixelRatio);
    if (url === paper) return;
    paper = url;
    if (!url) { el.replaceChildren(); return; }
    const img = h('img', { alt: '', draggable: 'false', src: url });
    paperShown = img.decode().catch(() => {}).then(() => {
      if (paper !== url) return null;
      const covers = el.childElementCount > 0;
      el.append(img);
      const fade = covers && mayMove() ? img.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 420, easing: 'ease' }).finished.catch(() => {}) : Promise.resolve();
      // What lies below has been covered by then.
      return fade.then(() => { if (img.parentNode) while (el.firstChild !== img) el.firstChild.remove(); });
    });
  }
