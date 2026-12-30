  // ---------------------------------------------------------------- side panel

  const PANELS = { tabs: 'Tabs', bookmarks: 'Bookmarks' };
  const togglePanel = (panel) => send('toggle_side_panel', { panel });
  for (const btn of all('.foot [data-panel]')) btn.onclick = () => togglePanel(btn.dataset.panel);
  for (const btn of all('.foot [data-page]')) btn.onclick = () => openBuiltin(btn.dataset.page);
  $('btn-panel-close').onclick = () => { if (S.panel !== 'none') togglePanel(S.panel); };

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
    // Newest first, and the bar above the folders that came from elsewhere.
    const folders = new Map([['Bookmarks Bar', []]]);
    for (const b of list) folders.has(b.folder) ? folders.get(b.folder).push(b) : folders.set(b.folder, [b]);
    $('bookmarks-list').replaceChildren(...[...folders].filter(([, items]) => items.length).flatMap(([name, items]) => [
      folders.size > 1 && h('h3', null, name),
      h('ul', { class: 'rows' }, ...items.map((b) => h('li', null,
        entry(b.url, b.title, shortUrl(b.url)),
        !S.isPrivate && removeButton('Remove bookmark', () => send('remove_bookmark', { id: b.id }))))),
    ]).filter(Boolean));
    $('bookmarks-empty').hidden = list.length > 0;
    emptyNote($('bookmarks-empty'), 'i-star', S.bookmarks.length ? 'No bookmark matches that.' : `Press ${keyOf('bookmark') || 'the star'} on a page to bookmark it.`);
  }
  $('btn-import-bookmarks').onclick = () => openBuiltin('welcome', 'bookmarks');
  $('bookmarks-filter').addEventListener('input', renderBookmarks);

  $('bookmarks-bar-all').onclick = () => togglePanel('bookmarks');
  function renderBookmarksBar() {
    // Oldest first, so a new bookmark does not move the ones you are used to.
    $('bookmarks-bar-empty').hidden = S.bookmarks.length > 0;
    $('bookmarks-bar-list').replaceChildren(...S.bookmarks.slice().reverse().slice(0, 40).map((b) => h('button', { type: 'button', title: b.url, ...linkEvents(b.url) }, siteIcon(b.url), h('span', null, b.title))));
  }

  /** For the middle of a sentence: `5 minutes ago`, `today at 14:05`. */
  function whenShort(seconds) {
    const date = new Date(seconds * 1000);
    const minutes = Math.floor((Date.now() - date) / 6e4);
    if (minutes < 1) return 'just now';
    if (minutes < 60) return `${plural(minutes, 'minute', 'minutes')} ago`;
    const day = dayLabel(date);
    const time = date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    return `${['Today', 'Yesterday'].includes(day) ? day.toLowerCase() : `on ${day}`} at ${time}`;
  }

  function dayLabel(date) {
    const start = (d) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    const days = Math.round((start(new Date()) - start(date)) / 864e5);
    if (days <= 0) return 'Today';
    if (days === 1) return 'Yesterday';
    return date.toLocaleDateString(undefined, { weekday: days < 7 ? 'long' : undefined, day: 'numeric', month: 'long', year: days > 300 ? 'numeric' : undefined });
  }

