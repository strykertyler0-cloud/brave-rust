  // ---------------------------------------------------------------- history

  const HISTORY_VIEW_KEY = 'brave_rust_history_view';
  const HISTORY_STEP = 150;
  const HISTORY_RANGES = [
    ['', 'i-history', 'All history'], ['today', 'i-sun', 'Today'], ['yesterday', 'i-sleep', 'Yesterday'],
    ['week', 'i-calendar', 'Last 7 days'], ['month', 'i-calendar', 'Last 30 days'], ['older', 'i-archive', 'Older'],
  ];

  PAGES.history = () => {
    let entries = [];
    let asked = null;
    let isComplete = false;
    let view = load(HISTORY_VIEW_KEY, 'time');
    /** IDs of the selected visits, and the one that a range starts from. */
    const chosen = new Set();
    let anchor = null;
    let shownRange = null;
    /** The rows on screen by ID, and the list that takes more rows of the last day. */
    const rows = new Map();
    let last = { day: '', list: null };

    const list = $('history-list');
    $('history-ranges').append(...HISTORY_RANGES.map(([range, icon, label]) => h('button', {
      type: 'button', 'data-range': range, onclick: () => send('navigate', { input: `brave://history${range && `/${range}`}` }),
    }, svg(icon), h('span', null, label))));
    $('history-delete-data').onclick = () => openSettings('data');

    /** Start and end of a range, as seconds since 1970. */
    function limits(range) {
      const day = (back) => { const d = new Date(); return new Date(d.getFullYear(), d.getMonth(), d.getDate() - back).getTime() / 1000; };
      switch (range) {
        case 'today': return { since: day(0) };
        case 'yesterday': return { since: day(1), until: day(0) };
        case 'week': return { since: day(6) };
        case 'month': return { since: day(29) };
        case 'older': return { until: day(29) };
        default: return {};
      }
    }

    function ask(more = false) {
      const end = more && entries.at(-1);
      asked = { text: $('history-filter').value.trim(), since: null, until: null, ...limits(sectionOf('history')), before: end ? [end.last_visited_at, end.id] : null, limit: HISTORY_STEP };
      send('list_history', { query: asked });
    }
    const isSame = (a, b) => ['text', 'since', 'until', 'before'].every((k) => String(a?.[k] ?? '') === String(b?.[k] ?? ''));

    function receive({ query, entries: found }) {
      if (!isSame(query, asked)) return;
      const more = !!query.before;
      asked = null;
      isComplete = found.length < HISTORY_STEP;
      if (more) entries.push(...found); else entries = found;
      const keep = new Set(entries.map((e) => e.id));
      for (const id of chosen) if (!keep.has(id)) chosen.delete(id);
      draw(more && view === 'time' ? found : null);
    }

    const clock = new Intl.DateTimeFormat([], { hour: '2-digit', minute: '2-digit' });
    function row(e) {
      const box = h('input', { type: 'checkbox', 'aria-label': `Select ${e.title}`, onclick: (ev) => { ev.stopPropagation(); choose(e.id, box.checked, ev.shiftKey); } });
      box.checked = chosen.has(e.id);
      const date = new Date(e.last_visited_at * 1000);
      const li = h('li', { class: 'visit', oncontextmenu: (ev) => { ev.preventDefault(); actions(e, ev.clientX, ev.clientY); } },
        !S.isPrivate && box,
        h('time', { datetime: date.toISOString(), title: date.toLocaleString() }, clock.format(date)),
        h('button', { class: 'entry', type: 'button', title: `${e.title}\n${e.url}`, ...linkEvents(e.url) },
          siteIcon(e.url), h('span', { class: 'text' }, h('span', null, e.title), h('small', null, shortUrl(e.url)))),
        iconButton('i-more', 'Actions', (ev) => { const r = ev.currentTarget.getBoundingClientRect(); actions(e, r.right - 250, r.bottom + 4); }));
      li.classList.toggle('chosen', box.checked);
      rows.set(e.id, { li, box });
      return li;
    }
    function actions(e, x, y) {
      const site = hostOf(e.url);
      menuAt([
        ['i-window', 'Open in a new tab', () => send('new_tab', { url: e.url, background: true })],
        ['i-copy', 'Copy address', () => { copyText(e.url); toast('Address copied'); }],
        ['i-search', `More from ${site}`, () => search(`site:${site}`)],
        !S.isPrivate && '-',
        !S.isPrivate && ['i-trash', 'Delete from history', () => remove([e.id])],
      ], x, y);
    }

    /** All pages of a site on one day, folded away. */
    function siteGroup(site, list) {
      const inner = h('ul', { class: 'rows' });
      const group = h('details', { class: 'site-group' },
        h('summary', null, siteIcon(list[0].url), h('b', null, site), h('small', null, plural(list.length, 'page', 'pages')), svg('i-next')), inner);
      group.addEventListener('toggle', () => { if (group.open && !inner.children.length) inner.append(...list.map(row)); });
      if (list.length === 1 || $('history-filter').value) { group.open = true; inner.append(...list.map(row)); }
      return group;
    }

    /** Draw everything again, or only add what came last. */
    function draw(added) {
      if (!added) { list.replaceChildren(); rows.clear(); last = { day: '', list: null }; }
      const days = new Map();
      for (const e of added || entries) {
        const day = dayLabel(new Date(e.last_visited_at * 1000));
        if (!days.has(day)) days.set(day, []);
        days.get(day).push(e);
      }
      for (const [day, found] of days) {
        if (day !== last.day) {
          last = { day, list: h(view === 'site' ? 'div' : 'ul', { class: 'rows' }) };
          const box = h('input', { type: 'checkbox', 'aria-label': `Select everything from ${day}`, onclick: () => chooseDay(day, box.checked) });
          list.append(h('section', { class: 'day-card' }, h('h2', null, !S.isPrivate && box, day), h('div', { class: 'card' }, last.list)));
        }
        if (view === 'site') {
          const sites = new Map();
          for (const e of found) {
            const site = hostOf(e.url) || e.url;
            if (!sites.has(site)) sites.set(site, []);
            sites.get(site).push(e);
          }
          last.list.append(...[...sites].map(([site, pages]) => siteGroup(site, pages)));
        } else last.list.append(...found.map(row));
      }
      const filter = $('history-filter').value.trim();
      $('history-empty').hidden = entries.length > 0;
      emptyNote($('history-empty'), 'i-history', filter ? 'Nothing in your history matches that.' : sectionOf('history') ? 'You visited nothing in this time.' : 'Pages you visit show up here.');
      showChosen();
      // A short list may leave the mark in sight, and then nothing scrolls it there.
      watcher.unobserve($('history-more'));
      watcher.observe($('history-more'));
    }
    const watcher = new IntersectionObserver(([mark]) => {
      if (mark.isIntersecting && !isComplete && !asked && entries.length) ask(true);
    }, { root: $('history-body'), rootMargin: '600px' });

    // Selecting
    function choose(id, on, range) {
      const from = range ? entries.findIndex((e) => e.id === anchor) : -1;
      const to = entries.findIndex((e) => e.id === id);
      const ids = from < 0 ? [id] : entries.slice(Math.min(from, to), Math.max(from, to) + 1).map((e) => e.id);
      for (const each of ids) if (on) chosen.add(each); else chosen.delete(each);
      anchor = id;
      showChosen();
    }
    function chooseDay(day, on) {
      for (const e of entries) if (dayLabel(new Date(e.last_visited_at * 1000)) === day) { if (on) chosen.add(e.id); else chosen.delete(e.id); }
      showChosen();
    }
    function showChosen() {
      for (const [id, { li, box }] of rows) {
        box.checked = chosen.has(id);
        li.classList.toggle('chosen', box.checked);
      }
      list.classList.toggle('choosing', chosen.size > 0);
      if (!chosen.size) for (const box of all('h2 input', list)) box.checked = false;
      $('history-chosen').hidden = !chosen.size;
      $('history-tools').hidden = chosen.size > 0;
      setText($('history-count'), `${number(chosen.size)} selected`);
      $('history-open').hidden = chosen.size > 20;
    }
    const unselect = () => { chosen.clear(); anchor = null; showChosen(); };
    function remove(ids) {
      const gone = new Set(ids);
      entries = entries.filter((e) => !gone.has(e.id));
      for (const id of ids) chosen.delete(id);
      const top = $('history-body').scrollTop;
      draw();
      $('history-body').scrollTop = top;
      for (let i = 0; i < ids.length; i += 500) send('delete_visits', { ids: ids.slice(i, i + 500) });
      toast(ids.length === 1 ? 'Deleted from history' : `${number(ids.length)} entries deleted from history`);
    }
    $('history-unselect').onclick = unselect;
    $('history-remove').onclick = () => remove([...chosen]);
    $('history-open').onclick = () => {
      for (const e of entries.filter((x) => chosen.has(x.id))) send('new_tab', { url: e.url, background: true });
      unselect();
    };
    $('history').addEventListener('keydown', (e) => {
      if (e.target.matches('input[type="search"]') && e.key !== 'Escape') return;
      if (e.key === 'Escape' && chosen.size) { e.preventDefault(); unselect(); }
      else if (e.key === 'Delete' && chosen.size) { e.preventDefault(); remove([...chosen]); }
      else if (e.key === 'a' && e.ctrlKey && !S.isPrivate) { e.preventDefault(); for (const x of entries) chosen.add(x.id); showChosen(); }
    });

    // Searching and arranging
    let timer = 0;
    function search(text) {
      $('history-filter').value = text;
      $('history-filter').focus();
      unselect();
      ask();
    }
    $('history-filter').addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(() => { unselect(); ask(); }, 90); });
    function showView() { for (const b of $('history-view').children) b.setAttribute('aria-checked', b.dataset.value === view); }
    $('history-view').onclick = (e) => {
      const btn = e.target.closest('[data-value]');
      if (!btn || btn.dataset.value === view) return;
      view = btn.dataset.value;
      store(HISTORY_VIEW_KEY, view);
      showView();
      draw();
    };
    showView();

    function render() {
      const range = sectionOf('history');
      if (range === shownRange) return;
      shownRange = range;
      for (const b of $('history-ranges').children) {
        if (b.dataset.range === range) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
      }
      $('history-body').scrollTop = 0;
      unselect();
      ask();
    }
    return {
      opened() {
        shownRange = null;
        $('history-private').hidden = !S.isPrivate;
        $('history-delete-data').hidden = S.isPrivate;
        if (S.activeId === shownPages().get('history')?.id) $('history-filter').focus({ preventScroll: true });
      },
      closed() {
        $('history-filter').value = '';
        entries = [];
        unselect();
        list.replaceChildren();
        rows.clear();
      },
      render,
      receive,
      /** Something changed elsewhere. Whoever is reading further down is left alone. */
      changed() { if (!chosen.size && $('history-body').scrollTop < 150 && !asked) ask(); },
    };
  };

