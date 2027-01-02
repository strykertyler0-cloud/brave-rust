  // ---------------------------------------------------------------- side panel

  const PANELS = { tabs: 'Tabs', bookmarks: 'Bookmarks' };
  const togglePanel = (panel) => send('toggle_side_panel', { panel });
  $('btn-panel-close').onclick = () => { if (S.panel !== 'none') togglePanel(S.panel); };

  function renderPanel() {
    const open = S.panel !== 'none';
    makeRoom(document.querySelector('.ntp-sections'), () => {
      $('panel').hidden = !open;
      document.body.classList.toggle('panel-open', open);
    });
    for (const view of all('.view')) view.hidden = view.dataset.view !== S.panel;
    renderPanes();
    placeSticky();
    watchResources();
    if (open) setText($('panel-title'), PANELS[S.panel]);
    renderBookmarks();
  }

  // ---------------------------------------------------------------- carrying links

  const within = (r, ev) => ev.clientX >= r.left && ev.clientX < r.right && ev.clientY >= r.top && ev.clientY < r.bottom;

  /** Drag a link, like a bookmark, to a tab, between two of them or onto a page, to open it
      there. The program shows where that is. Within `area` it changes places with the others
      there, if there is a `commit` for that. */
  function carry(e, el, { url, title, area, commit }) {
    if (e.button !== 0 || !isWeb(url)) return;
    let isAway = false;
    let moved = false;
    const tell = (ev, phase) => send('carry_link', { url, title: title || '', x: ev.clientX, y: ev.clientY, phase });
    let quietUntil = 0;
    const home = el.nextSibling;
    const others = () => [...el.parentElement.children].filter((o) => !o.classList.contains('add'));
    const changePlaces = (ev) => {
      if (performance.now() < quietUntil) return;
      const other = others().find((o) => o !== el && within(o.getBoundingClientRect(), ev));
      if (!other) return;
      const [mine, r] = [el.getBoundingClientRect(), other.getBoundingClientRect()];
      const after = !!(el.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING);
      // Past the middle of its neighbor, or a wide one would jump back and forth.
      if (Math.abs(mine.top - r.top) < r.height / 2 && (ev.clientX > r.left + r.width / 2) !== after) return;
      moveTo(after ? other.nextSibling : other);
    };
    const moveTo = (next) => {
      const before = placesOf(others());
      el.parentElement.insertBefore(el, next);
      moved = el.nextSibling !== home;
      quietUntil = performance.now() + 120;
      if (mayMove()) glide(others(), before);
    };
    trackDrag(e, {
      begin: () => {
        el.classList.add('carried');
        // Letting go would count as a click on the link.
        addEventListener('pointerup', () => {
          const swallow = (c) => { c.stopImmediatePropagation(); c.preventDefault(); };
          addEventListener('click', swallow, true);
          setTimeout(() => removeEventListener('click', swallow, true), 0);
        }, { capture: true, once: true });
      },
      move: (ev) => {
        const isHome = commit && within(area.getBoundingClientRect(), ev);
        if (isHome) {
          if (isAway) tell(ev, 'away');
          isAway = false;
          changePlaces(ev);
          return;
        }
        if (moved) moveTo(home);
        isAway = true;
        tell(ev, 'over');
      },
      end: (ev, isDrag) => {
        if (!isDrag) return;
        el.classList.remove('carried');
        const isGivenUp = ev.type === 'pointercancel';
        if (isAway) tell(ev, isGivenUp ? 'away' : 'drop');
        else if (moved && isGivenUp) moveTo(home);
        else if (moved) commit();
      },
    });
  }

  function entry(url, title, sub, icon) {
    const el = h('button', { class: 'entry', type: 'button', title: `${title}\n${url}`, ...linkEvents(url) },
      icon || siteIcon(url), h('span', { class: 'text' }, h('span', null, title), h('small', null, sub)));
    el.addEventListener('pointerdown', (e) => carry(e, el, { url, title }));
    return el;
  }

  /** Only drawn while somebody looks: there can be thousands. */
  function renderBookmarks() {
    if (S.panel !== 'bookmarks') return;
    const matches = wordsIn($('bookmarks-filter'));
    const list = S.bookmarks.filter((b) => matches(`${b.title} ${b.url}`));
    // Newest first, and the bar above the folders that came from elsewhere.
    const folders = new Map([['Bookmarks Bar', []]]);
    for (const b of list) folders.has(b.folder) ? folders.get(b.folder).push(b) : folders.set(b.folder, [b]);
    const parts = [...folders].filter(([, items]) => items.length)
      .flatMap(([name, items]) => [folders.size > 1 && { name }, { name, items }].filter(Boolean));
    renderList($('bookmarks-list'), parts, (p) => `${p.items ? 'list' : 'name'} ${p.name}`, (p) => (p.items ? h('ul', { class: 'rows' }) : h('h3', null, p.name)), { moves: false });
    parts.forEach((p, at) => p.items && renderList($('bookmarks-list').children[at], p.items, bookmarkKey, (b) => h('li', null,
      entry(b.url, b.title, shortUrl(b.url), keptIcon(b.url)),
      !S.isPrivate && removeButton('Remove bookmark', () => send('remove_bookmark', { id: b.id })))));
    $('bookmarks-empty').hidden = list.length > 0;
    emptyNote($('bookmarks-empty'), 'i-star', S.bookmarks.length ? 'No bookmark matches that.' : `Press ${keyOf('bookmark') || 'the star'} on a page to bookmark it.`);
  }
  $('btn-import-bookmarks').onclick = () => openBuiltin('welcome', 'bookmarks');
  $('bookmarks-filter').addEventListener('input', renderBookmarks);

  const bookmarkKey = (b) => `${b.id} ${b.url} ${b.title}`;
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

