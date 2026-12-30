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

