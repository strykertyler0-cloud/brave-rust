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
      ['i-puzzle', 'Manage extensions', () => openSettings('extensions')],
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
    if (S.isPrivate || !mine().some((x) => x.enabled)) openSettings('extensions');
    else togglePop('extensions');
  };
  $('extensions-manage').onclick = () => openSettings('extensions');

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

  let extensionsNote = '';
  function renderExtensions(e) {
    if (e) {
      S.extensions = e.extensions;
      extensionsNote = e.error || (e.webview_extensions_supported ? '' : 'This version of WebView2 cannot run extensions.');
      for (const id of ['btn-extension-add', 'btn-extension-file', 'btn-load-unpacked']) document.getElementById(id).disabled = !e.webview_extensions_supported;
      extensionBusy(false);
      if (e.error && !settingsShown) toast(e.error);
    }
    renderExtensionButtons();
    $('ext-builtin').replaceChildren(...S.extensions.filter((x) => x.is_builtin).map(extensionRow));
    $('ext-installed').replaceChildren(...mine().map(extensionRow));
    $('btn-extensions-update').hidden = !mine().some((x) => x.source === 'store');
    $('ext-note').hidden = !extensionsNote;
    setText($('ext-note'), extensionsNote);
  }

  function extensionBusy(on) {
    setText($('btn-extension-add'), on ? 'Fetching…' : 'Add');
    $('btn-extension-add').classList.toggle('busy', on);
  }
  $('extension-form').onsubmit = (e) => {
    e.preventDefault();
    const source = $('extension-source').value.trim();
    if (!source) { $('extension-source').focus(); return; }
    extensionBusy(true);
    send('install_extension', { source });
  };
  $('btn-extension-file').onclick = () => send('install_extension_file');
  $('btn-load-unpacked').onclick = () => send('load_unpacked_extension');
  $('btn-extensions-update').onclick = () => { toast('Looking for updates…'); send('update_extensions'); };

  function askInstall({ extension: x }) {
    extensionBusy(false);
    $('extension-source').value = '';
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

  // ---------------------------------------------------------------- profiles

  const AVATARS = { letter: 'Initial', home: 'Home', work: 'Work', study: 'Study', game: 'Games', music: 'Music', code: 'Code', travel: 'Travel', shop: 'Shopping' };
  const avatarOf = (p, cls = '') => h('span', { class: `avatar ${cls}`, 'data-color': p.color, 'aria-hidden': 'true' },
    p.avatar === 'letter' ? ([...(p.name || '?')][0] || '?').toUpperCase() : svg(`i-${p.avatar}`));

  function renderProfiles() {
    const current = S.profiles.find((p) => p.is_current);
    $('btn-profile').hidden = S.isPrivate || !current;
    if (current) {
      $('btn-profile').replaceChildren(avatarOf(current, 'small'));
      $('btn-profile').title = `Profile: ${current.name}`;
      $('btn-profile').setAttribute('aria-label', $('btn-profile').title);
    }
    const state = (p) => (p.is_current ? 'This window' : p.is_running ? 'Open' : 'Closed');
    $('profiles-switch').replaceChildren(...S.profiles.map((p) => h('li', null, h('button', {
      class: 'entry', type: 'button', 'aria-current': p.is_current ? 'true' : null,
      onclick: () => { closePop('profiles'); if (!p.is_current) send('open_profile', { id: p.id }); },
    }, avatarOf(p), h('span', { class: 'text' }, h('span', null, p.name), h('small', null, state(p)))))));
    $('profiles-list').replaceChildren(...S.profiles.map((p) => h('li', null,
      h('span', { class: 'entry' }, avatarOf(p), h('span', { class: 'text' }, h('span', null, p.name), h('small', null, state(p)))),
      !p.is_current && textButton('Open', () => send('open_profile', { id: p.id })),
      iconButton('i-edit', `Change ${p.name}`, () => editProfile(p)))));
  }
  $('btn-profile').onclick = () => { if (pops.profiles.hidden) send('list_profiles'); togglePop('profiles'); };
  $('profiles-manage').onclick = () => openSettings('profiles');
  $('btn-profile-add').onclick = () => editProfile(null);

  let editing = { id: null, avatar: 'letter', color: 'iris' };
  function editProfile(p) {
    const unused = Object.keys(COLORS).find((c) => !S.profiles.some((x) => x.color === c)) || 'iris';
    editing = p ? { id: p.id, avatar: p.avatar, color: p.color } : { id: null, avatar: 'letter', color: unused };
    setText($('profile-title'), p ? 'Change profile' : 'Add a profile');
    setText($('profile-save'), p ? 'Save' : 'Add and open');
    $('profile-hint').hidden = !!p;
    $('profile-name').value = p?.name || '';
    // The first profile holds everything from before there were profiles.
    $('profile-delete').hidden = !p || p.is_current || p.id === 'default';
    $('profile-delete').disabled = !!p?.is_running;
    $('profile-delete').title = p?.is_running ? 'Close its windows first' : '';
    colorPicker($('profile-colors'), editing.color, (color) => { editing.color = color; renderAvatars(); });
    renderAvatars();
    showDialog($('profile-dialog'), $('profile-name'));
  }
  function renderAvatars() {
    const name = $('profile-name').value.trim();
    $('profile-avatars').replaceChildren(...Object.entries(AVATARS).map(([avatar, label]) => h('button', {
      type: 'button', role: 'radio', 'aria-checked': avatar === editing.avatar, title: label, 'aria-label': label,
      onclick: () => { editing.avatar = avatar; renderAvatars(); },
    }, avatarOf({ name, avatar, color: editing.color }))));
  }
  $('profile-name').addEventListener('input', renderAvatars);
  $('profile-cancel').onclick = () => $('profile-dialog').close();
  confirmTwice($('profile-delete'), 'Delete with all its data?', () => { $('profile-dialog').close(); send('delete_profile', { id: editing.id }); });
  $('profile-form').onsubmit = (e) => {
    const name = $('profile-name').value.trim();
    if (!name) { e.preventDefault(); $('profile-name').focus(); return; }
    const args = { name, avatar: editing.avatar, color: editing.color };
    if (editing.id == null) send('create_profile', args);
    else send('update_profile', { id: editing.id, ...args });
  };

