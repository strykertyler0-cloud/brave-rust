  // ---------------------------------------------------------------- tabs

  const selectTab = (id) => send('select_tab', { tab_id: id });
  const groupById = (id) => S.groups.find((g) => g.id === id);
  function toggleGroup(id) {
    const group = groupById(id);
    if (group) send('update_group', { group: { ...group, collapsed: !group.collapsed } });
  }

  /** Follow a press until it ends; `begin` runs once it has become a drag. From then on
      the whole page holds the pointer: a tab would lose it by changing places. */
  function trackDrag(e, { begin, move, end }) {
    const start = { x: e.clientX, y: e.clientY };
    let moved = false;
    const onMove = (ev) => {
      if (!moved && Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
      if (!moved) { moved = true; root.setPointerCapture(e.pointerId); begin(); }
      move(ev);
    };
    const onEnd = (ev) => {
      root.removeEventListener('pointermove', onMove);
      root.removeEventListener('pointerup', onEnd);
      root.removeEventListener('pointercancel', onEnd);
      end(ev, moved);
    };
    root.addEventListener('pointermove', onMove);
    root.addEventListener('pointerup', onEnd);
    root.addEventListener('pointercancel', onEnd);
  }

  // ---------------------------------------------------------------- tab menus

  function tabMenu(id, x, y) {
    const tab = tabById(id);
    if (!tab) return;
    const at = S.tabs.indexOf(tab);
    const args = { tab_id: id };
    const others = S.tabs.some((t) => t.id !== id && !t.is_pinned && !t.is_locked);
    const later = S.tabs.some((t, i) => i > at && !t.is_pinned && !t.is_locked);
    const vertical = root.dataset.layout === 'vertical';
    const split = splitNow();
    const inSplit = shownIds().includes(id) && !!split;
    const dot = (color) => h('i', { class: 'dot', 'data-color': color });
    menuAt([
      ['i-pin', tab.is_pinned ? 'Unpin' : 'Pin', () => send('toggle_pin_tab', args)],
      ['i-lock', tab.is_locked ? 'Unlock' : 'Lock', () => send('toggle_lock_tab', args)],
      [tab.is_muted ? 'i-sound' : 'i-muted', tab.is_muted ? 'Unmute' : 'Mute', () => send('toggle_mute_tab', args), keyOf('mute_tab')],
      ['i-plus', 'Duplicate', () => send('duplicate_tab', args)],
      ['i-copy', 'Copy address', () => { copyText(tab.url); toast('Address copied'); }, '', isBuiltin(tab.url)],
      '-',
      ...S.groups.filter((g) => g.id !== tab.group).slice(0, 6).map((g) => [dot(g.color), `Add to ${g.name || 'unnamed group'}`, () => send('set_tab_group', { tab_id: id, group_id: g.id })]),
      ['i-group', 'Add to new group', () => newGroup([id])],
      tab.group != null && ['i-close', 'Remove from group', () => send('set_tab_group', { tab_id: id })],
      '-',
      inSplit
        ? ['i-split', 'Close split view', () => send('unsplit')]
        : ['i-split', id === S.activeId ? 'Split view with a new tab' : 'Show beside the current tab', () => send('split_with', id === S.activeId ? {} : args), id === S.activeId ? keyOf('split_view') : ''],
      ['i-window', 'Move to new window', () => send('move_tab_to_new_window', args), '', S.tabs.length < 2],
      ['i-sleep', 'Put to sleep', () => send('sleep_tab', args), '', shownIds().includes(id) || isBuiltin(tab.url) || tab.sleep_state === 'unloaded'],
      ['i-sun', (S.settings.awake_sites || []).includes(hostOf(tab.url)) ? 'Let this site sleep' : 'Never let this site sleep', () => toggleAwake(tab.url), '', !isWeb(tab.url)],
      '-',
      ['i-close', 'Close', () => send('close_tab', args), keyOf('close_tab'), tab.is_locked],
      ['i-close', 'Close other tabs', () => send('close_other_tabs', args), '', !others],
      ['i-close', vertical ? 'Close tabs below' : 'Close tabs to the right', () => send('close_tabs_after', args), '', !later],
      ['i-undo', 'Reopen closed tab', () => send('reopen_closed_tab'), keyOf('reopen_tab')],
    ], x, y);
  }

  /** Group tabs, then open the group's menu so it can be named right away. */
  function newGroup(ids) {
    const used = new Set(S.groups.map((g) => g.color));
    const color = Object.keys(COLORS).find((c) => !used.has(c)) || 'iris';
    nameGroupOf = ids[0];
    send('create_group', { tab_ids: ids, color });
  }
  let nameGroupOf = null;
  function nameNewGroup() {
    const group = nameGroupOf != null && tabById(nameGroupOf)?.group;
    const chip = S.bar.places[`group-${group}`];
    if (!chip) return;
    nameGroupOf = null;
    groupMenu(group, chip[0], chip[1] + chip[3] + 4);
  }

  let menuGroup = null;
  function groupMenu(id, x, y) {
    const group = groupById(id);
    if (!group) return;
    menuGroup = id;
    const change = (patch) => { const g = groupById(id); if (g) send('update_group', { group: { ...g, ...patch } }); };
    $('group-name').value = group.name;
    $('group-name').oninput = (e) => change({ name: e.target.value });
    colorPicker($('group-colors'), group.color, (color) => change({ color }));
    setText($('group-fold'), group.collapsed ? 'Unfold' : 'Fold');
    openPop('group');
    putAt(pops.group, x, y);
    $('group-name').focus();
    $('group-name').select();
  }
  const groupAction = (id, action) => { $(id).onclick = () => { closePop('group'); action(menuGroup); }; };
  groupAction('group-fold', toggleGroup);
  groupAction('group-ungroup', (id) => send('ungroup', { group_id: id }));
  groupAction('group-close', (id) => send('close_group', { group_id: id }));
  $('group-name').addEventListener('keydown', (e) => { if (e.key === 'Enter') closePop('group'); });

  // ---------------------------------------------------------------- split view

  const builtinTab = () => shownIds().map(tabById).find((t) => t && isBuiltin(t.url));

  /** Place what the UI itself draws in the page area: a built-in page, the divider
      and the ring around the side in use. */
  function renderPanes() {
    const split = splitNow();
    const builtin = builtinTab();
    for (const el of all('.page')) {
      const r = split && builtin && !el.hidden ? pageRect(builtin.id) : null;
      el.style.left = r ? `${r.left}px` : '';
      el.style.right = r ? `${innerWidth - r.right}px` : '';
    }
    $('split-divider').hidden = !split || S.fullscreen;
    $('split-ring').hidden = !split || S.fullscreen;
    if (!split) return;
    const whole = contentRect();
    const left = pageRect(split.left);
    const right = pageRect(split.right);
    Object.assign($('split-divider').style, { left: `${left.right}px`, width: `${right.left - left.right}px`, top: `${whole.top}px`, height: `${whole.height}px` });
    const now = pageRect();
    Object.assign($('split-ring').style, { left: `${now.left}px`, width: `${now.width}px`, top: `${now.top}px`, height: `${now.height}px` });
  }

  $('split-divider').onpointerdown = (e) => {
    if (e.button !== 0) return;
    let frame = 0;
    let ratio = 0;
    trackDrag(e, {
      begin: () => {},
      move: (ev) => {
        const whole = contentRect();
        ratio = Math.round(clamp((ev.clientX - whole.left) / whole.width, 0.2, 0.8) * 1000);
        if (Math.abs(ratio - 500) < 12) ratio = 500;
        frame ||= requestAnimationFrame(() => { frame = 0; send('set_split_ratio', { ratio }); });
      },
      end: () => {},
    });
  };
  $('split-divider').ondblclick = () => send('set_split_ratio', { ratio: 500 });
  const splitMenu = (x, y) => menuAt([
    ['i-swap', 'Swap sides', () => send('swap_split')],
    ['i-split', 'Same width', () => send('set_split_ratio', { ratio: 500 })],
    ['i-close', 'Close split view', () => send('unsplit'), keyOf('split_view')],
  ], x, y, 'split');

  // A press in a built-in page beside a website turns to that side first.
  function watchPresses(el) {
    el.addEventListener('pointerdown', () => {
      const tab = builtinTab();
      if (tab && tab.id !== S.activeId) selectTab(tab.id);
    }, true);
  }
  for (const el of all('.page')) watchPresses(el);

  // ---------------------------------------------------------------- tabs panel

  let resourceTimer = 0;

  /** Measure only while somebody looks. */
  function watchResources() {
    const watching = S.panel === 'tabs' || !pops.performance.hidden || (shownPages().has('settings') && made.settings?.showsCosts());
    if (watching === !!resourceTimer) return;
    clearInterval(resourceTimer);
    resourceTimer = 0;
    if (!watching) return;
    const ask = () => { if (!document.hidden) send('list_tab_resources'); };
    ask();
    resourceTimer = setInterval(ask, 2500);
  }

  function costOf(id) {
    const r = S.resources.tabs.find((x) => x.tab_id === id);
    if (!r) return '';
    const cpu = r.cpu_percent >= 1 ? `, ${Math.round(r.cpu_percent)}% CPU` : '';
    return `${megabytes(r.memory_mb)}${cpu}${r.shared_with ? ' shared' : ''}`;
  }

  function duplicateCount() {
    const seen = new Set();
    let n = 0;
    for (const t of S.tabs) {
      if (!isWeb(t.url)) continue;
      const key = t.url.replace(/#.*$/, '').replace(/\/$/, '');
      if (seen.has(key)) n++;
      seen.add(key);
    }
    return n;
  }

  function renderTabsPanel() {
    if (S.panel !== 'tabs') return;
    const matches = wordsIn($('tabs-filter'));
    const open = S.tabs.filter((t) => matches(`${t.title} ${t.url} ${groupById(t.group)?.name || ''}`));
    $('tabs-list').replaceChildren(...open.map((t) => {
      const group = groupById(t.group);
      const sub = [group && (group.name || 'Group'), t.sleep_state === 'active' ? costOf(t.id) : 'Asleep'].filter(Boolean).join(' · ') || (isBuiltin(t.url) ? 'Built in' : hostOf(t.url));
      return h('li', { 'data-color': group?.color, 'aria-current': t.id === S.activeId ? 'true' : null },
        h('button', { class: 'entry', type: 'button', title: t.title, onclick: () => selectTab(t.id), oncontextmenu: (e) => tabMenu(t.id, e.clientX, e.clientY) },
          tabIcon(t), h('span', { class: 'text' }, h('span', null, t.title), h('small', null, sub))),
        t.is_locked ? h('span', { class: 'mark', title: 'Locked' }, svg('i-lock')) : removeButton('Close tab', () => send('close_tab', { tab_id: t.id })));
    }));
    $('tabs-none').hidden = open.length > 0;
    const twice = duplicateCount();
    $('tabs-duplicates').hidden = !twice;
    setText($('tabs-duplicates-label'), twice === 1 ? '1 page is open twice' : `${twice} tabs repeat a page that is already open`);

    const closed = S.closed.filter((c) => matches(`${c.title} ${c.url}`)).slice(0, 12);
    $('closed-block').hidden = !closed.length;
    $('closed-list').replaceChildren(...closed.map((c) => h('li', null,
      h('button', { class: 'entry', type: 'button', title: c.url, onclick: () => send('reopen_closed', { index: c.index }) },
        siteIcon(c.url, c.favicon), h('span', { class: 'text' }, h('span', null, c.title), h('small', null, shortUrl(c.url)))))));

    $('sessions-block').hidden = S.isPrivate;
    $('sessions-list').replaceChildren(...S.sessions.filter((s) => matches(s.name)).map((s) => {
      const what = `${plural(s.tabs, 'tab', 'tabs')}${s.windows > 1 ? ` in ${s.windows} windows` : ''}, ${new Date(s.created_at * 1000).toLocaleDateString()}`;
      return h('li', null,
        h('button', { class: 'entry', type: 'button', title: 'Open these tabs', onclick: () => send('open_saved_session', { id: s.id }) },
          h('span', { class: 'icon' }, svg('i-layers')), h('span', { class: 'text' }, h('span', null, s.name), h('small', null, what))),
        removeButton('Delete session', () => send('delete_saved_session', { id: s.id })));
    }));
    renderOtherResources();
  }

  function renderOtherResources() {
    const rows = S.resources.other.map((p) => h('div', null, h('dt', null, p.kind), h('dd', null, `${megabytes(p.memory_mb)}${p.cpu_percent >= 1 ? `, ${Math.round(p.cpu_percent)}% CPU` : ''}`)));
    $('resources-list').replaceChildren(...rows);
    $('resources-block').hidden = !rows.length;
  }
  $('tabs-filter').addEventListener('input', renderTabsPanel);
  $('tabs-filter').addEventListener('keydown', (e) => {
    if (e.key === 'Enter') $('tabs-list').querySelector('button')?.click();
    if (e.key === 'ArrowDown') { e.preventDefault(); $('tabs-list').querySelector('button')?.focus(); }
    if (e.key === 'Escape') { e.preventDefault(); if (e.target.value) { e.target.value = ''; renderTabsPanel(); } else togglePanel('tabs'); }
  });
  $('btn-duplicates').onclick = () => send('close_duplicate_tabs');
  $('session-form').onsubmit = (e) => {
    e.preventDefault();
    send('save_session', { name: $('session-name').value });
    $('session-name').value = '';
  };

