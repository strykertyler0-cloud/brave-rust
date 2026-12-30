  // ---------------------------------------------------------------- performance at a glance

  const PERF_ROWS = 5;
  const PERF_SAMPLES = 48;
  const PERF_FIRST = 8; // so many fill the width at the start, and then it grows denser
  const perfPast = { memory: [], cpu: [] };

  /** The last values as a line that ends at now, with the highest one near the top. */
  function trendLine() {
    const NS = 'http://www.w3.org/2000/svg';
    const el = document.createElementNS(NS, 'svg');
    const area = document.createElementNS(NS, 'path');
    const line = document.createElementNS(NS, 'path');
    el.append(area, line);
    el.setAttribute('class', 'trend');
    el.setAttribute('preserveAspectRatio', 'none');
    el.setAttribute('aria-hidden', 'true');
    return {
      el,
      draw(list, least) {
        const top = Math.max(...list, least);
        const wide = Math.max(PERF_FIRST, list.length);
        const start = wide - list.length;
        el.setAttribute('viewBox', `0 0 ${wide - 1} 40`);
        const points = list.map((v, i) => `${start + i} ${(39 - v / top * 34).toFixed(1)}`).join('L');
        const isLine = list.length > 1;
        area.setAttribute('d', isLine ? `M${start} 40L${points}V40z` : '');
        line.setAttribute('d', isLine ? `M${points}` : '');
      },
    };
  }
  const perfTrends = { memory: trendLine(), cpu: trendLine() };
  $('perf-memory-box').append(perfTrends.memory.el);
  $('perf-cpu-box').append(perfTrends.cpu.el);

  const percent = (n) => `${n < 10 ? n.toFixed(1) : Math.round(n)}%`;
  /** Of all parts of the browser, each counted once: tabs can share a process. */
  function wholeCost() {
    const { tabs, other } = S.resources;
    const parts = [...tabs.map((t) => [t, t.shared_with + 1]), ...other.map((p) => [p, 1])];
    const sum = (key) => parts.reduce((all, [part, by]) => all + part[key] / by, 0);
    return { memory: sum('memory_mb'), cpu: sum('cpu_percent') };
  }

  /** The browser has measured. Kept only while somebody looks. */
  function takeCosts() {
    if (pops.performance.hidden || !S.resources.other.length) return;
    const { memory, cpu } = wholeCost();
    for (const [name, value] of [['memory', memory], ['cpu', cpu]]) {
      perfPast[name].push(value);
      if (perfPast[name].length > PERF_SAMPLES) perfPast[name].shift();
    }
    renderPerformance();
  }

  function renderPerformance() {
    if (pops.performance.hidden) return;
    const { is_on: on, is_asked: asked, game } = S.gaming;
    pops.performance.dataset.on = on;
    setText($('perf-state'), gamingState());
    setText($('perf-game'), on ? 'End gaming mode' : 'Gaming mode');
    $('perf-game').title = on && game && !asked ? `Until the next game after ${game}` : '';
    const { memory, cpu } = wholeCost();
    const isMeasured = S.resources.other.length > 0;
    setText($('perf-memory'), isMeasured ? megabytes(memory) : '–');
    setText($('perf-cpu'), isMeasured ? percent(cpu) : '–');
    perfTrends.memory.draw(perfPast.memory, 300);
    perfTrends.cpu.draw(perfPast.cpu, 8);
    const pc = S.resources.pc_memory_percent || 0;
    setText($('perf-pc'), `${pc}% of the memory of this PC is in use, by all programs`);
    $('perf-pc-bar').style.width = `${pc}%`;
    const rows = S.resources.tabs
      .filter((r, i, list) => list.findIndex((x) => x.tab_id === r.tab_id) === i)
      .map((r) => ({ ...r, tab: tabById(r.tab_id) })).filter((r) => r.tab)
      .sort((a, b) => (b.cpu_percent - a.cpu_percent) * 40 + b.memory_mb - a.memory_mb).slice(0, PERF_ROWS);
    renderList($('perf-list'), rows, (r) => `${r.tab_id} ${r.tab.title} ${r.tab.favicon}`, ({ tab }) => h('li', { 'data-tab': tab.id },
      h('button', { class: 'entry', type: 'button', title: tab.title, onclick: () => { closePop('performance'); selectTab(tab.id); } },
        tabIcon(tab), h('span', { class: 'text' }, h('span', null, tab.title)), h('small', null)),
      iconButton('i-sleep', `Put ${tab.title} to sleep`, () => send('sleep_tab', { tab_id: tab.id }))));
    for (const r of rows) {
      const row = $('perf-list').querySelector(`[data-tab="${r.tab_id}"]`);
      setText(row.querySelector('small'), `${megabytes(r.memory_mb)}, ${percent(r.cpu_percent)}`);
      row.lastElementChild.disabled = shownIds().includes(r.tab_id);
    }
    $('perf-tabs').hidden = !rows.length;
    place('performance');
    syncOverlays();
  }

  function openPerformance() {
    if (!pops.performance.hidden) { closePop('performance'); return; }
    // What was measured a while ago is not what happens now.
    perfPast.memory.length = perfPast.cpu.length = 0;
    openPop('performance');
    renderPerformance();
    watchResources();
    $('perf-game').focus({ preventScroll: true });
  }
  $('perf-game').onclick = () => send('set_gaming', { on: !S.gaming.is_on });
  $('perf-sleep').onclick = () => send('sleep_inactive_tabs');
  $('perf-more').onclick = () => { closePop('performance'); openSettings('performance'); };

  // ---------------------------------------------------------------- stepping aside for games

  const GAME_LIMITS = [[10240, '10 MB/s'], [5120, '5 MB/s'], [2048, '2 MB/s'], [1024, '1 MB/s'], [512, '512 KB/s']];

  /** What gaming mode does now, in a few words. */
  function gamingState() {
    const { is_on: on, game, freed_mb: freed, has_room: hasRoom } = S.gaming;
    if (!on) return S.settings.gaming_auto ? 'Steps aside by itself when you play' : 'Steps aside when you say so';
    const gave = freed >= 1 ? `, gave back ${megabytes(freed)}` : '';
    return `${game ? `Stepping aside for ${game}` : 'Stepping aside'}${hasRoom ? `. Background tabs sleep${gave}` : '. All tabs go on'}`;
  }

  function renderGaming() {
    $('btn-gaming').hidden = !S.gaming.is_on;
    relabel($('btn-gaming'), S.gaming.is_on ? 'Gaming mode is on' : 'Performance');
    renderPerformance();
    made.settings?.showGaming();
  }
  $('btn-gaming').onclick = openPerformance;
