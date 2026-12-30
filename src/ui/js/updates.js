  // ---------------------------------------------------------------- new versions

  const SEEN_KEY = 'brave_rust_update_seen';
  const SEEN_ENGINE_KEY = 'brave_rust_engine_seen';
  const ENGINE_PAGE = 'https://developer.microsoft.com/microsoft-edge/webview2/consumer/';

  /** Not while the user is busy with the start. */
  const ENGINE_NOTICE_MS = 12000;

  /** Say once that Windows left the engine behind. */
  function noticeOldEngine() {
    if (!S.engine.is_old || S.isPrivate || load(SEEN_ENGINE_KEY, '') === S.engine.version) return;
    store(SEEN_ENGINE_KEY, S.engine.version);
    toast('The engine that shows websites is out of date', 'See more', () => openSettings('about'));
  }

  /** What to say about updates, and what the button beside it does. */
  function updateNews() {
    const u = S.update;
    const restart = ['Restart now', () => send('restart_browser')];
    const check = (label) => [label, () => send('check_for_updates')];
    switch (u.stage) {
      case 'checking': return { title: `Brave Rust ${S.version}`, text: 'Looking for a new version…' };
      case 'available': return { title: `Version ${u.version} is here`, text: `You have ${S.version}. The download is ${bytes(u.size)}.`, action: ['Update now', () => send('install_update')] };
      case 'downloading': return { title: `Getting version ${u.version}`, text: `${bytes(u.received)} of ${bytes(u.size)}`, share: u.size ? u.received / u.size : 0 };
      case 'ready': return { title: `Version ${u.version || ''} is ready`.replace('  ', ' '), text: 'Restart to use it. Your tabs come back.', action: restart };
      case 'failed': return { title: 'That did not work', text: `${u.message}.`, action: u.version ? ['Try again', () => send('install_update')] : check('Try again') };
      default: return {
        title: `Brave Rust ${S.version}`,
        text: u.checked_at ? `This is the latest version. Checked ${whenShort(u.checked_at)}.` : 'Not checked for a new version yet.',
        action: check('Check now'),
      };
    }
  }

  function showUpdate(status) {
    const before = S.update.stage;
    S.update = status;
    const waits = ['available', 'ready'].includes(status.stage);
    $('btn-menu').classList.toggle('news', waits);
    relabel($('btn-menu'), waits ? `Menu. ${updateNews().title}` : 'Menu');
    made.settings?.renderUpdate();
    if (before === status.stage || shownPages().has('settings')) return;
    if (status.stage === 'available' && load(SEEN_KEY, '') !== status.version && !S.isPrivate) {
      store(SEEN_KEY, status.version);
      toast(`Version ${status.version} is here`, 'See what is new', () => openSettings('about'));
    } else if (status.stage === 'ready') toast(`Version ${status.version || ''} is ready`, 'Restart', () => send('restart_browser'));
    else if (status.stage === 'failed') toast('The update did not work', 'Details', () => openSettings('about'));
  }

  /** The first entry of the menu while a new version waits. */
  function updateMenuItem() {
    if (S.update.stage === 'available') return ['i-up', `Update to ${S.update.version}`, () => openSettings('about')];
    if (S.update.stage === 'ready') return ['i-reload', 'Restart to update', () => send('restart_browser')];
    return null;
  }

