  // ---------------------------------------------------------------- passwords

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
    showPop('save');
  }
  const answerSave = (answer) => () => { closePop('save'); send('answer_save_password', { answer }); };
  $('save-yes').onclick = answerSave('save');
  $('save-never').onclick = answerSave('never');
  $('save-later').onclick = answerSave('not_now');

