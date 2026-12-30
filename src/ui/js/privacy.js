
  // ---------------------------------------------------------------- finer switches for a site

  /** The part of the rule, whether it is on while the rule says nothing, its name, what
      comes with it, and the setting without which it does nothing. */
  const SITE_SWITCHES = [
    ['allow_ads', true, 'Block ads', ''],
    ['allow_trackers', true, 'Block trackers', 'In pages and in links'],
    ['allow_fingerprinting', true, 'Make fingerprinting harder', 'Adds noise to what it reads back from drawings and sound', 'fingerprint_protection'],
    ['allow_http', true, 'Upgrade to HTTPS', 'Opens the encrypted version when a link uses http', 'https_upgrade_enabled'],
    ['block_foreign_scripts', false, 'Block scripts from other sites', 'Sign-in and payment windows may stop working'],
    ['block_scripts', false, 'Block all scripts', 'Many pages stop working without them'],
  ];

  /** The switches for one site in `box`; `draw` shows how they stand. */
  function siteSwitches(box, change) {
    let rule = {};
    const rows = SITE_SWITCHES.map(([key, isUsual, name, about, needs]) => {
      const id = `${box.id}-${key}`;
      const note = h('small', null, about);
      const btn = h('button', { class: 'switch', type: 'button', role: 'switch', 'aria-labelledby': id, onclick: () => change({ [key]: !rule[key] }) });
      box.append(h('div', { class: 'setting' }, h('span', { id }, name, note), btn));
      return { key, isUsual, about, needs, note, btn };
    });
    return (now, isUp) => {
      rule = now || {};
      for (const { key, isUsual, about, needs, note, btn } of rows) {
        const works = !needs || S.settings[needs];
        btn.setAttribute('aria-checked', works && isUp && (isUsual ? !rule[key] : !!rule[key]));
        btn.disabled = !works || !isUp;
        setText(note, works ? about : 'Off for all websites, in the settings');
      }
    };
  }
  const showLevel = (box, level) => { for (const btn of box.children) btn.setAttribute('aria-checked', btn.dataset.value === level); };

  // ---------------------------------------------------------------- the privacy page

  const REPORT_ROWS = 6;
  const REPORT_DAYS_KEY = 'brave_rust_report_days';
  const dayFrom = (n) => new Date(Math.floor(n / 1e4), Math.floor(n / 100) % 100 - 1, n % 100);
  const dayNumber = (d) => d.getFullYear() * 1e4 + (d.getMonth() + 1) * 100 + d.getDate();
  const dayMonth = (d) => d.toLocaleDateString(undefined, { day: 'numeric', month: 'short' });

  /** Figures over a bar for each day, ads on trackers. */
  function reportCard(box) {
    const figures = ['ads', 'trackers', 'upgrades'].map((kind) => h('b', { 'data-kind': kind }, '0'));
    const names = ['Ads', 'Trackers', 'Upgraded to HTTPS'];
    const bars = h('div', { class: 'day-bars', role: 'img' });
    const most = h('small', { class: 'day-most' });
    const tip = h('div', { class: 'day-tip', hidden: true });
    const [from, to] = [h('small'), h('small')];
    box.append(
      h('div', { class: 'report-figures' }, ...figures.map((el, i) => h('div', null, el, h('small', { 'data-kind': el.dataset.kind }, names[i])))),
      h('div', { class: 'day-chart' }, most, bars, tip), h('div', { class: 'day-ends' }, from, to));
    let shown = [];
    bars.onpointermove = (e) => {
      const at = clamp(Math.floor((e.clientX - bars.getBoundingClientRect().left) / bars.clientWidth * shown.length), 0, shown.length - 1);
      const day = shown[at];
      if (!day) return;
      tip.hidden = false;
      tip.replaceChildren(h('b', null, dayLabel(day.date)), h('span', { 'data-kind': 'ads' }, plural(day.ads, 'ad', 'ads')), h('span', { 'data-kind': 'trackers' }, plural(day.trackers, 'tracker', 'trackers')));
      const x = (at + 0.5) / shown.length * bars.clientWidth;
      tip.style.left = `${clamp(x - tip.offsetWidth / 2, 0, bars.clientWidth - tip.offsetWidth)}px`;
      for (const [i, el] of [...bars.children].entries()) el.classList.toggle('on', i === at);
    };
    bars.onpointerleave = () => { tip.hidden = true; for (const el of bars.children) el.classList.remove('on'); };
    return (days, count) => {
      const known = new Map(days.map((d) => [d.day, d]));
      const now = new Date();
      shown = Array.from({ length: count }, (_, i) => {
        const date = new Date(now.getFullYear(), now.getMonth(), now.getDate() - count + 1 + i);
        return { ads: 0, trackers: 0, upgrades: 0, ...known.get(dayNumber(date)), date };
      });
      const sum = (kind) => shown.reduce((n, d) => n + d[kind], 0);
      for (const el of figures) setText(el, number(sum(el.dataset.kind)));
      const top = Math.max(1, ...shown.map((d) => d.ads + d.trackers));
      setText(most, sum('ads') + sum('trackers') ? number(top) : '');
      bars.classList.toggle('many', count > 40);
      bars.setAttribute('aria-label', `Blocked on each of the last ${count} days: ${number(sum('ads'))} ads and ${number(sum('trackers'))} trackers, at most ${number(top)} on a day`);
      if (bars.children.length !== count) bars.replaceChildren(...shown.map(() => h('div', null, h('i', { 'data-kind': 'ads' }), h('i', { 'data-kind': 'trackers' }))));
      shown.forEach((d, i) => {
        const [ads, trackers] = bars.children[i].children;
        ads.style.height = `${d.ads / top * 100}%`;
        trackers.style.height = `${d.trackers / top * 100}%`;
      });
      setText(from, dayMonth(shown[0].date));
      setText(to, 'Today');
    };
  }

  PAGES.privacy = () => {
    const RAIL = [['', 'i-shield', 'Overview'], ['websites', 'i-globe', 'Websites'], ['cookies', 'i-cookie', 'Cookies']];
    const goTo = (section) => send('navigate', { input: `brave://privacy${section && `/${section}`}` });
    $('privacy-rail').append(...RAIL.map(([section, icon, label]) => h('button', { type: 'button', 'data-section': section, onclick: () => goTo(section) }, svg(icon), h('span', null, label))));
    $('privacy-permissions').onclick = () => openSettings('permissions');
    $('privacy-settings').onclick = () => openSettings('privacy');
    $('privacy-keep').onclick = () => pushSettings({ keep_reports: true });

    const drawAll = reportCard($('report-all'));
    const drawSite = reportCard($('report-site'));
    let days = load(REPORT_DAYS_KEY, 30);
    let shown = null;
    let websites = [];
    let cookieSites = [];
    let site = null;
    let showsAllHosts = false;

    const where = () => {
      const section = sectionOf('privacy');
      return RAIL.some(([name]) => name === section) ? section : 'site';
    };
    const host = () => sectionOf('privacy');
    function ask() {
      switch (where()) {
        case 'site': send('site_report', { host: host() }); send('list_cookies', { site: host() }); break;
        case 'cookies': send('list_cookies'); break;
        default: send('privacy_report', { days: where() ? 90 : days });
      }
    }

    $('privacy-days').onclick = (e) => {
      const chosen = Number(e.target.closest('button')?.dataset.value);
      if (!chosen) return;
      days = chosen;
      store(REPORT_DAYS_KEY, days);
      showLevel($('privacy-days'), String(days));
      ask();
    };
    $('report-more').onclick = () => goTo('websites');
    $('websites-filter').addEventListener('input', renderWebsites);
    $('cookies-filter').addEventListener('input', renderCookieSites);

    /** A line with a bar as long as its share of the first. */
    const rank = (icon, name, about, parts, top, value, onclick, more) => h('li', null,
      h(onclick ? 'button' : 'div', { class: 'entry', type: onclick ? 'button' : null, onclick },
        icon, h('span', { class: 'text' }, h('span', null, name), h('span', { class: 'share', 'aria-hidden': 'true' }, ...parts.filter(([, n]) => n).map(([kind, n]) => h('i', { 'data-kind': kind, style: `width: ${n / top * 100}%` }))), about && h('small', null, about)),
        h('b', null, value)), more);
    const bare = (name) => name.replace(/^www\./, '');

    function drawWebsites(box, none, list) {
      const top = Math.max(1, ...list.map((s) => s.ads + s.trackers));
      renderList(box, list, (s) => `${s.host} ${s.ads} ${s.trackers} ${top}`, (s) => rank(siteIcon(`https://${s.host}`), bare(s.host), '',
        [['trackers', s.trackers], ['ads', s.ads]], top, number(s.ads + s.trackers), () => goTo(s.host)), { moves: false });
      none.hidden = list.length > 0;
    }
    function renderWebsites() {
      const matches = wordsIn($('websites-filter'));
      drawWebsites($('websites-list'), $('websites-none'), websites.filter((s) => matches(s.host)));
      emptyNote($('websites-none'), 'i-globe', websites.length ? 'No website matches that.' : 'Websites show up here once Shields stop something on them.');
    }

    const ADVICE = {
      shields_off: ['i-shield', () => 'Shields are off for all websites', () => 'Ads and trackers get through everywhere', 'Turn on', () => pushSettings({ shields_level: 'standard' })],
      foreign_cookies: ['i-cookie', () => 'Third-party cookies are allowed', (a) => `${plural(a.count, 'tracker', 'trackers')} came along this month. Without such cookies they cannot recognize you`, 'Block them', () => pushSettings({ block_third_party_cookies: true })],
      fingerprinting: ['i-eye', () => 'Fingerprinting is easy', (a) => `${plural(a.count, 'tracker', 'trackers')} came along this month. Noise makes this PC harder to recognize`, 'Add noise', () => pushSettings({ fingerprint_protection: true })],
      shields_up: ['i-shield', (a) => `Shields are off on ${bare(a.site)}`, () => 'The site may work with them by now', 'Turn on', (a) => send('set_site_shields', { domain: a.site, level: S.settings.shields_level })],
      strict: ['i-warning', (a) => `${bare(a.site)} tries hard to follow you`, (a) => `${number(a.count)} trackers stopped there this month. Strict also stops its reports to others`, 'Use Strict', (a) => send('set_site_shields', { domain: a.site, level: 'strict' })],
      old_permission: ['i-camera', (a) => `${hostOf(a.site)} may still ${PERMISSIONS[a.permission]?.[2] || `use: ${a.permission}`}`, (a) => `You were last there ${whenShort(a.count)}`, 'Take back', (a) => send('set_site_permission', { origin: a.site, kind: a.permission, allowed: null })],
    };
    function renderAdvice(list) {
      $('advice').hidden = !list.length;
      const done = (action) => (a) => { action(a); setTimeout(ask, 150); };
      renderList($('advice-list'), list, (a) => `${a.key} ${a.count}`, (a) => {
        const [icon, title, text, label, action] = ADVICE[a.kind];
        return h('li', null, h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg(icon)), h('span', { class: 'text' }, h('span', null, title(a)), h('small', null, text(a)))),
          textButton(label, () => done(action)(a), 'btn'), removeButton('Do not suggest this again', () => done(() => pushSettings({ declined_advice: [...(S.settings.declined_advice || []), a.key] }))(a)));
      });
    }

    function receive(e) {
      if (where() === 'websites') { websites = e.report.sites; renderWebsites(); return; }
      if (e.days !== days) return;
      drawAll(e.report.days, days);
      drawWebsites($('report-sites'), $('report-sites-none'), e.report.sites.slice(0, REPORT_ROWS));
      emptyNote($('report-sites-none'), 'i-globe', 'Nothing was stopped in this time.');
      const hosts = e.report.blocked.slice(0, REPORT_ROWS);
      const top = Math.max(1, ...hosts.map((b) => b.sites));
      renderList($('report-hosts'), hosts, (b) => `${b.host} ${b.sites} ${b.count} ${top}`, (b) => rank(siteIcon(`https://${b.host}`), b.host || 'In links', `Stopped ${plural(b.count, 'time', 'times')}`,
        [[b.is_ad ? 'ads' : 'trackers', b.sites]], top, plural(b.sites, 'site', 'sites')), { moves: false });
      $('report-hosts-none').hidden = hosts.length > 0;
      emptyNote($('report-hosts-none'), 'i-shield', 'Nobody was stopped in this time.');
      $('report-more').hidden = e.report.sites.length <= REPORT_ROWS;
      renderAdvice(e.advice);
    }

    // ---- One website

    const change = (what) => { send('set_site_shields', { domain: site.host, ...what }); ask(); };
    const drawSwitches = siteSwitches($('site-switches'), change);
    $('site-level').onclick = (e) => { const level = e.target.closest('button')?.dataset.value; if (level) change({ level }); };
    $('site-open').onclick = () => send('new_tab', { url: `https://${site.host}/` });
    $('site-hosts-more').onclick = () => { showsAllHosts = true; renderSiteHosts(); };
    confirmTwice($('site-data-delete'), 'Delete and sign out?', () => { send('delete_cookies', { site: site.host }); toast(`${bare(site.host)} starts afresh`); });
    confirmTwice($('site-report-forget'), 'Forget it now?', () => send('forget_report', { host: site.host }));

    function receiveSite(e) {
      if (e.host !== host()) return;
      if (site?.host !== e.host) showsAllHosts = false;
      site = e;
      const isUp = e.level !== 'off';
      setText($('site-name'), bare(e.host));
      $('site-icon').replaceChildren(siteIcon(`https://${e.host}`));
      setText($('site-visit'), S.isPrivate ? 'In this private window' : e.last_visit ? `You were last there ${whenShort(e.last_visit)}` : 'Not in your history');
      showLevel($('site-level'), e.level);
      drawSwitches(e.rule, isUp);
      drawSite(e.report.days, 30);
      renderSiteHosts();
      renderMay();
      $('site-report-forget').hidden = !e.report.days.length;
    }
    function renderSiteHosts() {
      const all = site.report.blocked;
      const list = showsAllHosts ? all : all.slice(0, REPORT_ROWS);
      const top = Math.max(1, ...all.map((b) => b.count));
      renderList($('site-hosts'), list, (b) => `${b.host} ${b.count} ${b.sites} ${top}`, (b) => rank(siteIcon(`https://${b.host}`), b.host || 'In links', b.sites > 1 ? `Also on ${plural(b.sites - 1, 'other website', 'other websites')} you opened` : 'Only here',
        [[b.is_ad ? 'ads' : 'trackers', b.count]], top, number(b.count)), { moves: false });
      $('site-hosts-card').hidden = !all.length;
      $('site-hosts-more').hidden = list.length === all.length;
    }
    function renderMay() {
      if (!site) return;
      const origin = S.permissions.find((p) => parseUrl(p.origin)?.hostname === site.host)?.origin || `https://${site.host}`;
      const list = Object.keys(PERMISSIONS).map((kind) => S.permissions.find((p) => p.origin === origin && p.kind === kind) || { origin, kind, allowed: null });
      renderList($('site-may'), list, (p) => `${p.origin} ${p.kind} ${p.allowed}`, (p) => h('li', null,
        h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg(PERMISSIONS[p.kind][0])), h('span', { class: 'text' }, h('span', null, PERMISSIONS[p.kind][1]))), permissionSelect(p)), { moves: false });
    }

    const lasts = (c) => {
      if (!c.expires_at) return 'until you close the browser';
      const left = Math.round((c.expires_at - Date.now() / 1000) / 86400);
      return left < 1 ? 'until tomorrow at most' : left < 60 ? `for ${plural(left, 'more day', 'more days')}` : `until ${new Date(c.expires_at * 1000).toLocaleDateString(undefined, { month: 'long', year: 'numeric' })}`;
    };
    function receiveCookies(e) {
      if (e.site !== host()) return;
      renderList($('site-cookies'), e.cookies, (c) => `${c.name} ${c.domain} ${c.path} ${c.expires_at}`, (c) => h('li', null,
        h('span', { class: 'entry' }, h('span', { class: 'icon' }, svg('i-cookie')), h('span', { class: 'text' }, h('span', null, c.name), h('small', null, `${c.domain.replace(/^\./, '')}, ${lasts(c)}${c.is_secure ? '' : ', also sent without encryption'}`))),
        removeButton(`Delete ${c.name}`, () => send('delete_cookies', { site: e.site, cookie: { name: c.name, domain: c.domain, path: c.path } }))));
      $('site-cookies-none').hidden = e.cookies.length > 0;
      emptyNote($('site-cookies-none'), 'i-cookie', 'No cookies.');
    }

    // ---- The cookies of all

    function receiveCookieSites(e) { cookieSites = e.sites; renderCookieSites(); }
    function renderCookieSites() {
      const matches = wordsIn($('cookies-filter'));
      const list = cookieSites.filter((c) => matches(c.site));
      renderList($('cookies-list'), list, (c) => `${c.site} ${c.count} ${c.kept}`, (c) => rank(siteIcon(`https://${c.site}`), c.site,
        c.kept ? `${number(c.kept)} stay when you close the browser` : 'Gone when you close the browser', [], 1, plural(c.count, 'cookie', 'cookies'), () => goTo(c.site),
        confirmTwice(textButton('Delete', () => {}), 'Sign out?', () => send('delete_cookies', { site: c.site }))), { moves: false });
      $('cookies-none').hidden = list.length > 0;
      emptyNote($('cookies-none'), 'i-cookie', cookieSites.length ? 'No website matches that.' : 'No website has stored a cookie.');
    }

    let isKept = null;
    function render() {
      const now = sectionOf('privacy');
      const part = where();
      for (const btn of $('privacy-rail').children) {
        const isHere = btn.dataset.section === (part === 'site' ? 'websites' : part);
        isHere ? btn.setAttribute('aria-current', 'page') : btn.removeAttribute('aria-current');
      }
      for (const name of ['overview', 'websites', 'cookies', 'site']) $(`privacy-${name}`).hidden = name !== (part || 'overview');
      const keeps = S.settings.keep_reports && !S.isPrivate;
      $('privacy-note').hidden = keeps || part === 'cookies';
      $('privacy-keep').hidden = S.isPrivate;
      setText($('privacy-note-text'), S.isPrivate ? 'Nothing you do in this private window is written into a report.' : 'No new reports are kept. What Shields stop is only counted.');
      showLevel($('privacy-days'), String(days));
      if (shown !== now || isKept !== keeps) {
        if (shown !== now) $('privacy-body').scrollTop = 0;
        shown = now;
        isKept = keeps;
        ask();
      }
    }
    return {
      opened: ask,
      closed() {
        shown = null;
        for (const box of ['websites-list', 'cookies-list', 'site-cookies', 'site-hosts']) $(box).replaceChildren();
        for (const box of ['websites-filter', 'cookies-filter']) $(box).value = '';
      },
      render, receive, receiveSite, receiveCookies, receiveCookieSites, renderMay,
    };
  };
