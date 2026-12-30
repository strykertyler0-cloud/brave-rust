(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const root = document.documentElement;
  const all = (selector) => [...document.querySelectorAll(selector)];
  const send = (cmd, args) => window.ipc && window.ipc.postMessage(JSON.stringify({ cmd, ...args }));

  const { before, version } = START;
  const parts = (v) => v.split('.').map(Number);
  const isOlder = (a, b) => { const [x, y] = [parts(a), parts(b)]; const at = x.findIndex((n, i) => n !== y[i]); return at >= 0 && x[at] < y[at]; };

  // ---------------------------------------------------------------- the steps

  const FLOWS = {
    install: [['welcome', 'i-home', 'Welcome'], ['look', 'i-brush', 'Look'], ['options', 'i-settings', 'Options'], ['work', 'i-download', 'Install'], ['done', 'i-check', 'Ready']],
    update: [['welcome', 'i-home', 'Update'], ['notes', 'i-file', 'What is new'], ['work', 'i-download', 'Install'], ['done', 'i-check', 'Ready']],
    remove: [['remove', 'i-trash', 'Remove'], ['work', 'i-archive', 'Clean up'], ['done', 'i-check', 'Done']],
  };
  const flow = FLOWS[START.uninstall ? 'remove' : before ? 'update' : 'install'];
  // Settings from an earlier installation stay, so there is no look to choose.
  if (START.has_data && !before && !START.uninstall) flow.splice(1, 1);
  const icon = (name) => {
    const box = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
    use.setAttribute('href', `#${name}`);
    box.append(use);
    return box;
  };
  function el(tag, cls, ...children) {
    const node = document.createElement(tag);
    if (cls) node.className = cls;
    node.append(...children);
    return node;
  }

  let at = 0;
  function go(step) {
    const found = flow.findIndex(([id]) => id === step);
    // A failure belongs to the step it happened in.
    if (found >= 0) at = found;
    for (const screen of all('.screen')) screen.hidden = screen.dataset.step !== step;
    $('steps').replaceChildren(...flow.map(([, name, label], i) => {
      const past = i < at || flow[at][0] === 'done';
      const item = el('li', past ? 'past' : '', icon(past ? 'i-check' : name), label);
      if (i === at) item.setAttribute('aria-current', 'step');
      return item;
    }));
    $('address').textContent = `brave://setup/${flow[at][0] === 'work' ? 'install' : flow[at][0]}`;
    const screen = document.querySelector(`.screen[data-step="${step}"]`);
    $('live').textContent = screen.querySelector('h1').textContent;
    screen.querySelector('.btn.primary:not([hidden]), .btn.large:not([hidden])')?.focus({ focusVisible: false });
  }
  for (const btn of all('[data-back]')) btn.onclick = () => go(flow[at - 1][0]);
  for (const btn of all('[data-next]')) btn.onclick = () => go(flow[at + 1][0]);

  // ---------------------------------------------------------------- the look

  const look = { theme: 'system', accent: 'iris', tab_layout: 'vertical' };
  const ACCENTS = { iris: 'Iris', oxide: 'Orange', amber: 'Amber', fern: 'Fern', tide: 'Tide', plum: 'Plum', rose: 'Rose', slate: 'Slate' };
  $('accents').append(...Object.entries(ACCENTS).map(([id, name]) => {
    const dot = el('button');
    Object.assign(dot, { type: 'button', title: name });
    dot.setAttribute('role', 'radio');
    dot.setAttribute('aria-label', name);
    dot.dataset.value = id;
    dot.dataset.color = id;
    return dot;
  }));
  $('accents').dataset.choice = 'accent';
  function showLook() {
    root.dataset.theme = look.theme;
    root.dataset.accent = look.accent;
    root.dataset.layout = look.tab_layout;
    for (const group of all('[data-choice]')) {
      for (const b of group.children) {
        const on = b.dataset.value === look[group.dataset.choice];
        b.setAttribute('aria-checked', on);
        b.tabIndex = on ? 0 : -1;
      }
    }
  }
  for (const group of all('[data-choice]')) {
    const choose = (btn) => {
      if (!btn) return;
      const key = group.dataset.choice;
      look[key] = btn.dataset.value;
      showLook();
      if (key === 'theme') send('theme', { theme: look.theme });
    };
    group.addEventListener('click', (e) => choose(e.target.closest('[data-value]')));
    group.addEventListener('keydown', (e) => {
      const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[e.key];
      if (!step) return;
      e.preventDefault();
      const list = [...group.children];
      const next = list[(list.indexOf(document.activeElement) + step + list.length) % list.length];
      next.focus();
      choose(next);
    });
  }

  // ---------------------------------------------------------------- doing it

  for (const toggle of all('.switch')) {
    toggle.onclick = () => toggle.setAttribute('aria-checked', !isOn(toggle));
  }
  const isOn = (toggle) => toggle.getAttribute('aria-checked') === 'true';
  $('opt-data').addEventListener('click', () => { $('keep-note').hidden = isOn($('opt-data')); });

  const WORK = START.uninstall
    ? { prepare: 'Looking for open windows', register: 'Leaving the list of browsers', program: 'Deleting the program', finish: 'Clearing up' }
    : { prepare: 'Getting ready', program: 'Copying the program', register: 'Telling Windows about it', finish: 'Adding shortcuts' };
  const order = Object.keys(WORK);
  function showStep(step) {
    const now = order.indexOf(step);
    $('work-list').replaceChildren(...order.map((id, i) => {
      const sign = i < now ? icon('i-check') : i === now ? el('i', 'icon spin') : '';
      return el('li', i < now ? 'past' : i === now ? 'now' : '', el('span', '', sign), WORK[id]);
    }));
    const share = Math.round((now + 0.5) / order.length * 100);
    $('work-bar').style.width = `${share}%`;
    $('work-bar').parentElement.setAttribute('aria-valuenow', share);
  }
  function begin() {
    $('work-title').textContent = START.uninstall ? 'Removing Brave Rust' : `Installing Brave Rust ${version}`;
    showStep(order[0]);
    go('work');
    if (START.uninstall) send('uninstall', { with_data: isOn($('opt-data')) });
    else send('install', { options: { desktop_link: !before && isOn($('opt-desktop')) }, look: before ? null : look });
  }
  for (const id of ['btn-skip', 'btn-update', 'btn-install', 'btn-remove', 'btn-again']) $(id).onclick = begin;
  $('btn-start').onclick = () => go(flow[1][0]);

  const wantsDefault = () => !before && isOn($('opt-default'));
  const DEFAULT_HELP = 'Windows opened its settings. Choose Brave Rust there, under Web browser.';
  function makeDefault() {
    send('make_default');
    $('done-text').textContent = DEFAULT_HELP;
    $('btn-default').hidden = true;
  }

  window.__SETUP__ = (news) => {
    switch (news.event) {
      case 'step': showStep(news.step); break;
      case 'installed':
        $('done-title').textContent = before ? `You now have version ${version}` : 'Brave Rust is ready';
        $('done-text').textContent = news.was_running
          ? 'A window of the version before is still open. Close it and open Brave Rust again to use the new one.'
          : 'You find it in the Start menu.';
        $('btn-open').hidden = news.was_running;
        $('btn-default').hidden = news.was_running;
        $('btn-finish').hidden = !news.was_running;
        go('done');
        if (wantsDefault()) makeDefault();
        break;
      case 'removed':
        $('done-title').textContent = 'Brave Rust is removed';
        $('done-text').textContent = news.with_data ? 'Your data was deleted as well.' : 'Your bookmarks, passwords and settings are still on this PC, in case you come back.';
        $('btn-open').hidden = true;
        $('btn-default').hidden = true;
        $('btn-finish').hidden = false;
        go('done');
        break;
      case 'failed':
        $('failed-text').textContent = news.message;
        go('failed');
        break;
    }
  };
  $('btn-open').onclick = () => send('open');
  $('btn-default').onclick = makeDefault;

  // ---------------------------------------------------------------- the window

  for (const id of ['btn-close', 'btn-finish', 'btn-keep', 'btn-give-up']) $(id).onclick = () => send('close');
  $('btn-min').onclick = () => send('minimize');
  addEventListener('mousedown', (e) => {
    if (e.button === 0 && e.target.closest('[data-drag]')) send('drag');
  });
  addEventListener('keydown', (e) => { if (e.key === 'Escape') send('close'); });
  addEventListener('contextmenu', (e) => e.preventDefault());

  /** The part of Markdown that release notes use. */
  function markdown(text) {
    const out = [];
    for (const line of text.split('\n')) {
      const [, heading, item] = /^(?:#+\s+(.+)|[-*]\s+(.+))$/.exec(line.trim()) || [];
      const plain = (heading || item || '').replace(/[`*]/g, '');
      if (heading) out.push(el('h3', '', plain));
      if (item) {
        if (out.at(-1)?.tagName !== 'UL') out.push(el('ul'));
        out.at(-1).append(el('li', '', plain));
      }
    }
    return out;
  }

  // ---------------------------------------------------------------- texts

  if (before) {
    const back = isOlder(version, before);
    $('welcome-title').textContent = before === version ? `Install version ${version} again` : back ? `Go back to version ${version}` : `Version ${version} is here`;
    $('welcome-text').textContent = `You have ${before === version ? 'it already' : `version ${before}`}. Your bookmarks, history, passwords and settings stay as they are.`;
    $('btn-start').textContent = 'See what is new';
    $('btn-skip').textContent = before === version ? 'Install again' : back ? 'Go back' : 'Update now';
    if (!START.notes) { $('btn-start').hidden = true; flow.splice(1, 1); }
    // Updating is what most people came for.
    else $('btn-start').before($('btn-skip'));
    $('btn-skip').className = 'btn primary large';
    $('btn-start').className = `btn large glass`;
  } else {
    $('welcome-title').textContent = START.has_data ? 'Welcome back to Brave Rust' : 'Welcome to Brave Rust';
    $('welcome-text').textContent = START.has_data
      ? 'Your bookmarks, history, passwords and settings from last time are still here.'
      : 'A small, fast browser that blocks ads and trackers from the first page on.';
  }
  $('notes-title').textContent = `New in version ${version}`;
  $('notes').append(...markdown(START.notes));
  $('fact-folder').textContent = START.folder;
  $('fact-size').textContent = `${(START.size_kb / 1024).toFixed(1)} MB for the program`;
  $('about').textContent = `Version ${version}`;
  if (START.uninstall) document.title = 'Remove Brave Rust';

  showLook();
  go(flow[0][0]);
  requestAnimationFrame(() => requestAnimationFrame(() => send('ready')));
})();
