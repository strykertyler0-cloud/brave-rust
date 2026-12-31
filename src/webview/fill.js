((origin, username, password, isNew) => {
  if (location.origin !== origin) return;
  const visible = (el) => el.getClientRects().length > 0;
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  const put = (el, value) => {
    el.focus();
    setter.call(el, value);
    el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertReplacementText' }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  // Many sites build their forms out of parts that keep their insides to themselves.
  const fields = (within) => [...within.querySelectorAll('*')].flatMap((el) => (el instanceof HTMLInputElement ? [el] : el.shadowRoot ? fields(el.shadowRoot) : []));
  const inputs = fields(document).filter(visible);
  const isUser = (el) => ['', 'text', 'email', 'tel'].includes(el.getAttribute('type') || '');
  const looksLikeUser = (el) => isUser(el) && /user|email|login|account|identifier/i.test(`${el.autocomplete} ${el.name} ${el.id} ${el.type}`);
  if (isNew) {
    const all = inputs.filter((el) => el.type === 'password' && el.autocomplete !== 'current-password');
    const marked = all.filter((el) => el.autocomplete === 'new-password');
    // Three without a mark: the current one, the new one and the new one again.
    for (const el of marked.length ? marked : all.slice(all.length > 2 ? 1 : 0)) put(el, password);
    return;
  }
  const pass = inputs.find((el) => el.type === 'password' && el.autocomplete !== 'new-password');
  const user = pass
    ? inputs.slice(0, inputs.indexOf(pass)).reverse().find((el) => isUser(el) && (!pass.form || el.form === pass.form))
    : inputs.find(looksLikeUser);
  if (user && username) put(user, username);
  if (pass) put(pass, password);
})
