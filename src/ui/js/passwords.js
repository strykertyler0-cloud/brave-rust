  // ---------------------------------------------------------------- passwords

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
      const pick = (e) => { e.preventDefault(); beQuiet(); closePop('logins'); send('fill_password', { id: p.id }); };
      return h('li', null, h('button', { class: 'entry', type: 'button', onmousedown: (e) => { if (e.button === 0) pick(e); }, onkeydown: (e) => { if (e.key === 'Enter') pick(e); } },
        siteIcon(p.origin), h('span', { class: 'text' }, h('span', null, p.username || 'No username'), h('small', null, host === here ? '••••••••' : `Saved for ${host}`))));
    }));
  }

  /** A page asks for a password that does not exist yet. */
  function offerNew(password) {
    // Pressing already moves focus out of the page's field, so act on the press.
    const pick = (e) => { e.preventDefault(); beQuiet(); closePop('logins'); send('use_suggested_password'); };
    $('logins-list').replaceChildren(h('li', null, h('button', { class: 'entry', type: 'button', onmousedown: (e) => { if (e.button === 0) pick(e); }, onkeydown: (e) => { if (e.key === 'Enter') pick(e); } },
      h('span', { class: 'icon' }, svg('i-key')), h('span', { class: 'text' }, h('span', null, 'Use a strong password'), h('small', { class: 'wrap' }, h('code', null, password)), h('small', { class: 'wrap' }, 'It is saved for you')))));
  }

  /** After filling a page in, its fields have the focus: nothing has to be offered then. */
  let quietUntil = 0;
  let quietIn = 0;
  const beQuiet = () => { quietUntil = Date.now() + 1500; quietIn = S.activeId; };
  let fieldTimer = 0;
  function showLoginField(e) {
    clearTimeout(fieldTimer);
    if (!e.field) {
      if (loginField) fieldTimer = setTimeout(() => { loginField = null; closePop('logins'); }, 200);
      return;
    }
    if (e.tab_id !== S.activeId || !(e.logins.length || e.suggestion) || (Date.now() < quietUntil && quietIn === e.tab_id)) return;
    loginField = e.field;
    if (e.suggestion) offerNew(e.suggestion); else fillLogins(e.logins);
    openPop('logins');
  }
  $('btn-passwords').onclick = () => {
    loginField = null;
    if (!pops.logins.hidden) { closePop('logins'); return; }
    fillLogins(S.pageLogins);
    openPop('logins');
    $('logins-list').querySelector('button')?.focus({ preventScroll: true });
  };
  $('logins-manage').onmousedown = (e) => { e.preventDefault(); openBuiltin('passwords'); };
  $('logins-manage').onclick = () => openBuiltin('passwords');

  function askSave(e) {
    setText($('save-title'), `${e.update ? 'Update' : 'Save'} password for ${hostOf(e.origin)}?`);
    setText($('save-user'), e.username || 'No username');
    setText($('save-yes'), e.update ? 'Update' : 'Save');
    showPop('save');
  }
  const answerSave = (answer) => () => { closePop('save'); send('answer_save_password', { answer }); };
  $('save-yes').onclick = answerSave('save');
  $('save-never').onclick = answerSave('never');
  $('save-later').onclick = answerSave('not_now');

  // The page
  PAGES.passwords = () => {
    const PARTS = [['', 'i-key', 'All passwords'], ['checkup', 'i-shield', 'Check-up'], ['generator', 'i-code', 'Make a password'], ['transfer', 'i-swap', 'Import and export']];
    /** The login whose details are open, and the one that waits to be edited. */
    let open = null;
    let editing = null;
    let wanted = null;
    /** What is wrong with a login, by ID. */
    let troubles = new Map();
    let checkup = null;
    let isAsking = false;
    let shownPart = null;
    let hideTimer = 0;

    const login = (id) => S.passwords.find((p) => p.id === id);
    const known = () => S.passwords.filter((p) => troubles.has(p.id)).length;
    $('passwords-settings').onclick = () => openSettings('passwords');

    // ---- All passwords
    /** Shown for half a minute: long enough to type, too short to forget. */
    function reveal(e) {
      if (wanted === e.id) { wanted = null; edit(login(e.id), e); return; }
      S.revealed.set(e.id, e);
      clearTimeout(hideTimer);
      hideTimer = setTimeout(hide, 30000);
      renderList();
    }
    function hide() { clearTimeout(hideTimer); if (S.revealed.size) { S.revealed.clear(); renderList(); } }

    const since = (at) => (at ? whenShort(at) : 'never');
    function details(p) {
      const secret = S.revealed.get(p.id);
      const remove = confirmTwice(h('button', { class: 'btn danger quiet', type: 'button' }, 'Delete'), 'Really delete it?', () => { open = null; send('delete_password', { id: p.id }); });
      const line = (label, value, ...tools) => h('div', { class: 'line' }, h('span', null, label), h('code', null, value), ...tools);
      return h('div', { class: 'about-login' },
        troubles.has(p.id) && h('p', { class: 'trouble' }, svg('i-warning'), troubles.get(p.id)),
        line('Username', p.username || 'None', p.username && iconButton('i-copy', 'Copy username', () => { copyText(p.username); toast('Username copied'); })),
        line('Password', secret ? secret.password : '••••••••••',
          iconButton('i-eye', secret ? 'Hide password' : 'Show password', () => (secret ? hide() : send('reveal_password', { id: p.id }))),
          iconButton('i-copy', 'Copy password', () => send('copy_password', { id: p.id }))),
        (p.has_note || secret?.note) && line('Note', secret ? secret.note : 'Shown with the password'),
        h('div', { class: 'row' }, h('small', null, `Changed ${since(p.updated_at)}, last filled in ${since(p.used_at)}`),
          remove,
          h('button', { class: 'btn', type: 'button', onclick: () => { wanted = p.id; send('reveal_password', { id: p.id }); } }, 'Edit'),
          h('button', { class: 'btn', type: 'button', onclick: () => send('new_tab', { url: p.origin }) }, 'Open website')));
    }
    function row(p) {
      const isOpen = open === p.id;
      return h('li', { 'data-id': p.id, class: isOpen ? 'open' : null },
        h('button', { class: 'entry', type: 'button', 'aria-expanded': isOpen, onclick: () => { open = isOpen ? null : p.id; hide(); renderList(true); } },
          siteIcon(p.origin), h('span', { class: 'text' }, h('span', null, shortUrl(p.origin)), h('small', null, p.username || 'No username')),
          troubles.has(p.id) && h('span', { class: 'badge', title: troubles.get(p.id) }, svg('i-warning')), svg('i-next')),
        isOpen && details(p));
    }
    let drawn = '';
    function renderList(isMoving) {
      const matches = wordsIn($('passwords-filter'));
      const list = S.passwords.filter((p) => matches(`${p.origin} ${p.username}`));
      if (open && !list.some((p) => p.id === open)) open = null;
      // Typing or an icon must not draw hundreds of rows again for nothing.
      const now = JSON.stringify([list, open, [...S.revealed.keys()], [...troubles]]);
      if (now !== drawn) {
        drawn = now;
        const had = document.activeElement?.closest('.vault > li')?.dataset.id;
        $('passwords-list').replaceChildren(...list.map(row));
        const el = open && $('passwords-list').querySelector('.about-login');
        if (el && isMoving) slideOpen(el);
        if (had) $('passwords-list').querySelector(`[data-id="${had}"] .entry`)?.focus({ preventScroll: true });
      }
      $('passwords-empty').hidden = list.length > 0;
      $('passwords-foot').hidden = !list.length;
      emptyNote($('passwords-empty'), 'i-key', S.passwords.length ? 'No password matches that.' : 'No passwords yet. Import them from Brave, add one, or sign in somewhere and save it.');
    }
    $('passwords-filter').addEventListener('input', () => renderList());

    // ---- Adding and editing
    function edit(p, secret) {
      editing = p ? p.id : null;
      setText($('password-title'), p ? 'Edit password' : 'Add a password');
      $('password-form').reset();
      $('password-url').value = p ? shortUrl(p.origin) === hostOf(p.origin) && p.origin.startsWith('https:') ? hostOf(p.origin) : p.origin : '';
      $('password-user').value = p?.username || '';
      $('password-value').value = secret?.password || '';
      $('password-note').value = secret?.note || '';
      show(false);
      showDialog($('password-dialog'), p ? $('password-value') : $('password-url'));
    }
    function show(is) { $('password-value').type = is ? 'text' : 'password'; relabel($('password-show'), is ? 'Hide' : 'Show'); }
    $('btn-password-add').onclick = () => edit(null);
    $('password-show').onclick = () => show($('password-value').type === 'password');
    $('password-make').onclick = () => { makingFor = 'dialog'; send('generate_password', { recipe: recipe() }); };
    $('password-cancel').onclick = () => $('password-dialog').close();
    $('password-dialog').addEventListener('close', () => { $('password-form').reset(); editing = null; });
    $('password-form').onsubmit = () => {
      const typed = { url: $('password-url').value.trim(), username: $('password-user').value.trim(), password: $('password-value').value, note: $('password-note').value };
      if (editing === null) send('add_password', typed);
      else send('edit_password', { id: editing, ...typed });
      S.revealed.clear();
    };

    // ---- Making one
    let makingFor = 'page';
    const isOn = (el) => el.getAttribute('aria-checked') === 'true';
    const recipe = () => ({ length: Number($('made-length').value), digits: isOn($('made-digits')), signs: isOn($('made-signs')) });
    function make() { setText($('made-count'), $('made-length').value); makingFor = 'page'; send('generate_password', { recipe: recipe() }); }
    function generated({ password }) {
      if (makingFor === 'dialog') { $('password-value').value = password; show(true); return; }
      // Numbers and signs stand out, for whoever has to type it.
      $('made-password').replaceChildren(...[...password].map((c) => (/[a-z]/i.test(c) ? c : h(/\d/.test(c) ? 'b' : 'i', null, c))));
      $('made-password').dataset.password = password;
    }
    $('made-length').oninput = make;
    for (const id of ['made-digits', 'made-signs']) $(id).onclick = (e) => { e.currentTarget.setAttribute('aria-checked', !isOn(e.currentTarget)); make(); };
    $('made-again').onclick = make;
    $('made-copy').onclick = () => send('copy_made_password', { password: $('made-password').dataset.password });

    // ---- Check-up
    function ask(leaks) {
      if (leaks) { isAsking = true; renderCheckup(); }
      send(leaks ? 'check_leaks' : 'check_passwords');
    }
    function checked(e) {
      const before = checkup?.leaked;
      if (e.checkup.leaked) isAsking = false;
      if (e.error) { isAsking = false; toast(`The leaks could not be checked. ${e.error}`); }
      checkup = { ...e.checkup, leaked: e.checkup.leaked ?? before?.filter(login) ?? null };
      troubles = new Map();
      const note = (ids, text) => { for (const id of ids) if (login(id) && !troubles.has(id)) troubles.set(id, text); };
      note(checkup.leaked || [], 'This password is known from a leak. Change it on the website.');
      note(checkup.reused.flat(), 'You use this password on more than one website.');
      note(checkup.weak, 'This password is easy to guess.');
      renderCheckup();
      renderParts();
      renderList();
    }
    const plain = (id) => {
      const p = login(id);
      return p && h('li', null, h('button', { class: 'entry', type: 'button', onclick: () => { open = id; $('passwords-filter').value = ''; send('navigate', { input: 'brave://passwords' }); } },
        siteIcon(p.origin), h('span', { class: 'text' }, h('span', null, shortUrl(p.origin)), h('small', null, p.username || 'No username')), svg('i-next')));
    };
    function renderCheckup() {
      if (!checkup) return;
      const all = S.passwords.length;
      const bad = known();
      const share = all ? Math.round((all - bad) / all * 100) : 100;
      $('checkup-ring').style.setProperty('--share', share);
      $('checkup-ring').dataset.level = share >= 90 ? 'good' : share >= 60 ? 'fair' : 'poor';
      setText($('checkup-title'), !all ? 'Nothing to check yet' : bad ? `${plural(bad, 'password', 'passwords')} to change` : 'Your passwords look good');
      setText($('checkup-text'), !all ? 'Once you save passwords, the weak ones show up here.' : bad ? 'Open one, go to its website and let the browser make a new password for you.' : checkup.leaked ? `${plural(all, 'password', 'passwords')}, none of them weak, repeated or known from a leak.` : `${plural(all, 'password', 'passwords')}, none of them weak or repeated.`);
      const leaked = checkup.leaked;
      setText($('leaks-text'), isAsking ? 'Asking…' : leaked ? (leaked.length ? 'Anyone can look these up. Change them first' : 'None of yours is in a known leak') : 'Asks haveibeenpwned.com. It gets five characters of a scrambled form, never a password or a website');
      $('btn-leaks').disabled = isAsking || !all;
      $('btn-leaks').textContent = leaked ? 'Check again' : 'Check now';
      $('leaked-list').replaceChildren(...(leaked || []).map(plain).filter(Boolean));
      setText($('reused-text'), checkup.reused.length ? 'Whoever learns one of them gets into all' : 'Every website has its own');
      $('reused-list').replaceChildren(...checkup.reused.map((group) => h('ul', { class: 'rows' }, ...group.map(plain).filter(Boolean))));
      setText($('weak-text'), checkup.weak.length ? 'Short, or made of words and numbers that are tried first' : 'None');
      $('weak-list').replaceChildren(...checkup.weak.map(plain).filter(Boolean));
    }
    $('btn-leaks').onclick = () => ask(true);

    // ---- Import and export
    $('btn-import').onclick = () => { $('import-done').hidden = true; send('import_passwords'); };
    $('btn-import-delete').onclick = () => { $('import-done').hidden = true; send('delete_import_file'); };
    $('btn-export').onclick = () => send('export_passwords');
    confirmTwice($('btn-passwords-clear'), 'Delete every password?', () => send('delete_all_passwords'));
    function showImport(e) {
      const parts = [e.added && `${number(e.added)} added`, e.updated && `${number(e.updated)} updated`, e.unchanged && `${number(e.unchanged)} already here`, e.skipped && `${number(e.skipped)} skipped (apps and empty entries)`].filter(Boolean);
      setText($('import-result'), parts.length ? `Passwords imported: ${parts.join(', ')}.` : 'That file had no passwords in it.');
      $('btn-import-delete').title = e.file;
      $('import-done').hidden = false;
    }

    // ---- The page
    const partNow = () => { const part = sectionOf('passwords'); return PARTS.some(([p]) => p === part) ? part : ''; };
    function renderParts() {
      const now = partNow();
      const counts = { '': S.passwords.length, checkup: known() };
      const key = `${now} ${JSON.stringify(counts)}`;
      if ($('passwords-parts').dataset.now === key) return;
      $('passwords-parts').dataset.now = key;
      $('passwords-parts').replaceChildren(...PARTS.map(([part, icon, label]) => h('button', {
        type: 'button', 'aria-current': part === now ? 'page' : null, onclick: () => send('navigate', { input: `brave://passwords${part && `/${part}`}` }),
      }, svg(icon), h('span', null, label), h('small', { class: part === 'checkup' && counts[part] ? 'alert' : null }, counts[part] ? number(counts[part]) : ''))));
    }
    function render() {
      const now = partNow();
      renderParts();
      if (now !== shownPart) {
        shownPart = now;
        for (const el of $('passwords-body').children) el.hidden = el.dataset.part !== now;
        $('passwords-body').scrollTop = 0;
        hide();
        if (now === 'generator') make();
        if (now === 'transfer') $('btn-passwords-clear').disabled = !S.passwords.length;
      }
      renderList();
    }
    /** The list has changed: what was found out about it may be old. */
    function listed() { renderList(); renderParts(); $('btn-export').disabled = $('btn-passwords-clear').disabled = !S.passwords.length; ask(false); }
    return {
      opened() { shownPart = null; send('list_passwords'); },
      closed() { hide(); open = null; wanted = null; drawn = ''; $('passwords-filter').value = ''; $('passwords-list').replaceChildren(); $('made-password').replaceChildren(); delete $('made-password').dataset.password; $('import-done').hidden = true; if ($('password-dialog').open) $('password-dialog').close(); },
      render, reveal, listed, checked, generated, showImport,
    };
  };

