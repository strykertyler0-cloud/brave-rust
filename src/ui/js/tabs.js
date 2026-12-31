  // ---------------------------------------------------------------- tab strip

  const nodes = new Map();
  const chips = new Map();
  let drag = null;

  /** Resting on a sleeping tab wakes it, so that it is there when it is chosen. */
  let reachTimer = 0;
  function tabNode(id) {
    const title = h('span', { class: 'title' });
    const sound = h('button', { class: 'sound', type: 'button', tabindex: '-1' });
    const close = h('button', { class: 'close', type: 'button', tabindex: '-1' });
    const el = h('div', { class: 'tab', role: 'tab', tabindex: '0' }, h('span', { class: 'icon' }), title, sound, close, h('i', { class: 'pill' }));
    sound.onclick = (e) => { e.stopPropagation(); send('toggle_mute_tab', { tab_id: id }); };
    close.onclick = (e) => { e.stopPropagation(); send(tabById(id)?.is_locked ? 'toggle_lock_tab' : 'close_tab', { tab_id: id }); };
    el.onauxclick = (e) => { if (e.button === 1) send('close_tab', { tab_id: id }); };
    el.oncontextmenu = (e) => tabMenu(id, e.clientX, e.clientY);
    el.onkeydown = (e) => { if (e.target === el && (e.key === 'Enter' || e.key === ' ')) { e.preventDefault(); selectTab(id); } };
    el.onpointerdown = (e) => startTabDrag(e, id, el);
    el.onpointerenter = () => {
      const tab = tabById(id);
      el.title = S.settings.tab_previews || !tab ? '' : tab.title || shortUrl(tab.url);
      schedulePreview(id);
      clearTimeout(reachTimer);
      if (tab && tab.sleep_state !== 'active' && !drag) reachTimer = setTimeout(() => send('reach_for', { tab_id: id }), 110);
    };
    el.onpointerleave = () => { clearTimeout(reachTimer); hidePreview(); };
    el.dataset.id = id;
    return { el, title, sound, close, key: '', iconKey: '' };
  }

  function groupChip(id) {
    const name = h('span', { class: 'name' });
    const count = h('span', { class: 'count' });
    const el = h('button', { class: 'chip-group', type: 'button', 'data-gid': id }, name, count);
    el.oncontextmenu = (e) => groupMenu(id, e.clientX, e.clientY);
    el.onpointerdown = (e) => startGroupDrag(e, id, el);
    el.onkeydown = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); toggleGroup(id); } };
    return { el, name, count };
  }

  const isChosen = (el) => el.getAttribute('aria-selected') === 'true';

  /** Only a strip that is too short for its tabs cuts them off. One that gets shorter does
      not: they are still on their way. */
  function fitStrip() {
    const list = $('tabs');
    const [first, last] = [[...list.children].find((el) => !el.hidden), [...list.children].findLast((el) => !el.hidden)];
    list.classList.toggle('fits', !last || (root.dataset.layout === 'vertical'
      ? last.offsetTop + last.offsetHeight - first.offsetTop + 2 <= list.clientHeight
      // Without its padding, where the button for a new tab begins.
      : last.offsetLeft + last.offsetWidth - first.offsetLeft <= list.clientWidth - 17));
  }

  /** Keeps the chosen tab in sight, while it grows and in a window that gets smaller. */
  // In the next frame: the strip may change its size by it, which has just been measured.
  const inSight = new ResizeObserver(() => requestAnimationFrame(keepInSight));
  function keepInSight() {
    fitStrip();
    const list = $('tabs');
    const el = [...list.children].find(isChosen);
    if (!el) return;
    // Where it comes to rest, not where it is while it glides there.
    const from = el.offsetParent === list ? { x: 0, y: 0 } : { x: list.offsetLeft, y: list.offsetTop };
    // Tabs at the top leave room for the feet of the chosen one.
    const edge = root.dataset.layout === 'vertical' ? 1 : 9;
    const nearest = (now, room, start, size) => Math.max(Math.min(now, start - edge), start + size + edge - room);
    list.scrollTo(
      nearest(list.scrollLeft, list.clientWidth, el.offsetLeft - from.x, el.offsetWidth),
      nearest(list.scrollTop, list.clientHeight, el.offsetTop - from.y, el.offsetHeight),
    );
  }
  function watchChosen(el) {
    inSight.disconnect();
    inSight.observe($('tabs'));
    inSight.observe(el);
  }

  /** What lies under the chosen tab, wherever it is on its way. */
  const pill = () => all('.tabs .tab').find(isChosen)?.querySelector('.pill');

  /** The strip answers at once; the page follows as soon as the browser has it. */
  function selectTab(id) {
    send('select_tab', { tab_id: id });
    const node = nodes.get(id);
    if (!node || isChosen(node.el)) return;
    const from = pill()?.getBoundingClientRect();
    // Not only the active one: the browser may not have answered the last press yet.
    for (const el of all('.tabs .tab').filter(isChosen)) el.setAttribute('aria-selected', 'false');
    node.el.setAttribute('aria-selected', 'true');
    watchChosen(node.el);
    growFrom(node.el.querySelector('.pill'), from);
  }

  const groupById = (id) => S.groups.find((g) => g.id === id);
  const membersOf = (id) => S.tabs.filter((t) => t.group === id);
  function toggleGroup(id) {
    const group = groupById(id);
    if (group) send('update_group', { group: { ...group, collapsed: !group.collapsed } });
  }

  /** Which tabs are where, as far as it changes the places of others. */
  let placed = '';
  const isFolded = (tab) => tab.id !== S.activeId && !!groupById(tab.group)?.collapsed;
  /** Everything in the strip that can be seen, in order. */
  const strip = () => [...$('tabs-pinned').children, ...$('tabs').children, $('btn-new-tab')].filter((el) => !el.hidden);
  /** Not cut off by a strip that scrolls: one that goes would be drawn beyond its end. */
  function isWhole(r, list) {
    if (list !== $('tabs') || list.classList.contains('fits')) return true;
    const l = list.getBoundingClientRect();
    const edge = root.dataset.layout === 'vertical' ? 0 : 4;
    return r.left >= l.left + edge && r.right <= l.right - edge && r.top >= l.top && r.bottom <= l.bottom;
  }
  const isGrid = (list) => root.dataset.layout === 'vertical' && !isColumn(list);

  function renderTabs() {
    const places = S.tabs.map((t) => [t.id, t.group, t.is_pinned, isFolded(t)]).join();
    const glides = !drag && mayMove() && S.tabs.length <= MOST_GLIDING && places !== placed;
    placed = places;
    const old = glides ? strip() : [];
    const before = placesOf(old);
    // Each one that goes, and what stays before and after it.
    const goes = (el) => (el.dataset.gid ? !S.tabs.some((t) => t.group === Number(el.dataset.gid))
      : !!el.dataset.id && !S.tabs.some((t) => t.id === Number(el.dataset.id) && !isFolded(t)));
    const going = [];
    old.forEach((el, at) => {
      const ghost = goes(el) && isWhole(before.get(el), el.parentElement) && ghostOf(el);
      if (!ghost) return;
      ghost.querySelector('.pill')?.remove(); // It moves on to the next tab.
      going.push([ghost, old.slice(0, at).findLast((other) => !goes(other)), old.slice(at + 1).find((other) => !goes(other)), el.parentElement]);
    });
    const seen = new Set();
    const wasChosen = mayMove() && pill();
    const from = wasChosen && wasChosen.getBoundingClientRect();
    const pinned = [];
    const rest = [];
    const drawn = new Set();
    const shown = new Set(shownIds());
    for (const tab of S.tabs) {
      seen.add(tab.id);
      let node = nodes.get(tab.id);
      if (!node) nodes.set(tab.id, (node = tabNode(tab.id)));
      const group = groupById(tab.group);
      if (group && !drawn.has(group.id)) {
        drawn.add(group.id);
        rest.push(paintChip(group));
      }
      paintTab(node, tab, shown);
      (tab.is_pinned ? pinned : rest).push(node.el);
    }
    if (!drag) {
      reconcile($('tabs-pinned'), pinned);
      reconcile($('tabs'), rest);
    }
    for (const [id, node] of nodes) if (!seen.has(id)) {
      node.el.remove();
      nodes.delete(id);
      shots.delete(id);
      // Nothing says that the pointer has left a tab that is gone.
      if (previewOf === id) hidePreview();
    }
    for (const [id, chip] of chips) if (!drawn.has(id)) { chip.el.remove(); chips.delete(id); }
    if (glides) moveStrip(before, going, wasChosen && pill() !== wasChosen ? pill()?.parentElement : null);
    if (wasChosen && pill() !== wasChosen) growFrom(pill(), from);
  }

  /** Tabs take their new places side by side: none lies on another or is cut off on the way.
      `next` is the one that is chosen from now on, if that has changed. */
  function moveStrip(before, going, next) {
    fitStrip();
    const now = strip();
    const isUpright = root.dataset.layout === 'vertical';
    const [enter, edge] = isUpright ? [[0, -12], 'top'] : [[-24, 0], 'left'];
    const far = isUpright ? 12 : 24;
    const clipOf = (el, after) => {
      if (before.has(el)) {
        const more = isUpright || el === next ? 0 : after.get(el).width - before.get(el).width;
        // A group's label has a shape of its own, and what is new in it appears once there is room.
        if (more >= 1 && el.dataset.gid) {
          el.lastChild.animate([{ opacity: 0 }, { opacity: 0, offset: 0.5 }, { opacity: 1 }], SPRING.glide);
          return `inset(0px ${more}px 0px 0px round ${getComputedStyle(el).borderRadius})`;
        }
        return more >= 1 ? `inset(-12px ${more}px -4px -1px)` : null;
      }
      if (isGrid(el.parentElement)) return null;
      // A new one comes out between its neighbors.
      const at = now.indexOf(el);
      const moved = (other) => (before.has(other) ? after.get(other)[edge] - before.get(other)[edge] : 0);
      const start = far + Math.max(0, -moved(now[at - 1]));
      const end = moved(now.slice(at + 1).find((other) => before.has(other))) - far;
      return isUpright ? `inset(${start}px -1px ${end}px)` : `inset(-12px ${end}px -4px ${start}px)`;
    };
    // Its background comes over from the last one, so only what is on it appears.
    const isNew = next && !before.has(next);
    const after = glide(isNew ? now.filter((el) => el !== next) : now, before, enter, clipOf);
    if (isNew) for (const part of next.children) if (!part.matches('.pill')) part.animate([{ opacity: 0 }, { opacity: 0, offset: 0.3 }], SPRING.glide);
    // One that is chosen now grows with its background: what is on it waits for that.
    const more = next && before.has(next) && !isUpright ? after.get(next).width - before.get(next).width : 0;
    if (more >= 1) {
      next.querySelector('.title').animate([{ clipPath: `inset(0 ${more}px 0 0)` }, { clipPath: 'inset(0)' }], SPRING.glide);
      next.querySelector('.close').animate([{ opacity: 0 }, { opacity: 0, offset: 0.5 }], SPRING.glide);
    }
    for (const [ghost, leader, follower, list] of going) {
      if (isGrid(list) || !after.has(follower)) { leave(ghost); ghost.remove(); continue; }
      const least = (after.get(leader)?.[isUpright ? 'bottom' : 'right'] ?? 0) + 3;
      closeUp(ghost, before.get(follower), after.get(follower), least, isUpright);
    }
  }

  function paintChip(group) {
    let chip = chips.get(group.id);
    if (!chip) chips.set(group.id, (chip = groupChip(group.id)));
    const count = membersOf(group.id).length;
    chip.el.dataset.color = group.color;
    chip.el.setAttribute('aria-expanded', !group.collapsed);
    chip.el.classList.toggle('unnamed', !group.name);
    chip.el.title = `${group.name || 'Group'}, ${plural(count, 'tab', 'tabs')}`;
    setText(chip.name, group.name);
    setText(chip.count, group.collapsed ? String(count) : '');
    return chip.el;
  }

  function paintTab(node, tab, shown = new Set(shownIds())) {
    const active = tab.id === S.activeId;
    const title = tab.title || shortUrl(tab.url);
    const group = groupById(tab.group);
    const beside = shown.size > 1 && shown.has(tab.id);
    const folded = isFolded(tab);
    const key = [title, tab.sleep_state, tab.is_audible, tab.is_muted, tab.is_locked, beside, folded, group?.color].join('\u0001');
    // Compared with what is on screen, which a press may have changed already.
    if (node.el.getAttribute('aria-selected') !== String(active)) {
      node.el.setAttribute('aria-selected', active);
      if (active) watchChosen(node.el);
    }
    if (node.key !== key) {
      node.key = key;
      node.el.classList.toggle('asleep', tab.sleep_state !== 'active');
      node.el.classList.toggle('locked', tab.is_locked);
      node.el.classList.toggle('beside', beside);
      node.el.hidden = folded;
      if (group) node.el.dataset.color = group.color; else delete node.el.dataset.color;
      node.el.setAttribute('aria-label', title);
      setText(node.title, title);
      node.sound.hidden = !(tab.is_audible || tab.is_muted);
      node.sound.replaceChildren(svg(tab.is_muted ? 'i-muted' : 'i-sound'));
      relabel(node.sound, tab.is_muted ? 'Unmute tab' : 'Mute tab');
      node.close.replaceChildren(svg(tab.is_locked ? 'i-lock' : 'i-close'));
      relabel(node.close, tab.is_locked ? 'Locked. Click to unlock' : 'Close tab');
    }
    const iconKey = tab.is_loading ? 'loading' : `${tab.favicon || ''}|${isBuiltin(tab.url) ? tab.url : hostOf(tab.url)}`;
    if (node.iconKey !== iconKey) {
      const wasLoading = node.iconKey === 'loading';
      node.iconKey = iconKey;
      const icon = tab.is_loading ? h('span', { class: 'icon spin' }) : tabIcon(tab);
      node.el.firstChild.replaceWith(icon);
      if (wasLoading) arrive(icon);
    }
  }

  // ---------------------------------------------------------------- dragging tabs

  const isColumn = (list) => root.dataset.layout === 'vertical' && getComputedStyle(list).display !== 'grid';

  /** Follow a press until it ends; `begin` runs once it has become a drag. From then on
      the whole page holds the pointer: a tab would lose it by changing places. */
  function trackDrag(e, { begin, move, end }) {
    const start = { x: e.clientX, y: e.clientY };
    let moved = false;
    const onMove = (ev) => {
      if (!moved && Math.hypot(ev.clientX - start.x, ev.clientY - start.y) < 6) return;
      if (!moved) { moved = true; root.setPointerCapture(e.pointerId); hidePreview(); begin(); }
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

  /** The strip's child under the pointer, other than the ones being dragged. */
  function childAt(list, ev, dragged) {
    const column = isColumn(list);
    return [...list.children].find((other) => {
      if (dragged.includes(other) || other.hidden) return false;
      const r = other.getBoundingClientRect();
      return column
        ? ev.clientY > r.top && ev.clientY < r.bottom
        : ev.clientX > r.left && ev.clientX < r.right && ev.clientY > r.top - 40 && ev.clientY < r.bottom + 40;
    });
  }

  /** The last element that belongs to a group's label, which hides its folded tabs. */
  function lastOfChip(chip) {
    const group = groupById(Number(chip.dataset.gid));
    const last = group?.collapsed && membersOf(group.id).at(-1);
    return last ? nodes.get(last.id).el : chip;
  }

  const inPage = (ev) => { const r = contentRect(); return ev.clientX > r.left && ev.clientX < r.right && ev.clientY > r.top + 30 && ev.clientY < r.bottom; };
  const outside = (ev) => ev.clientX < -20 || ev.clientY < -20 || ev.clientX > innerWidth + 20 || ev.clientY > innerHeight + 20;

  /** Select on press; past a few pixels the press becomes a move, within the strip,
      onto the page to show both side by side, or out of the window. */
  function startTabDrag(e, id, el) {
    if (e.button !== 0 || e.target.closest('button')) return;
    const before = S.activeId;
    if (!isChosen(el)) selectTab(id);
    const mates = S.splits.some((s) => s.left === id || s.right === id) ? null : tabById(before);
    const canSplit = !!mates && before !== id && !(isBuiltin(mates.url) && isBuiltin(tabById(id).url));
    let side = null;
    trackDrag(e, {
      begin: () => { drag = id; el.classList.add('dragging'); },
      move: (ev) => {
        side = null;
        if (outside(ev) && S.tabs.length > 1) side = 'window';
        else if (canSplit && inPage(ev)) side = ev.clientX < contentRect().left + contentRect().width / 2 ? 'left' : 'right';
        showDrop(side);
        if (side) return;
        const other = childAt(el.parentElement, ev, [el]);
        if (!other) return;
        const after = el.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING;
        if (after) (other.dataset.gid ? lastOfChip(other) : other).after(el);
        else other.before(el);
      },
      end: (ev, moved) => {
        showDrop(null);
        if (!moved) return;
        el.classList.remove('dragging');
        drag = null;
        if (side === 'window') send('move_tab_to_new_window', { tab_id: id });
        else if (side) {
          selectTab(before);
          send('split_with', { tab_id: id });
          if (side === 'left') send('swap_split');
        } else {
          const order = all('.tabs .tab');
          send('move_tab', { tab_id: id, to_index: order.indexOf(el), group: groupAtDrop(id, el, ev) });
        }
        renderTabs();
      },
    });
  }

  /** Which group a dropped tab lands in, from its neighbours. */
  function groupAtDrop(id, el, ev) {
    if (el.parentElement.id !== 'tabs') return null;
    const group = (node) => {
      if (!node) return null;
      if (node.dataset.gid) { const g = groupById(Number(node.dataset.gid)); return g?.collapsed ? null : g?.id; }
      return tabById(Number(node.dataset.id))?.group ?? null;
    };
    const left = group(el.previousElementSibling);
    if (left == null) return null;
    const next = el.nextElementSibling;
    if (el.previousElementSibling.dataset.gid || (next && !next.dataset.gid && group(next) === left)) return left;
    // At the end of a group: a tab of the group stays, unless it is dropped past it.
    const r = el.getBoundingClientRect();
    const past = isColumn(el.parentElement) ? ev.clientY > r.bottom + 8 : ev.clientX > r.right + 8;
    return tabById(id)?.group === left && !past ? left : null;
  }

  function startGroupDrag(e, id, el) {
    if (e.button !== 0) return;
    const block = [el, ...membersOf(id).map((t) => nodes.get(t.id).el)];
    trackDrag(e, {
      begin: () => { drag = id; for (const b of block) b.classList.add('dragging'); },
      move: (ev) => {
        const other = childAt($('tabs'), ev, block);
        if (!other) return;
        // Groups move around each other as a whole.
        const gid = other.dataset.gid ? Number(other.dataset.gid) : tabById(Number(other.dataset.id))?.group;
        const others = gid == null ? [other] : [chips.get(gid).el, ...membersOf(gid).map((t) => nodes.get(t.id).el)];
        const after = el.compareDocumentPosition(other) & Node.DOCUMENT_POSITION_FOLLOWING;
        if (after) others.at(-1).after(...block); else others[0].before(...block);
      },
      end: (_, moved) => {
        if (!moved) { toggleGroup(id); return; }
        for (const b of block) b.classList.remove('dragging');
        drag = null;
        const order = all('.tabs .tab').filter((t) => !block.includes(t) || t === block[1]);
        send('move_group', { group_id: id, to_index: order.indexOf(block[1]) });
      },
    });
  }

  function showDrop(side) {
    if (!side) { closePop('drop'); return; }
    const labels = { left: 'Show on the left', right: 'Show on the right', window: 'Move to a new window' };
    pops.drop.replaceChildren(svg(side === 'window' ? 'i-window' : 'i-split'), h('span', null, labels[side]));
    pops.drop.hidden = false;
    const r = contentRect();
    const middle = { left: 0.25, right: 0.75, window: 0.5 }[side];
    putAt(pops.drop, r.left + r.width * middle - pops.drop.offsetWidth / 2, r.top + r.height * 0.4);
  }

  $('tabs').addEventListener('wheel', (e) => {
    if (root.dataset.layout === 'top' && e.deltaY) $('tabs').scrollLeft += e.deltaY;
  }, { passive: true });
  $('btn-new-tab').onclick = () => send('new_tab');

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
    if (group == null || group === false) return;
    nameGroupOf = null;
    const chip = chips.get(group)?.el.getBoundingClientRect();
    if (chip) groupMenu(group, chip.left, chip.bottom + 4);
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

  // ---------------------------------------------------------------- previews

  const PREVIEW_WIDTH = 272;
  /** Small pictures of pages, by tab. Kept in memory only. */
  const shots = new Map();
  let previewTimer = 0;
  let previewOf = null;
  let lastCapture = 0;

  function schedulePreview(id) {
    clearTimeout(previewTimer);
    if (!S.settings.tab_previews || drag) return;
    previewTimer = setTimeout(() => showPreview(id), pops.preview.hidden ? 450 : 60);
  }
  function hidePreview() {
    clearTimeout(previewTimer);
    previewTimer = setTimeout(() => { previewOf = null; closePop('preview'); }, 80);
  }

  function showPreview(id) {
    const tab = tabById(id);
    const busy = ['tab', 'group', 'menu', 'palette'].some((n) => !pops[n].hidden);
    if (!tab || drag || busy || !nodes.has(id)) return;
    previewOf = id;
    setText($('preview-title'), tab.title);
    setText($('preview-site'), isBuiltin(tab.url) ? '' : hostOf(tab.url));
    const cost = S.resources.tabs.find((r) => r.tab_id === id);
    const state = [
      tab.sleep_state !== 'active' && 'Asleep', tab.is_audible && !tab.is_muted && 'Playing sound', tab.is_muted && 'Muted', tab.is_locked && 'Locked',
      cost && tab.sleep_state !== 'unloaded' && S.panel === 'tabs' && megabytes(cost.memory_mb),
    ].filter(Boolean).join(' · ');
    setText($('preview-state'), state);
    const shot = shots.get(id);
    $('preview-image').hidden = !shot;
    if (shot) $('preview-image').src = shot;
    pops.preview.hidden = false;
    const r = nodes.get(id).el.getBoundingClientRect();
    if (root.dataset.layout === 'vertical') putAt(pops.preview, $('tabbar').getBoundingClientRect().right + 4, r.top);
    else putAt(pops.preview, r.left, r.bottom + 6);
  }
  addEventListener('pointerdown', () => { clearTimeout(previewTimer); closePop('preview'); }, true);

  /** Only pages on screen can be captured, so do it when the pointer nears the tabs. */
  function captureShown() {
    if (!S.settings.tab_previews || Date.now() - lastCapture < 2500) return;
    lastCapture = Date.now();
    for (const id of shownIds()) if (tabById(id) && !isBuiltin(tabById(id).url)) send('capture_tab', { tab_id: id });
  }
  $('tabbar').addEventListener('pointerenter', captureShown);

  function keepShot({ tab_id: id, image }) {
    const img = new Image();
    img.onload = () => {
      const canvas = h('canvas');
      canvas.width = PREVIEW_WIDTH * 1.5;
      canvas.height = canvas.width * 10 / 16;
      const scale = canvas.width / img.width;
      const ctx = canvas.getContext('2d');
      ctx.imageSmoothingQuality = 'high';
      ctx.drawImage(img, 0, 0, canvas.width, img.height * scale);
      shots.set(id, canvas.toDataURL('image/jpeg', 0.8));
      if (previewOf === id && !pops.preview.hidden) showPreview(id);
    };
    img.src = image;
  }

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
    $('btn-split').hidden = !split;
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
  $('btn-split').onclick = () => menuAt([
    ['i-swap', 'Swap sides', () => send('swap_split')],
    ['i-split', 'Same width', () => send('set_split_ratio', { ratio: 500 })],
    ['i-close', 'Close split view', () => send('unsplit'), keyOf('split_view')],
  ], $('btn-split'));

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

