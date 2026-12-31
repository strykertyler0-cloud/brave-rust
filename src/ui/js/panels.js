  // ---------------------------------------------------------------- side panel

  const PANELS = { tabs: 'Tabs', bookmarks: 'Bookmarks' };
  const togglePanel = (panel) => send('toggle_side_panel', { panel });
  for (const btn of all('.foot [data-panel]')) btn.onclick = () => togglePanel(btn.dataset.panel);
  for (const btn of all('.foot [data-page]')) btn.onclick = () => openBuiltin(btn.dataset.page);
  $('btn-panel-close').onclick = () => { if (S.panel !== 'none') togglePanel(S.panel); };

  function renderPanel() {
    const open = S.panel !== 'none';
    makeRoom(document.querySelector('.ntp-sections'), () => {
      $('panel').hidden = !open;
      document.body.classList.toggle('panel-open', open);
    });
    for (const btn of all('.foot [data-panel]')) btn.setAttribute('aria-pressed', btn.dataset.panel === S.panel);
    $('btn-tab-search').setAttribute('aria-pressed', S.panel === 'tabs');
    for (const view of all('.view')) view.hidden = view.dataset.view !== S.panel;
    renderPanes();
    placeSticky();
    watchResources();
    if (open) setText($('panel-title'), PANELS[S.panel]);
    renderBookmarks();
  }

  // ---------------------------------------------------------------- carrying links

  const within = (r, ev) => ev.clientX >= r.left && ev.clientX < r.right && ev.clientY >= r.top && ev.clientY < r.bottom;

  /** What a link would do if it were let go here: open between two tabs, in one, or in the
      page below the pointer. */
  function goalAt(ev) {
    if (within($('tabbar').getBoundingClientRect(), ev)) {
      const order = all('.tabs .tab');
      const column = root.dataset.layout === 'vertical';
      const under = order.find((el) => !el.hidden && within(el.getBoundingClientRect(), ev));
      // Between two of them there is a gap.
      const next = !under && order.find((el) => {
        const r = el.getBoundingClientRect();
        return !el.hidden && (column ? r.top > ev.clientY : r.left > ev.clientX);
      });
      if (next) return { index: order.indexOf(next), by: next, after: false };
      if (!under) return { index: order.length, by: order.findLast((el) => !el.hidden), after: true };
      const r = under.getBoundingClientRect();
      const at = column ? (ev.clientY - r.top) / r.height : (ev.clientX - r.left) / r.width;
      if (at > 0.28 && at < 0.72) return { tab: Number(under.dataset.id), into: under };
      return { index: order.indexOf(under) + (at > 0.5 ? 1 : 0), by: under, after: at > 0.5 };
    }
    const id = inPage(ev) && shownIds().find((shown) => within(pageRect(shown), ev));
    return id ? { tab: id } : null;
  }

  function showGoal(goal) {
    for (const el of all('.tab.lands')) el.classList.toggle('lands', el === goal?.into);
    goal?.into?.classList.add('lands');
    const mark = $('landing');
    mark.hidden = !goal?.by;
    if (!goal?.by) return;
    const r = goal.by.getBoundingClientRect();
    const column = root.dataset.layout === 'vertical' && getComputedStyle(goal.by.parentElement).display !== 'grid';
    const [left, top, width, height] = column
      ? [r.left + 6, (goal.after ? r.bottom : r.top) - 1, r.width - 12, 3]
      : [(goal.after ? r.right : r.left) - 1, r.top + 4, 3, r.height - 8];
    Object.assign(mark.style, { left: `${left}px`, top: `${top}px`, width: `${width}px`, height: `${height}px` });
  }

  /** Drag a link, like a bookmark, to where it should open. Within `area` it changes places
      with the others there, if there is a `commit` for that. */
  function carry(e, el, { url, title, area, commit }) {
    if (e.button !== 0 || !isWeb(url)) return;
    let goal = null;
    let moved = false;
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
        drag = 'link';
        el.classList.add('carried');
        pops.carry.replaceChildren(siteIcon(url), h('span', null, title || shortUrl(url)));
        // Letting go would count as a click on the link.
        addEventListener('pointerup', () => {
          const swallow = (c) => { c.stopImmediatePropagation(); c.preventDefault(); };
          addEventListener('click', swallow, true);
          setTimeout(() => removeEventListener('click', swallow, true), 0);
        }, { capture: true, once: true });
      },
      move: (ev) => {
        const isHome = commit && within(area.getBoundingClientRect(), ev);
        goal = isHome ? null : goalAt(ev);
        showGoal(goal);
        if (isHome) { closePop('carry'); changePlaces(ev); return; }
        if (moved) moveTo(home);
        pops.carry.hidden = false;
        putAt(pops.carry, ev.clientX + 12, ev.clientY + 8);
      },
      end: (ev, isDrag) => {
        if (!isDrag) return;
        el.classList.remove('carried');
        closePop('carry');
        showGoal(null);
        drag = null;
        renderTabs();
        if (ev.type === 'pointercancel') { if (moved) moveTo(home); return; }
        if (goal?.tab) send('open_in_tab', { tab_id: goal.tab, url });
        else if (goal) send('new_tab', { url, index: goal.index });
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
  $('bookmarks-bar-all').onclick = () => togglePanel('bookmarks');
  function renderBookmarksBar() {
    // Oldest first, so a new bookmark does not move the ones you are used to.
    $('bookmarks-bar-empty').hidden = S.bookmarks.length > 0;
    renderList($('bookmarks-bar-list'), S.bookmarks.slice().reverse().slice(0, 40), bookmarkKey,
      (b) => {
        const el = h('button', { type: 'button', title: b.url, 'data-id': b.id, ...linkEvents(b.url) }, keptIcon(b.url), h('span', null, b.title));
        el.addEventListener('pointerdown', (e) => carry(e, el, {
          url: b.url,
          title: b.title,
          area: $('bookmarks-bar'),
          commit: S.isPrivate ? null : () => send('move_bookmark', { id: b.id, after: Number(el.previousElementSibling?.dataset.id) || null }),
        }));
        return el;
      }, { enter: [-16, 0] });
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

