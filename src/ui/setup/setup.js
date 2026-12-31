(() => {
  'use strict';

  const $ = (id) => document.getElementById(id);
  const all = (selector) => [...document.querySelectorAll(selector)];
  const send = (cmd, args) => window.ipc && window.ipc.postMessage(JSON.stringify({ cmd, ...args }));

  const { before, version, uninstall } = START;
  const parts = (v) => v.split('.').map(Number);
  const isOlder = (a, b) => { const [x, y] = [parts(a), parts(b)]; const at = x.findIndex((n, i) => n !== y[i]); return at >= 0 && x[at] < y[at]; };

  function go(step) {
    for (const screen of all('.screen')) screen.hidden = screen.dataset.step !== step;
    const screen = document.querySelector(`.screen[data-step="${step}"]`);
    $('live').textContent = screen.querySelector('h1').textContent;
    const main = ['.act:not([hidden])', '.ghost:not([hidden])'].map((s) => screen.querySelector(s)).find(Boolean);
    main?.focus({ focusVisible: false });
  }

  // ---------------------------------------------------------------- doing it

  const WORK = uninstall
    ? { prepare: 'Close what runs in the background', register: 'Leave the list of browsers', program: 'Delete the program', finish: 'Clear up' }
    : { prepare: 'Get ready', program: 'Copy the program', register: 'Tell Windows about it', finish: 'Add shortcuts' };
  const order = Object.keys(WORK);
  const emblem = $('emblem');

  $('work-list').append(...order.map((id) => {
    const row = document.createElement('li');
    const sign = document.createElement('i');
    sign.innerHTML = '<svg><use href="#i-check" /></svg>';
    row.append(sign, WORK[id]);
    return row;
  }));

  let shown = 0;
  let counting = 0;
  /** Let the number run up to where the bar goes. */
  function count(to) {
    cancelAnimationFrame(counting);
    const [from, start] = [shown, performance.now()];
    const frame = (now) => {
      const t = Math.min(1, (now - start) / 420);
      shown = Math.round(from + (to - from) * (1 - (1 - t) ** 3));
      $('percent').textContent = shown;
      if (t < 1) counting = requestAnimationFrame(frame);
    };
    counting = requestAnimationFrame(frame);
  }
  /** `done` of the steps are finished. */
  function showProgress(done) {
    [...$('work-list').children].forEach((row, i) => { row.className = i < done ? 'past' : i === done ? 'now' : ''; });
    $('work-now').textContent = done < order.length ? `${WORK[order[done]]}…` : '';
    const share = Math.round(done / order.length * 100);
    $('work-bar').setAttribute('aria-valuenow', share);
    $('work-bar').firstElementChild.style.transform = `translateX(${share - 100}%)`;
    $('ring').style.strokeDasharray = `${share} 100`;
    $('ring').style.opacity = share ? 1 : 0;
    // From a little below the logo to a little above it. Removing empties it again.
    $('mark').style.setProperty('--full', `${-4 + (uninstall ? 100 - share : share) * 1.08}%`);
    count(share);
  }

  // Each step stays long enough to be read, however fast it was.
  const STEP_MS = 430;
  const news = [];
  let isPlaying = false;
  async function play() {
    if (isPlaying) return;
    isPlaying = true;
    while (news.length) {
      const next = news.shift();
      if (next.event === 'step') showProgress(order.indexOf(next.step));
      else if (next.event !== 'failed') showProgress(order.length);
      if (next.event !== 'failed') await new Promise((done) => setTimeout(done, STEP_MS));
      if (next.event !== 'step') finish(next);
    }
    isPlaying = false;
  }
  window.__SETUP__ = (event) => { news.push(event); play(); };

  function begin() {
    $('work-title').textContent = uninstall ? 'Removing Brave Rust' : before ? 'Updating Brave Rust' : 'Installing Brave Rust';
    emblem.dataset.state = 'work';
    showProgress(0);
    go('work');
    if (uninstall) send('uninstall', { with_data: $('opt-data').checked });
    else send('install', { options: { desktop_link: !before && $('opt-desktop').checked } });
  }
  for (const id of ['btn-install', 'btn-update', 'btn-remove', 'btn-again']) $(id).onclick = begin;
  $('opt-data').onchange = () => { $('keep-note').hidden = $('opt-data').checked; };

  function makeDefault() {
    send('make_default');
    $('done-text').textContent = 'Windows opened its settings. Choose Brave Rust there, under Web browser.';
    $('btn-default').hidden = true;
  }
  $('btn-default').onclick = makeDefault;

  function finish(result) {
    if (result.event === 'failed') {
      emblem.dataset.state = 'whole';
      $('mark').style.removeProperty('--full');
      $('failed-text').textContent = result.message;
      return go('failed');
    }
    const isFresh = !uninstall && !before && !START.has_data;
    $('done-next').hidden = !isFresh;
    if (uninstall) {
      emblem.dataset.state = 'work';
      $('done-title').textContent = 'Brave Rust is removed';
      $('done-text').textContent = result.with_data ? 'Your data was deleted as well.' : 'Your bookmarks, passwords and settings are still on this PC, in case you come back.';
    } else {
      emblem.dataset.state = 'ready';
      $('done-title').textContent = before ? `You now have version ${version}` : 'Ready when you are';
      $('done-text').textContent = result.was_running
        ? 'A window of the version before is still open. Close it and open Brave Rust again to use the new one.'
        : 'Brave Rust is in the Start menu.';
    }
    const canOpen = !uninstall && !result.was_running;
    $('btn-open').hidden = !canOpen;
    $('btn-default').hidden = !canOpen || !!before;
    $('btn-finish').hidden = canOpen;
    go('done');
    if (canOpen && !before && $('opt-default').checked) makeDefault();
  }
  $('btn-open').onclick = () => send('open');

  // ---------------------------------------------------------------- the window

  for (const id of ['btn-close', 'btn-finish', 'btn-keep', 'btn-later', 'btn-give-up']) $(id).onclick = () => send('close');
  $('btn-min').onclick = () => send('minimize');
  addEventListener('mousedown', (e) => {
    if (e.button === 0 && e.target.closest('[data-drag]') && !e.target.closest('button')) send('drag');
  });
  addEventListener('keydown', (e) => { if (e.key === 'Escape') send('close'); });
  addEventListener('contextmenu', (e) => e.preventDefault());

  // ---------------------------------------------------------------- texts

  $('about').textContent = `Version ${version}`;
  if (before) {
    const isBack = isOlder(version, before);
    $('update-title').textContent = before === version ? 'Install it again?' : isBack ? 'Go back to an older version?' : 'A new version is here';
    $('btn-update').textContent = before === version ? 'Install again' : isBack ? 'Go back' : 'Update';
    $('from').textContent = before;
    $('to').textContent = version;
    $('from').parentElement.hidden = before === version;
    $('notes').append(...markdown(START.notes));
  } else if (START.has_data) {
    $('welcome-title').textContent = 'Welcome back';
    $('welcome-text').textContent = 'Your bookmarks, history, passwords and settings from last time are still here.';
  }
  $('fact-size').textContent = `${(START.size_kb / 1024).toFixed(0)} MB, only for your Windows account.`;
  $('where').textContent = START.folder;
  $('btn-where').onclick = () => {
    $('where').hidden = false;
    $('btn-where').hidden = true;
  };
  if (uninstall) document.title = 'Remove Brave Rust';

  go(uninstall ? 'remove' : before ? 'update' : 'welcome');
  requestAnimationFrame(() => requestAnimationFrame(() => send('ready')));
})();
