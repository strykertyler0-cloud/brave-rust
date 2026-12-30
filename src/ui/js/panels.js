  // ---------------------------------------------------------------- side panel

  const PANELS = { tabs: 'Tabs', bookmarks: 'Bookmarks', history: 'History', downloads: 'Downloads' };
  const togglePanel = (panel) => send('toggle_side_panel', { panel });
  for (const btn of all('.foot [data-panel]')) btn.onclick = () => togglePanel(btn.dataset.panel);
  $('btn-panel-close').onclick = () => { if (S.panel !== 'none') togglePanel(S.panel); };

  const openSettings = (section = '') => { closeMenus(); send('open_settings', { section }); };
  for (const btn of all('[data-open]')) btn.onclick = () => openSettings(btn.dataset.open);

  function renderPanel() {
    const open = S.panel !== 'none';
    $('panel').hidden = !open;
    document.body.classList.toggle('panel-open', open);
    for (const btn of all('.foot [data-panel]')) btn.setAttribute('aria-pressed', btn.dataset.panel === S.panel);
    $('btn-tab-search').setAttribute('aria-pressed', S.panel === 'tabs');
    for (const view of all('.view')) view.hidden = view.dataset.view !== S.panel;
    renderPanes();
    placeSticky();
    watchResources();
    if (open) setText($('panel-title'), PANELS[S.panel]);
  }

  function entry(url, title, sub, icon) {
    return h('button', { class: 'entry', type: 'button', title: `${title}\n${url}`, ...linkEvents(url) },
      icon || siteIcon(url), h('span', { class: 'text' }, h('span', null, title), h('small', null, sub)));
  }

  function renderBookmarks() {
    const matches = wordsIn($('bookmarks-filter'));
    const list = S.bookmarks.filter((b) => matches(`${b.title} ${b.url}`));
    $('bookmarks-list').replaceChildren(...list.map((b) => h('li', null,
      entry(b.url, b.title, shortUrl(b.url)),
      !S.isPrivate && removeButton('Remove bookmark', () => send('remove_bookmark', { id: b.id })))));
    $('bookmarks-empty').hidden = list.length > 0;
    emptyNote($('bookmarks-empty'), 'i-star', S.bookmarks.length ? 'No bookmark matches that.' : `Press ${keyOf('bookmark') || 'the star'} on a page to bookmark it.`);
  }
  $('bookmarks-filter').addEventListener('input', renderBookmarks);

  $('bookmarks-bar-all').onclick = () => togglePanel('bookmarks');
  function renderBookmarksBar() {
    // Oldest first, so a new bookmark does not move the ones you are used to.
    $('bookmarks-bar-empty').hidden = S.bookmarks.length > 0;
    $('bookmarks-bar-list').replaceChildren(...S.bookmarks.slice().reverse().slice(0, 40).map((b) => h('button', { type: 'button', title: b.url, ...linkEvents(b.url) }, siteIcon(b.url), h('span', null, b.title))));
  }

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
    emptyNote($('history-empty'), 'i-history', $('history-filter').value ? 'Nothing in your history matches that.' : 'Pages you visit show up here.');
    $('history-private').hidden = !S.isPrivate;
    $('btn-history-clear').hidden = S.isPrivate || !S.history.length;
  }
  const queryHistory = () => send('list_history', { query: $('history-filter').value, limit: 200 });
  $('history-filter').addEventListener('input', queryHistory);
  confirmTwice($('btn-history-clear'), 'Delete all history?', () => { $('history-filter').value = ''; forgetIcons(); send('clear_history'); });

  // ---------------------------------------------------------------- downloads

  const CATEGORIES = {
    documents: ['i-file', 'Documents'], images: ['i-image', 'Pictures'], video: ['i-video', 'Videos'], audio: ['i-music', 'Music'],
    archives: ['i-archive', 'Archives'], programs: ['i-window', 'Programs'], other: ['i-file', 'Other'],
  };
  const OPEN_STATES = ['asking', 'queued', 'in_progress', 'paused'];
  const downloadNodes = new Map();
  let downloadKind = '';

  function timeLeft(seconds) {
    if (seconds < 60) return `${Math.max(1, Math.round(seconds))} s left`;
    if (seconds < 3600) return `${Math.round(seconds / 60)} min left`;
    return `${(seconds / 3600).toFixed(1)} h left`;
  }

  function downloadStatus(d) {
    const size = d.total_bytes ? `${bytes(d.received_bytes)} of ${bytes(d.total_bytes)}` : bytes(d.received_bytes);
    const from = hostOf(d.url);
    switch (d.state) {
      case 'asking': return d.note;
      case 'queued': return 'Waiting for other downloads';
      case 'in_progress': return [size, d.bytes_per_second && `${bytes(d.bytes_per_second)}/s`, d.seconds_left != null && timeLeft(d.seconds_left)].filter(Boolean).join(' · ');
      case 'paused': return `Paused at ${size}`;
      case 'completed': return d.exists ? [bytes(d.received_bytes), from].filter(Boolean).join(' · ') : 'Moved or deleted';
      case 'cancelled': return d.note || 'Cancelled';
      default: return d.note || 'Failed';
    }
  }

  const control = (d, action) => () => send('control_download', { id: d.id, action });
  function downloadActions(d) {
    const button = (icon, label, action) => iconButton(icon, label, control(d, action));
    switch (d.state) {
      case 'asking': return [button('i-check', 'Download', 'accept'), button('i-close', 'Cancel', 'cancel')];
      case 'queued': return [button('i-close', 'Cancel', 'cancel')];
      case 'in_progress': return [button('i-pause', 'Pause', 'pause'), button('i-close', 'Cancel', 'cancel')];
      case 'paused': return [button('i-play', 'Resume', 'resume'), button('i-close', 'Cancel', 'cancel')];
      case 'completed': return [button('i-folder', 'Show in folder', 'show'), button('i-close', 'Remove from list', 'remove')];
      default: return [button('i-reload', 'Try again', 'retry'), button('i-close', 'Remove from list', 'remove')];
    }
  }

  /** Rows are kept and updated, so that a button stays put while numbers change. */
  function downloadRow(d) {
    let node = downloadNodes.get(d.id);
    if (!node) {
      const name = h('span');
      const status = h('small', { class: 'wrap' });
      const progress = h('i');
      const bar = h('div', { class: 'bar' }, progress);
      const icon = h('span', { class: 'icon' });
      const actions = h('span', { class: 'actions' });
      const main = h('button', { class: 'entry', type: 'button' }, icon, h('span', { class: 'text' }, name, bar, status));
      node = { el: h('li', { class: 'download' }, main, actions), main, name, status, bar, progress, icon, actions, key: '' };
      downloadNodes.set(d.id, node);
    }
    const key = `${d.state}|${d.exists}|${d.filename}|${d.category}`;
    if (node.key !== key) {
      node.key = key;
      node.el.dataset.state = d.state;
      setText(node.name, d.filename);
      node.icon.replaceChildren(svg(d.state === 'failed' ? 'i-warning' : (CATEGORIES[d.category] || CATEGORIES.other)[0]));
      node.actions.replaceChildren(...downloadActions(d));
      const openable = d.state === 'completed' && d.exists;
      node.main.onclick = openable ? control(d, 'open') : null;
      node.main.title = openable ? `Open ${d.filename}` : d.filename;
      node.el.classList.toggle('gone', d.state === 'cancelled' || (d.state === 'completed' && !d.exists));
    }
    node.bar.hidden = d.state !== 'in_progress' && d.state !== 'paused';
    node.bar.classList.toggle('unknown', !d.total_bytes && d.state === 'in_progress');
    node.progress.style.width = `${d.total_bytes ? Math.min(100, d.received_bytes / d.total_bytes * 100) : 100}%`;
    setText(node.status, downloadStatus(d));
    return node.el;
  }

  function renderDownloads() {
    const busy = S.downloads.filter((d) => d.state === 'in_progress');
    const open = S.downloads.filter((d) => OPEN_STATES.includes(d.state));
    $('btn-downloads').hidden = !S.downloads.length;
    const known = busy.filter((d) => d.total_bytes > 0);
    const total = known.reduce((n, d) => n + d.total_bytes, 0);
    const done = known.reduce((n, d) => n + d.received_bytes, 0);
    $('downloads-meter').hidden = !busy.length;
    $('downloads-meter').style.transform = `scaleX(${total ? Math.max(0.05, done / total) : 1})`;
    askDownload();
    if (S.panel !== 'downloads') return;

    const kinds = Object.keys(CATEGORIES).filter((k) => S.downloads.some((d) => d.category === k));
    if (!kinds.includes(downloadKind)) downloadKind = '';
    $('download-kinds').hidden = kinds.length < 2;
    $('download-kinds').replaceChildren(...['', ...kinds].map((k) => h('button', {
      class: 'chip', type: 'button', 'aria-pressed': k === downloadKind, onclick: () => { downloadKind = k; renderDownloads(); },
    }, k ? CATEGORIES[k][1] : 'All')));

    const matches = wordsIn($('downloads-filter'));
    const list = S.downloads.filter((d) => (!downloadKind || d.category === downloadKind) && matches(`${d.filename} ${d.url}`));
    reconcile($('downloads-list'), list.map(downloadRow));
    for (const id of downloadNodes.keys()) if (!S.downloads.some((d) => d.id === id)) downloadNodes.delete(id);
    $('downloads-empty').hidden = list.length > 0;
    emptyNote($('downloads-empty'), 'i-download', S.downloads.length ? 'No download matches that.' : 'Files you download show up here.');
    $('btn-downloads-clear').hidden = S.downloads.length === open.length;
  }
  $('downloads-filter').addEventListener('input', renderDownloads);
  $('btn-downloads-clear').onclick = () => send('clear_downloads');
  $('btn-downloads-settings').onclick = () => openSettings('downloads');

  /** Some downloads wait for a yes: a second copy, or one sent without encryption. */
  function askDownload() {
    const d = S.downloads.find((x) => x.state === 'asking');
    if (!d) { closePop('download'); return; }
    setText($('download-name'), d.filename);
    setText($('download-note'), d.note);
    $('download-yes').onclick = control(d, 'accept');
    $('download-no').onclick = control(d, 'cancel');
    showPop('download');
  }

  function downloadFinished({ id, filename, ok }) {
    if (ok) toast(`${filename} is ready`, 'Open', () => send('control_download', { id, action: 'open' }));
    else toast(`${filename} could not be downloaded`, 'Details', () => { if (S.panel !== 'downloads') togglePanel('downloads'); });
  }

