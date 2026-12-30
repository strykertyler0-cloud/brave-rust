(() => {
  // Tells the browser when the user is in a login field and which login they sent,
  // so it can offer to fill or save it. It never receives saved passwords.
  if (!window.ipc || !/^https?:$/.test(location.protocol)) return;
  const post = window.ipc.postMessage.bind(window.ipc);
  const send = (login) => post(JSON.stringify({ login }));
  const visible = (el) => el.getClientRects().length > 0;
  const passwords = (scope) => [...scope.querySelectorAll('input[type=password]')].filter(visible);
  const isUser = (el) => el.matches('input:not([type]),input[type=text],input[type=email],input[type=tel]');
  const looksLikeUser = (el) => /user|email|login|account/i.test(`${el.autocomplete} ${el.name} ${el.id} ${el.type}`);

  const userOf = (pass) => {
    const scope = pass.form || document;
    const all = [...scope.querySelectorAll('input')];
    const before = all.slice(0, all.indexOf(pass)).reverse().filter(isUser);
    return before.find(visible) || before.find(looksLikeUser);
  };

  const target = (e) => e.composedPath()[0];

  addEventListener('focusin', (e) => {
    const el = target(e);
    if (!(el instanceof HTMLInputElement) || el.autocomplete === 'new-password') return;
    const isLogin = el.type === 'password' || (isUser(el) && looksLikeUser(el));
    if (!isLogin) return;
    const r = el.getBoundingClientRect();
    send({ field: { x: r.x, y: r.y, w: r.width, h: r.height } });
  }, true);
  addEventListener('focusout', (e) => { if (target(e) instanceof HTMLInputElement) send({ field: null }); }, true);

  let sent = null;
  const remember = (scope) => {
    const filled = passwords(scope).filter((p) => p.value);
    if (!filled.length) return;
    // When changing a password the new one comes after the current one.
    const pass = filled.find((p) => p.autocomplete === 'new-password') || (filled.length > 1 ? filled[1] : filled[0]);
    sent = { username: userOf(filled[0])?.value.trim() || '', password: pass.value, at: Date.now() };
  };
  const report = () => {
    if (sent && Date.now() - sent.at < 10000) send({ username: sent.username, password: sent.password });
    sent = null;
  };
  // A login worked when its form goes away, by leaving the page or without.
  const watch = () => {
    let checks = 0;
    const timer = setInterval(() => {
      if (!sent || ++checks > 18) clearInterval(timer);
      else if (!passwords(document).length) { clearInterval(timer); report(); }
    }, 500);
  };
  addEventListener('submit', (e) => { remember(target(e)); watch(); }, true);
  addEventListener('keydown', (e) => {
    const el = target(e);
    if (e.key === 'Enter' && el instanceof HTMLInputElement) { remember(el.form || document); watch(); }
  }, true);
  addEventListener('click', (e) => {
    const button = e.composedPath().find((n) => n instanceof Element && n.matches('button,input[type=submit],[role=button]'));
    if (button) { remember(button.closest('form') || document); watch(); }
  }, true);
  addEventListener('pagehide', report);
})();
