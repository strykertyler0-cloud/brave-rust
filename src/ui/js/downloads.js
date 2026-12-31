  // ---------------------------------------------------------------- downloads

  const CATEGORIES = {
    documents: ['i-file', 'Documents'], images: ['i-image', 'Pictures'], video: ['i-video', 'Videos'], audio: ['i-music', 'Music'],
    archives: ['i-archive', 'Archives'], programs: ['i-window', 'Programs'], other: ['i-file', 'Other'],
  };
  const OPEN_STATES = ['asking', 'queued', 'in_progress', 'paused'];
  const isOpenDownload = (d) => OPEN_STATES.includes(d.state);
  const SPEED_SAMPLES = 60;
  /** The last speeds of the downloads that run, for the curve on the page. */
  const speeds = new Map();

  function timeLeft(seconds) {
    if (seconds < 60) return `${Math.max(1, Math.round(seconds))} s left`;
    if (seconds < 3600) return `${Math.round(seconds / 60)} min left`;
    return `${(seconds / 3600).toFixed(1)} h left`;
  }
  const downloadSize = (d) => (d.total_bytes ? `${bytes(d.received_bytes)} of ${bytes(d.total_bytes)}` : bytes(d.received_bytes));

  function downloadStatus(d) {
    const from = hostOf(d.url);
    switch (d.state) {
      case 'asking': return d.note;
      case 'queued': return d.note || 'Waiting for other downloads';
      case 'in_progress': return [downloadSize(d), d.bytes_per_second && `${bytes(d.bytes_per_second)}/s`, d.seconds_left != null && timeLeft(d.seconds_left)].filter(Boolean).join(' · ');
      case 'paused': return [`Paused at ${downloadSize(d)}`, d.note].filter(Boolean).join(' · ');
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
      case 'queued': return [button('i-play', 'Start now', 'start_now'), button('i-close', 'Cancel', 'cancel')];
      case 'in_progress': return [button('i-pause', 'Pause', 'pause'), button('i-close', 'Cancel', 'cancel')];
      case 'paused': return [button('i-play', 'Resume', 'resume'), button('i-close', 'Cancel', 'cancel')];
      case 'completed': return d.exists ? [button('i-folder', 'Show in folder', 'show')] : [button('i-reload', 'Download again', 'retry')];
      default: return [button('i-reload', 'Try again', 'retry')];
    }
  }
  function downloadMenu(d, x, y) {
    const isDone = d.state === 'completed' && d.exists;
    // Dialogs need the page behind them.
    const isOnPage = shownPages().has('downloads');
    menuAt([
      isDone && ['i-window', 'Open', control(d, 'open')],
      isDone && ['i-folder', 'Show in folder', control(d, 'show')],
      isOpenDownload(d) && ['i-check', d.open_when_done ? 'Do not open when it is done' : 'Open when it is done', control(d, 'open_when_done')],
      !isOpenDownload(d) && ['i-reload', 'Download again', control(d, 'retry')],
      isDone && isOnPage && ['i-edit', 'Rename', () => renameDownload(d)],
      isDone && isOnPage && ['i-shield', 'Check the file', () => checkDownload(d)],
      isWeb(d.url) && ['i-copy', 'Copy download address', () => { copyText(d.url); toast('Address copied'); }],
      '-',
      isOpenDownload(d) && ['i-close', 'Cancel', control(d, 'cancel')],
      isDone && ['i-trash', 'Delete the file', control(d, 'delete_file')],
      !isOpenDownload(d) && ['i-close', 'Remove from list', control(d, 'remove')],
    ], x, y);
  }

  function renameDownload(d) {
    const field = $('rename-name');
    field.value = d.filename;
    $('rename-form').onsubmit = () => { if (field.value.trim() && field.value !== d.filename) send('rename_download', { id: d.id, name: field.value }); };
    $('rename-cancel').onclick = () => $('rename-dialog').close();
    showDialog($('rename-dialog'), field);
    const dot = d.filename.lastIndexOf('.');
    field.setSelectionRange(0, dot > 0 ? dot : d.filename.length);
  }

  /** Compare a file with the checksum its website shows. */
  let hashed = { id: 0, sha256: '' };
  function checkDownload(d) {
    hashed = { id: d.id, sha256: '' };
    setText($('check-name'), d.filename);
    setText($('check-hash'), 'Reading the file…');
    $('check-copy').disabled = true;
    $('check-given').value = '';
    compareHash();
    $('check-given').oninput = compareHash;
    $('check-copy').onclick = () => { copyText(hashed.sha256); toast('Checksum copied'); };
    send('hash_download', { id: d.id });
    showDialog($('check-dialog'), $('check-given'));
  }
  function downloadHashed({ id, sha256 }) {
    if (id !== hashed.id) return;
    hashed.sha256 = sha256 || '';
    setText($('check-hash'), sha256 || 'The file cannot be read.');
    $('check-copy').disabled = !sha256;
    compareHash();
  }
  function compareHash() {
    const given = $('check-given').value.replace(/^sha-?256[:=\s]*/i, '').trim().split(/\s/)[0].toLowerCase();
    const isReady = given && hashed.sha256;
    const isSame = given === hashed.sha256;
    $('check-result').dataset.state = isReady ? (isSame ? 'same' : 'other') : '';
    setText($('check-result'), !isReady ? '' : isSame ? 'They match. This is the file the website means.'
      : given.length === 64 ? 'They differ. Do not open this file.' : 'That is not a whole SHA-256 checksum yet.');
  }

  /** Rows are kept and updated, so that a button stays put while numbers change. */
  function downloadRows(isLarge) {
    const nodes = new Map();
    function row(d) {
      let node = nodes.get(d.id);
      if (!node) {
        const name = h('span');
        const status = h('small', { class: 'wrap' });
        const progress = h('i');
        const bar = h('div', { class: 'bar' }, progress);
        const icon = h('span', { class: 'icon' });
        const actions = h('span', { class: 'actions' });
        const curve = isLarge ? speedCurve() : null;
        const share = isLarge ? h('b', { class: 'share', 'aria-hidden': 'true' }) : null;
        const main = h('button', { class: 'entry', type: 'button' }, icon, h('span', { class: 'text' }, name, bar, status));
        const el = h('li', { class: `download${isLarge ? ' large' : ''}` }, curve?.el, main, share, actions);
        node = { el, main, name, status, bar, progress, icon, actions, curve, share, key: '' };
        nodes.set(d.id, node);
      }
      node.el.oncontextmenu = (e) => { e.preventDefault(); downloadMenu(d, e.clientX, e.clientY); };
      const key = `${d.state}|${d.exists}|${d.filename}|${d.category}|${d.open_when_done}`;
      if (node.key !== key) {
        node.key = key;
        node.el.dataset.state = d.state;
        setText(node.name, d.filename);
        node.icon.replaceChildren(svg(d.state === 'failed' ? 'i-warning' : (CATEGORIES[d.category] || CATEGORIES.other)[0]));
        node.actions.replaceChildren(...downloadActions(d), iconButton('i-more', 'More', (e) => {
          const r = e.currentTarget.getBoundingClientRect();
          downloadMenu(S.downloads.find((x) => x.id === d.id) || d, r.right - 250, r.bottom + 4);
        }));
        const openable = d.state === 'completed' && d.exists;
        node.main.onclick = openable ? control(d, 'open') : null;
        node.main.title = openable ? `Open ${d.filename}` : d.filename;
        node.el.classList.toggle('gone', d.state === 'cancelled' || (d.state === 'completed' && !d.exists));
      }
      node.bar.hidden = d.state !== 'in_progress' && d.state !== 'paused';
      node.bar.classList.toggle('unknown', !d.total_bytes && d.state === 'in_progress');
      node.progress.style.width = `${d.total_bytes ? Math.min(100, d.received_bytes / d.total_bytes * 100) : 100}%`;
      const parts = isLarge && d.connections > 1 && d.state === 'in_progress' ? `${d.connections} parts at once` : '';
      setText(node.status, [downloadStatus(d), parts, isLarge && d.open_when_done && 'opens when done'].filter(Boolean).join(' · '));
      node.curve?.draw(speeds.get(d.id) || []);
      if (node.share) turnTo(node.share, d.total_bytes && d.state !== 'asking' && d.state !== 'queued' ? `${Math.floor(Math.min(1, d.received_bytes / d.total_bytes) * 100)}%` : '');
      return node.el;
    }
    return {
      row,
      forget: () => { for (const id of nodes.keys()) if (!S.downloads.some((d) => d.id === id)) nodes.delete(id); },
      clear: () => nodes.clear(),
    };
  }

  /** The speed of the last half minute or so, drawn behind a download. */
  function speedCurve() {
    const NS = 'http://www.w3.org/2000/svg';
    const el = document.createElementNS(NS, 'svg');
    const area = document.createElementNS(NS, 'path');
    el.append(area);
    el.setAttribute('class', 'curve');
    el.setAttribute('viewBox', `0 0 ${SPEED_SAMPLES - 1} 100`);
    el.setAttribute('preserveAspectRatio', 'none');
    el.setAttribute('aria-hidden', 'true');
    return {
      el,
      draw(list) {
        const top = Math.max(...list, 1);
        // Few samples fill the whole width too.
        const step = (SPEED_SAMPLES - 1) / Math.max(1, list.length - 1);
        const points = list.map((v, i) => `${(i * step).toFixed(1)} ${(100 - v / top * 82).toFixed(1)}`);
        area.setAttribute('d', points.length > 1 ? `M0 100L${points.join('L')}V100z` : '');
      },
    };
  }

  function takeDownloads(list) {
    S.downloads = list;
    for (const d of list) {
      if (d.state !== 'in_progress') { if (!isOpenDownload(d)) speeds.delete(d.id); continue; }
      const past = speeds.get(d.id) || [];
      past.push(d.bytes_per_second);
      if (past.length > SPEED_SAMPLES) past.shift();
      speeds.set(d.id, past);
    }
    renderDownloads();
  }

  function renderDownloads() {
    const busy = S.downloads.filter((d) => d.state === 'in_progress');
    $('btn-downloads').hidden = !S.downloads.length;
    const known = busy.filter((d) => d.total_bytes > 0);
    const total = known.reduce((n, d) => n + d.total_bytes, 0);
    const done = known.reduce((n, d) => n + d.received_bytes, 0);
    $('downloads-meter').hidden = !busy.length;
    $('downloads-meter').style.transform = `scaleX(${total ? Math.max(0.05, done / total) : 1})`;
    askDownload();
    if (!pops.downloads.hidden) renderRecentDownloads();
    if (shownPages().has('downloads')) made.downloads?.render();
  }

  // The latest ones, below the button in the toolbar
  const recentRows = downloadRows(false);
  function renderRecentDownloads() {
    const open = S.downloads.filter(isOpenDownload);
    const speed = open.reduce((n, d) => n + (d.state === 'in_progress' ? d.bytes_per_second : 0), 0);
    setText($('recent-state'), speed ? `${bytes(speed)}/s` : '');
    const runs = open.some((d) => d.state === 'in_progress');
    $('recent-hold').hidden = !runs && !open.some((d) => d.state === 'paused');
    const hold = $('recent-hold');
    if (hold.title !== (runs ? 'Pause all' : 'Resume all')) {
      hold.title = hold.ariaLabel = runs ? 'Pause all' : 'Resume all';
      hold.replaceChildren(svg(runs ? 'i-pause' : 'i-play'));
    }
    $('recent-hold').onclick = () => send('control_all_downloads', { action: runs ? 'pause' : 'resume' });
    $('recent-empty').hidden = S.downloads.length > 0;
    const recent = [...open, ...S.downloads.filter((d) => !isOpenDownload(d))].slice(0, Math.max(5, open.length));
    reconcile($('recent-downloads'), recent.map(recentRows.row));
    recentRows.forget();
    place('downloads');
    syncOverlays();
  }
  $('btn-downloads').onclick = () => {
    if (!pops.downloads.hidden) { closePop('downloads'); return; }
    // Files may have been moved since the list was made.
    send('list_downloads');
    openPop('downloads');
    renderRecentDownloads();
  };
  $('recent-folder').onclick = () => { closePop('downloads'); send('open_download_dir'); };
  $('downloads-all').onclick = () => openBuiltin('downloads');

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
    else toast(`${filename} could not be downloaded`, 'Details', () => openBuiltin('downloads'));
  }

  const SORTS = {
    new: ['Newest first', (a, b) => b.added_at - a.added_at],
    size: ['Largest first', (a, b) => b.received_bytes - a.received_bytes],
    name: ['By name', (a, b) => a.filename.localeCompare(b.filename, undefined, { numeric: true })],
  };

  // The page
  PAGES.downloads = () => {
    const large = downloadRows(true);
    const small = downloadRows(false);
    let sort = 'new';
    /** Heading and list of each day. */
    const days = new Map();

    $('downloads-folder').onclick = () => send('open_download_dir');
    $('downloads-settings').onclick = () => openSettings('downloads');
    $('downloads-filter').addEventListener('input', render);
    const showForm = (show) => {
      $('downloads-form').hidden = !show;
      $('downloads-add').setAttribute('aria-expanded', show);
      if (show) $('downloads-address').focus();
    };
    $('downloads-add').onclick = () => showForm($('downloads-form').hidden);
    $('downloads-form').onkeydown = (e) => {
      if (e.key === 'Escape') showForm(false);
      if (e.key === 'Enter' && !e.shiftKey && e.target.matches('textarea')) { e.preventDefault(); $('downloads-form').requestSubmit(); }
    };
    $('downloads-sort').replaceChildren(...Object.entries(SORTS).map(([value, [label]]) => h('option', { value }, label)));
    $('downloads-sort').onchange = () => { sort = $('downloads-sort').value; render(); };
    $('downloads-form').onsubmit = (e) => {
      e.preventDefault();
      const lines = $('downloads-address').value.split(/\s+/).filter(Boolean);
      const urls = [...new Set(lines.map(typedAddress))];
      if (!urls.length || urls.includes(null)) { toast(lines.length > 1 ? 'One of these is not an address' : 'Enter the address of a file'); return; }
      if (urls.length > 20) { toast('No more than 20 at a time'); return; }
      send('download_addresses', { urls });
      $('downloads-form').reset();
      showForm(false);
    };
    $('downloads-actions').onclick = () => {
      const states = S.downloads.map((d) => d.state);
      const r = $('downloads-actions').getBoundingClientRect();
      menuAt([
        ['i-pause', 'Pause all', () => send('control_all_downloads', { action: 'pause' }), '', !states.includes('in_progress')],
        ['i-play', 'Resume all', () => send('control_all_downloads', { action: 'resume' }), '', !states.includes('paused')],
        '-',
        ['i-trash', 'Clear finished downloads', () => send('clear_downloads'), '', S.downloads.every(isOpenDownload)],
      ], r.right - 256, r.bottom + 4);
    };

    function render() {
      const kind = sectionOf('downloads');
      const matches = wordsIn($('downloads-filter'));
      const list = S.downloads.filter((d) => (!kind || d.category === kind) && matches(`${d.filename} ${d.url}`));

      const kinds = ['', ...Object.keys(CATEGORIES).filter((k) => k === kind || S.downloads.some((d) => d.category === k))];
      const count = (k) => S.downloads.filter((d) => !k || d.category === k).length;
      const key = kinds.map((k) => `${k}${count(k)}`).join() + kind;
      if ($('download-kinds').dataset.now !== key) {
        $('download-kinds').dataset.now = key;
        $('download-kinds').replaceChildren(...kinds.map((k) => h('button', {
          type: 'button', 'aria-current': k === kind ? 'page' : null,
          onclick: () => send('navigate', { input: `brave://downloads${k && `/${k}`}` }),
        }, svg(k ? CATEGORIES[k][0] : 'i-download'), h('span', null, k ? CATEGORIES[k][1] : 'All downloads'), h('small', null, count(k) ? number(count(k)) : ''))));
      }

      const open = list.filter(isOpenDownload);
      $('downloads-now').hidden = !open.length;
      reconcile($('downloads-open'), open.map(large.row));
      const speed = open.reduce((n, d) => n + (d.state === 'in_progress' ? d.bytes_per_second : 0), 0);
      setText($('downloads-speed'), speed ? `${bytes(speed)}/s` : '');

      const groups = new Map();
      const over = list.filter((x) => !isOpenDownload(x));
      const there = over.filter((d) => d.state === 'completed' && d.exists);
      $('downloads-sum').hidden = !over.length;
      setText($('downloads-count'), there.length ? `${plural(there.length, 'file', 'files')}, ${bytes(there.reduce((n, d) => n + d.received_bytes, 0))}` : 'No files left on this PC');
      for (const d of over.sort(SORTS[sort][1])) {
        const day = sort === 'new' ? dayLabel(new Date(d.added_at * 1000)) : SORTS[sort][0];
        if (!groups.has(day)) groups.set(day, []);
        groups.get(day).push(d);
      }
      reconcile($('downloads-list'), [...groups].map(([day, found]) => {
        if (!days.has(day)) {
          const rows = h('ul', { class: 'rows' });
          days.set(day, { rows, el: h('section', { class: 'day-card' }, h('h2', null, day), h('div', { class: 'card' }, rows)) });
        }
        reconcile(days.get(day).rows, found.map(small.row));
        return days.get(day).el;
      }));
      large.forget();
      small.forget();
      $('downloads-empty').hidden = list.length > 0;
      emptyNote($('downloads-empty'), 'i-download', S.downloads.length ? 'No download matches that.' : 'Files you download show up here.');
    }
    return {
      opened() { $('downloads-body').scrollTop = 0; send('list_downloads'); },
      closed() { $('downloads-filter').value = ''; showForm(false); large.clear(); small.clear(); days.clear(); $('downloads-list').replaceChildren(); $('downloads-open').replaceChildren(); },
      render,
    };
  };

