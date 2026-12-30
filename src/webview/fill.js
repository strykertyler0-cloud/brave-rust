((origin, username, password) => {
  if (location.origin !== origin) return;
  const visible = (el) => el.getClientRects().length > 0;
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
  const put = (el, value) => {
    el.focus();
    setter.call(el, value);
    el.dispatchEvent(new InputEvent('input', { bubbles: true, inputType: 'insertReplacementText' }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  const inputs = [...document.querySelectorAll('input')].filter(visible);
  const isUser = (el) => ['', 'text', 'email', 'tel'].includes(el.getAttribute('type') || '');
  const pass = inputs.find((el) => el.type === 'password' && el.autocomplete !== 'new-password');
  const user = pass
    ? inputs.slice(0, inputs.indexOf(pass)).reverse().find((el) => isUser(el) && (!pass.form || el.form === pass.form))
    : inputs.find((el) => isUser(el) && /user|email|login|account/i.test(`${el.autocomplete} ${el.name} ${el.id} ${el.type}`));
  if (user && username) put(user, username);
  if (pass) put(pass, password);
})
