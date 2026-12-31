(() => {
  // Tells the browser when the user is in a login field and which login they sent,
  // so it can offer to fill or save it. It never receives saved passwords.
  if (!window.ipc || !/^https?:$/.test(location.protocol)) return;
  const post = window.ipc.postMessage.bind(window.ipc);
  const send = (login) => post(JSON.stringify({ login }));
  const visible = (el) => el.getClientRects().length > 0;
  // Many sites build their forms out of parts that keep their insides to themselves.
  const inputs = (scope) => [...scope.querySelectorAll('*')].flatMap((el) => (el instanceof HTMLInputElement ? [el] : el.shadowRoot ? inputs(el.shadowRoot) : []));
  const passwords = (all) => all.filter((el) => el.type === 'password' && visible(el));
  const isUser = (el) => el.matches('input:not([type]),input[type=text],input[type=email],input[type=tel]');
  const looksLikeUser = (el) => /user|email|login|account|identifier/i.test(`${el.autocomplete} ${el.name} ${el.id} ${el.type}`);
  const scopeOf = (el) => el.form || el.closest('form') || document;

  const userOf = (pass, all) => {
    const before = all.slice(0, all.indexOf(pass)).reverse().filter(isUser);
    return before.find((el) => visible(el) && el.value) || before.find(looksLikeUser);
  };
  /** Whether the form asks for a password that does not exist yet. */
  const isNew = (pass, all) => {
    if (pass.autocomplete === 'new-password') return true;
    if (pass.autocomplete === 'current-password') return false;
    const several = passwords(all);
    if (several.length > 1) return several.length === 2 ? several.every((p) => p.autocomplete !== 'current-password') : several.indexOf(pass) > 0;
    const { form } = pass;
    return /sign.?up|regist|create.?account|new.?pass/i.test(`${pass.name} ${pass.id} ${form?.id || ''} ${form?.getAttribute('name') || ''} ${form?.getAttribute('action') || ''}`);
  };

  const target = (e) => e.composedPath()[0];

  addEventListener('focusin', (e) => {
    const el = target(e);
    if (!(el instanceof HTMLInputElement)) return;
    const isPassword = el.type === 'password';
    if (!isPassword && !(isUser(el) && looksLikeUser(el))) return;
    const r = el.getBoundingClientRect();
    const field = { x: r.x, y: r.y, w: r.width, h: r.height };
    const all = isPassword ? inputs(scopeOf(el)) : [];
    if (isPassword && isNew(el, all)) send({ field, is_new: true, most: el.maxLength > 0 ? el.maxLength : null, name: userOf(el, all)?.value.trim() || '' });
    else send({ field });
  }, true);
  addEventListener('focusout', (e) => { if (target(e) instanceof HTMLInputElement) send({ field: null }); }, true);

  let sent = null;
  const remember = (scope) => {
    const all = inputs(scope);
    const filled = passwords(all).filter((p) => p.value);
    if (!filled.length) {
      // Many sites ask for the name first and for the password on the next page.
      const name = all.find((el) => isUser(el) && visible(el) && looksLikeUser(el) && el.value.trim());
      if (name) send({ first_step: name.value.trim() });
      return;
    }
    // When changing a password the new one comes after the current one.
    const pass = filled.find((p) => p.autocomplete === 'new-password') || (filled.length > 1 ? filled[1] : filled[0]);
    sent = { username: userOf(filled[0], all)?.value.trim() || '', password: pass.value, at: Date.now() };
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
      else if (!passwords(inputs(document)).length) { clearInterval(timer); report(); }
    }, 500);
  };
  const attempt = (scope) => {
    remember(scope);
    if (!sent) return;
    send({ tried: { username: sent.username, password: sent.password } });
    watch();
  };
  addEventListener('submit', (e) => attempt(target(e)), true);
  addEventListener('keydown', (e) => {
    const el = target(e);
    if (e.key === 'Enter' && el instanceof HTMLInputElement) attempt(scopeOf(el));
  }, true);
  addEventListener('click', (e) => {
    const button = e.composedPath().find((n) => n instanceof Element && n.matches('button,input[type=submit],[role=button]'));
    if (button) attempt(scopeOf(button));
  }, true);
  addEventListener('pagehide', report);
})();
