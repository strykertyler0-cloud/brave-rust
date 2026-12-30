  // ---------------------------------------------------------------- extensions

  const SOURCES = { store: 'Chrome Web Store', file: 'Installed from a file', folder: 'Loaded from a folder' };
  const mine = () => S.extensions.filter((x) => !x.is_builtin);
  const isPinned = (id) => (S.settings.pinned_extensions || []).includes(id);
  const extensionIcon = (x) => (x.icon ? h('span', { class: 'icon' }, h('img', { src: x.icon, alt: '', draggable: 'false' })) : h('span', { class: 'icon letter', 'aria-hidden': 'true' }, [...x.name][0]));

  function pinExtension(id, on) {
    const list = (S.settings.pinned_extensions || []).filter((x) => x !== id);
    if (on) list.push(id);
    pushSettings({ pinned_extensions: list });
  }

  /** Open what the extension's button opens in Chrome. */
  function pressExtension(x, button) {
    closeMenus();
    const r = button.getBoundingClientRect();
    if (x.has_popup) send('open_extension_popup', { id: x.id, x: Math.round(r.right), y: Math.round(r.bottom + 5) });
    else if (x.has_options) send('open_extension_options', { id: x.id });
    else toast(`${x.name} works on its own and has nothing to open`);
  }

  function extensionMenu(x, e) {
    menuAt([
      x.name,
      x.has_options && ['i-settings', 'Options', () => send('open_extension_options', { id: x.id })],
      ['i-pin', isPinned(x.id) ? 'Remove from toolbar' : 'Show in toolbar', () => pinExtension(x.id, !isPinned(x.id))],
      ['i-puzzle', 'Manage extensions', () => openBuiltin('extensions')],
    ], e.clientX, e.clientY);
  }

  function renderExtensionButtons() {
    const usable = S.isPrivate ? [] : mine().filter((x) => x.enabled);
    const pinned = usable.filter((x) => isPinned(x.id)).slice(0, 6);
    $('extension-buttons').replaceChildren(...pinned.map((x) => {
      const btn = h('button', { class: 'tool', type: 'button', title: x.name, 'aria-label': x.name }, extensionIcon(x));
      btn.onclick = () => pressExtension(x, btn);
      btn.oncontextmenu = (e) => extensionMenu(x, e);
      return btn;
    }));
    $('extensions-list').replaceChildren(...usable.map((x) => {
      const pin = iconButton('i-pin', isPinned(x.id) ? 'Remove from toolbar' : 'Show in toolbar', () => pinExtension(x.id, !isPinned(x.id)));
      pin.setAttribute('aria-pressed', isPinned(x.id));
      return h('li', null, h('button', { class: 'entry', type: 'button', onclick: () => pressExtension(x, $('btn-extensions')), oncontextmenu: (e) => extensionMenu(x, e) },
        extensionIcon(x), h('span', { class: 'text' }, h('span', null, x.name))), pin);
    }));
    if (!pops.extensions.hidden) { place('extensions'); syncOverlays(); }
  }
  $('btn-extensions').onclick = () => {
    // With nothing to list, go straight to where extensions are added.
    if (S.isPrivate || !mine().some((x) => x.enabled)) openBuiltin('extensions');
    else togglePop('extensions');
  };
  $('extensions-manage').onclick = () => openBuiltin('extensions');

  function extensionRow(x) {
    const toggle = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-checked': x.enabled, 'aria-label': x.name });
    toggle.onclick = () => {
      x.enabled = !x.enabled;
      toggle.setAttribute('aria-checked', x.enabled);
      send('toggle_extension', { id: x.id, enabled: x.enabled });
    };
    if (x.is_builtin) {
      return h('li', null, h('span', { class: 'entry' }, h('span', { class: 'text' }, h('span', null, x.name), h('small', { class: 'wrap' }, x.description))), toggle);
    }
    const about = [x.version && `Version ${x.version}`, SOURCES[x.source]].filter(Boolean).join(' · ');
    return h('li', { class: 'extension' },
      extensionIcon(x),
      h('div', { class: 'text' },
        h('b', null, x.name), h('small', null, about), x.description && h('p', null, x.description),
        x.permissions.length > 0 && h('details', null, h('summary', null, `Can do ${plural(x.permissions.length, 'thing', 'things')}`), h('ul', { class: 'can' }, ...x.permissions.map((p) => h('li', null, p)))),
        h('div', { class: 'row' },
          x.has_options && x.enabled && textButton('Options', () => send('open_extension_options', { id: x.id })),
          x.enabled && textButton(isPinned(x.id) ? 'Remove from toolbar' : 'Show in toolbar', () => pinExtension(x.id, !isPinned(x.id))),
          confirmTwice(textButton('Remove', null), 'Remove it?', () => send('remove_extension', { id: x.id })))),
      toggle);
  }

  function renderExtensions(e) {
    if (e) {
      S.extensions = e.extensions;
      S.canExtend = e.webview_extensions_supported;
      S.extensionsNote = e.error || (S.canExtend ? '' : 'This version of WebView2 cannot run extensions.');
      S.adding = '';
      if (e.error && !(made.extensions && shownPages().has('extensions') && !sectionOf('extensions'))) toast(e.error);
    }
    renderExtensionButtons();
    renderAddThis();
    made.extensions?.renderMine();
  }

  function addFromStore(id) {
    if (S.isPrivate) { toast('Extensions are managed in a normal window'); return; }
    S.adding = id;
    renderAddThis();
    made.extensions?.renderOffers();
    send('install_extension', { source: id });
  }

  /** On the store's page of an extension, a button in the address bar adds it. */
  function renderAddThis() {
    const url = parseUrl(activeTab()?.url);
    const id = url?.hostname === 'chromewebstore.google.com' && url.pathname.startsWith('/detail/') && /[a-p]{32}/.exec(url.pathname)?.[0];
    const btn = $('btn-add-this');
    btn.hidden = !id || S.isPrivate || !S.canExtend;
    if (btn.hidden) return;
    const has = mine().some((x) => x.id === id);
    btn.disabled = has || S.adding === id;
    setText(btn, has ? 'Added' : S.adding === id ? 'Fetching…' : 'Add to Brave Rust');
    btn.onclick = () => addFromStore(id);
  }

  function askInstall({ extension: x }) {
    S.adding = '';
    renderAddThis();
    made.extensions?.renderOffers();
    $('install-icon').replaceChildren(extensionIcon(x));
    setText($('install-title'), `Add ${x.name}?`);
    setText($('install-about'), [x.version && `Version ${x.version}`, SOURCES[x.source]].filter(Boolean).join(' · '));
    setText($('install-can'), x.permissions.length ? 'It will be able to:' : 'It asks for no special permissions.');
    $('install-list').replaceChildren(...x.permissions.map((p) => h('li', null, p)));
    showPop('install');
    $('install-no').focus();
  }
  const answerInstall = (accept) => () => { closePop('install'); send('answer_install', { accept }); };
  $('install-yes').onclick = answerInstall(true);
  $('install-no').onclick = answerInstall(false);

  // The page: what is installed, and what the store has
  const SHOP = [
    ['discover', 'i-star', 'Discover'], ['popular', 'i-layers', 'Popular'], ['privacy', 'i-shield', 'Privacy and security'],
    ['functionality', 'i-window', 'Browsing'], ['tools', 'i-work', 'Tools'], ['accessibility', 'i-eye', 'Reading and accessibility'],
    ['developer', 'i-code', 'Developer tools'], ['communication', 'i-text', 'Communication'], ['education', 'i-study', 'Learning'],
    ['entertainment', 'i-video', 'Entertainment'], ['shopping', 'i-shop', 'Shopping'], ['social', 'i-user', 'Social networks'],
  ];
  /** Well-known ones to begin with. The store describes them; nobody paid for a place. */
  const STARTERS = [
    ['ddkjiahejlhfcafbddmgiahcphecmpfh', 'uBlock Origin Lite', 'Blocks more ads and trackers, with lists you choose yourself.', 'lsanoOfx5N_t-7gh5Qg9FGIirVEjdCqalZXyLZYRd5d7Fydm83FQhu4Oq0JmlRyMtyF_LfwuQQZyKRTHs6emnFirsA'],
    ['eimadpbcbfnmbkopoojfekhnkhdbieeh', 'Dark Reader', 'A dark look for every website.', 'T66wTLk-gpBBGsMm0SDJJ3VaI8YM0Utr8NaGCSANmXOfb84K-9GmyXORLKoslfxtasKtQ4spDCdq_zlp_t3QQ6SI0A'],
    ['mnjggcdmjocbbbhaepdhchncahnbgone', 'SponsorBlock for YouTube', 'Skips sponsored parts of YouTube videos.', 'oSoXDpjLX_iytl11_ROa1thmFI0xPk9pL8ttEtnFkBI8Cie0Ge8KxVFaokgBRscvUR1cXH4bVeG_C_Fl6kBw3A3_'],
    ['nngceckbapebfimnlniiiahkandclblb', 'Bitwarden', 'The passwords of your Bitwarden account, on every site.', 'J_l8abQyJgx7POjRoDfGaFYWFnYQNpRSy4kH5IlbwSdM-l_gZf2rJlk2NLSQTY8g-U2vrclpb0EZApHyOe6sjzbKcUc'],
    ['gebbhagfogifgggkldgodflihgfeippi', 'Return YouTube Dislike', 'Shows the number of dislikes again.', 'bVYgRXHiKIDU1EqkGv58alRhXu-SjSqi-I_yZHak8ZvZo_kYxMePoqa3pyIX931tzFkQ3b-EbxT7gSk8M1eOSdpDCQ8'],
    ['oldceeleldhonbafppcapldpdifcinji', 'LanguageTool', 'Checks spelling and grammar while you write.', 'aWtP0rIATRVsZjZHBoicvGMeXImFkM4PV4LVJ3SWyJ6LFYDFjHjp2oJYZAND3HW-3Fz0Sgx9liEq2G6Ftq4OIEOO0zE'],
    ['clngdbkpkpeebahjckkjfobafhncgmne', 'Stylus', 'Changes how websites look with styles that others made, or your own.', '2K8pc_5-2DkPam9b3oAWoITZ7IuIz68A5a8Ssg2_MNNHTPWPOPSBVTFdTmeVu9hi8GJxpKbvTekgwpeyGV6vXyBKH80'],
    ['dbepggeogbaibhgnhhndojpepiihcmeb', 'Vimium', 'Follow links and scroll with the keyboard alone.', 'xHL8Vg17H_mzExbnVNQTQpEukXEBf4YEdmvexjSi-JSmIV3v_F5mBCgdIbSq_sGLqbLe-mYnavUufUDudf56MHaUxg'],
    ['ponfpcnoihfmfllpaingbgckeeldkhle', 'Enhancer for YouTube', 'More control over the YouTube player.', '6PBcKpsoS15e2SUqMi6_KGBHsnvUdaRrRYXkHM3zkn5Zzj8TAEJp1_RtykaCfn1DCmyH9PJOKHrMbmtAOnQqtAU8aLs'],
  ].map(([id, name, description, icon]) => ({ id, name, description, icon: `https://lh3.googleusercontent.com/${icon}=s96`, rating: 0, ratings: 0, users: 0, limit: null }));
  const STORE_URL = 'https://chromewebstore.google.com';

  PAGES.extensions = () => {
    /** What the store said, by the words or the category asked for. */
    const answers = new Map();
    let words = '';
    let now = null;
    const count = h('small');

    $('extensions-nav').append(
      ...[['', 'i-puzzle', 'Installed'], ...SHOP].flatMap(([section, icon, label]) => [
        section === 'popular' && h('h2', null, 'Categories'),
        h('button', { type: 'button', 'data-section': section, onclick: () => goTo(section) }, svg(icon), h('span', null, label), !section && count),
      ]).filter(Boolean));
    const goTo = (section) => { words = ''; $('extensions-search').value = ''; send('navigate', { input: `brave://extensions${section && `/${section}`}` }); render(); };
    $('ext-discover').onclick = () => goTo('discover');
    $('extensions-store').onclick = () => send('new_tab', { url: `${STORE_URL}/category/extensions` });
    $('extensions-form').onsubmit = (e) => { e.preventDefault(); words = $('extensions-search').value.trim(); render(); };
    $('extensions-search').addEventListener('input', () => { if (!$('extensions-search').value && words) { words = ''; render(); } });
    $('btn-extension-file').onclick = () => send('install_extension_file');
    $('btn-load-unpacked').onclick = () => send('load_unpacked_extension');
    $('btn-extensions-update').onclick = () => { toast('Looking for updates…'); send('update_extensions'); };
    $('shop-more').onclick = () => send('new_tab', { url: words ? `${STORE_URL}/search/${encodeURIComponent(words)}` : `${STORE_URL}/category/extensions` });

    const people = (n) => (n >= 1e6 ? `${Math.round(n / 1e5) / 10} million` : number(n));
    function offerCard(o) {
      const has = mine().some((x) => x.id === o.id);
      const busy = S.adding === o.id;
      const facts = [o.rating && `★ ${o.rating.toFixed(1)}`, o.users && `${people(o.users)} users`].filter(Boolean).join(' · ');
      const button = h('button', { class: `btn${has ? '' : ' primary'}`, type: 'button', disabled: has || busy, onclick: () => addFromStore(o.id) }, has ? 'Added' : busy ? 'Fetching…' : 'Add');
      return h('article', { class: 'offer', 'data-id': o.id }, siteIcon('', o.icon, 'icon', o.name),
        h('button', { class: 'name', type: 'button', title: `${o.name}\nOpen in the Web Store`, onclick: () => send('new_tab', { url: `${STORE_URL}/detail/${o.id}` }) }, o.name),
        h('small', null, facts || 'Chrome Web Store'), button,
        h('p', { title: o.description }, o.description),
        o.limit && h('span', { class: 'limit' }, svg('i-warning'), o.limit));
    }
    function renderOffers() {
      if (!now) return;
      const answer = now === 'discover' ? { offers: STARTERS } : answers.get(now);
      const offers = answer?.offers || [];
      setText($('shop-title'), words ? `Results for “${words}”` : SHOP.find(([s]) => s === now)?.[2] || '');
      setText($('shop-note'), now === 'discover' ? 'Well-known extensions to begin with. Search above or pick a category for more from the Chrome Web Store.' : '');
      $('shop-note').hidden = now !== 'discover';
      $('shop-list').replaceChildren(...(answer ? offers.map(offerCard) : Array.from({ length: 6 }, () => h('div', { class: 'offer blank' }))));
      $('shop-empty').hidden = !answer || offers.length > 0;
      if (answer && !offers.length) {
        $('shop-empty').replaceChildren(svg(answer.error ? 'i-warning' : 'i-search'), h('span', null, answer.error || 'The Web Store found nothing for that.'),
          answer.error ? h('button', { class: 'btn', type: 'button', onclick: () => { answers.delete(now); render(); } }, 'Try again') : '');
      }
      $('shop-more').hidden = !answer;
    }
    function renderMine() {
      const isEmpty = !mine().length;
      $('ext-builtin').replaceChildren(...S.extensions.filter((x) => x.is_builtin).map(extensionRow));
      $('ext-installed').replaceChildren(...mine().map(extensionRow));
      $('ext-none').hidden = !isEmpty;
      setText(count, isEmpty ? '' : number(mine().length));
      $('btn-extensions-update').hidden = !mine().some((x) => x.source === 'store');
      for (const id of ['btn-extension-file', 'btn-load-unpacked']) document.getElementById(id).disabled = !S.canExtend;
      $('ext-note').hidden = !S.extensionsNote;
      setText($('ext-note'), S.extensionsNote);
      renderOffers();
    }
    function render() {
      const wanted = sectionOf('extensions');
      const section = SHOP.some(([s]) => s === wanted) ? wanted : '';
      const next = words ? `?${words}` : section;
      for (const b of all('[data-section]', $('extensions-nav'))) {
        if (!words && b.dataset.section === section) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
      }
      $('extensions-shop').hidden = !next;
      $('extensions-mine').hidden = !!next;
      if (now === next && (!next || next === 'discover' || answers.has(next))) return;
      now = next;
      $('extensions-body').scrollTop = 0;
      if (next && next !== 'discover' && !answers.has(next)) send('browse_store', { text: words, category: words ? '' : section });
      renderOffers();
    }
    renderMine();
    return {
      opened() { S.extensionsNote = ''; renderMine(); },
      closed() { words = ''; now = null; $('extensions-search').value = ''; $('shop-list').replaceChildren(); },
      render, renderMine, renderOffers,
      receive({ text, category, offers, error }) {
        // A failure is not kept, so that opening the category again asks again.
        const key = text ? `?${text}` : category;
        answers.set(key, { offers, error });
        if (key === now) renderOffers();
        if (error) answers.delete(key);
      },
    };
  };

  // ---------------------------------------------------------------- profiles

  const AVATARS = { letter: 'Initial', home: 'Home', work: 'Work', study: 'Study', game: 'Games', music: 'Music', code: 'Code', travel: 'Travel', shop: 'Shopping' };
  const avatarOf = (p, cls = '') => h('span', { class: `avatar ${cls}`, 'data-color': p.color, 'aria-hidden': 'true' },
    p.avatar === 'letter' ? ([...(p.name || '?')][0] || '?').toUpperCase() : svg(`i-${p.avatar}`));

  const profileState = (p) => (p.is_current ? 'This window' : p.is_running ? 'Open' : 'Closed');
  function renderProfiles() {
    const current = S.profiles.find((p) => p.is_current);
    $('btn-profile').hidden = S.isPrivate || !current;
    if (current) {
      $('btn-profile').replaceChildren(avatarOf(current, 'small'));
      $('btn-profile').title = `Profile: ${current.name}`;
      $('btn-profile').setAttribute('aria-label', $('btn-profile').title);
    }
    $('profiles-switch').replaceChildren(...S.profiles.map((p) => h('li', null, h('button', {
      class: 'entry', type: 'button', 'aria-current': p.is_current ? 'true' : null,
      onclick: () => { closePop('profiles'); if (!p.is_current) send('open_profile', { id: p.id }); },
    }, avatarOf(p), h('span', { class: 'text' }, h('span', null, p.name), h('small', null, profileState(p)))))));
    made.settings?.renderProfileList();
  }
  $('btn-profile').onclick = () => { if (pops.profiles.hidden) send('list_profiles'); togglePop('profiles'); };
  $('profiles-manage').onclick = () => openSettings('profiles');

