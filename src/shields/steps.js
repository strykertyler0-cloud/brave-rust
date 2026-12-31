((rules) => {
  // Rules that go by more than a selector: by the text in a box, by what is around it, or
  // by how it looks. Each is a list of steps, and what is left at the end is hidden,
  // restyled or removed.
  const fits = (text) => {
    const re = /^\/(.+)\/([imsu]*)$/s.exec(text);
    try { return re ? RegExp.prototype.test.bind(new RegExp(re[1], re[2])) : (s) => s.includes(text); }
    catch { return () => false; }
  };
  // `name: pattern` or `"name"="pattern"`.
  const pair = (text, sign) => {
    const at = text.indexOf(sign);
    const clean = (s) => s.trim().replace(/^(["'])(.*)\1$/s, '$2');
    return at < 0 ? [fits(clean(text)), () => true] : [clean(text.slice(0, at)), fits(clean(text.slice(at + 1)))];
  };
  const looks = (pseudo) => (text) => {
    const at = text.indexOf(':');
    const [name, wanted] = [text.slice(0, at).trim(), text.slice(at + 1).trim()];
    const is = /^\/.*\/[a-z]*$/.test(wanted) ? fits(wanted) : (s) => s === wanted;
    return (all) => all.filter((el) => is(getComputedStyle(el, pseudo).getPropertyValue(name)));
  };
  const steps = {
    'css-selector': (selector) => (all, isFirst) => {
      if (isFirst) return [...document.querySelectorAll(selector)];
      // What follows a step may go on from the box itself: ` > a`, ` + b`, `.c`.
      const isInner = /^\s*[>+~]/.test(selector);
      return all.flatMap((el) => {
        if (isInner) return el.parentElement ? [...el.parentElement.querySelectorAll(`:scope > :nth-child(${[...el.parentElement.children].indexOf(el) + 1})${selector}`)] : [];
        return /^\s/.test(selector) ? [...el.querySelectorAll(selector)] : el.matches(selector) ? [el] : [];
      });
    },
    'has-text': (text) => { const is = fits(text); return (all) => all.filter((el) => is(el.textContent)); },
    'min-text-length': (length) => (all) => all.filter((el) => el.textContent.length >= +length),
    'matches-path': (text) => { const is = fits(text); return (all) => (is(location.pathname + location.search) ? all : []); },
    'matches-attr': (text) => {
      const [name, is] = pair(text, '=');
      const named = typeof name === 'string' ? (n) => n === name : name;
      return (all) => all.filter((el) => [...el.attributes].some((a) => named(a.name) && is(a.value)));
    },
    'matches-css': looks(null),
    'matches-css-before': looks('::before'),
    'matches-css-after': looks('::after'),
    upward: (what) => (all) => all.map((el) => {
      if (!/^\d+$/.test(what)) return el.parentElement?.closest(what);
      for (let i = +what; i > 0 && el; i -= 1) el = el.parentElement;
      return el;
    }).filter(Boolean),
    xpath: (path) => (all, isFirst) => (isFirst ? [document] : all).flatMap((from) => {
      const found = document.evaluate(path, from, null, XPathResult.UNORDERED_NODE_SNAPSHOT_TYPE, null);
      return Array.from({ length: found.snapshotLength }, (_, i) => found.snapshotItem(i)).filter((n) => n.nodeType === 1);
    }),
  };
  const actions = {
    hide: () => (el) => el.style.setProperty('display', 'none', 'important'),
    remove: () => (el) => el.remove(),
    style: (text) => (el) => {
      for (const part of text.split(';')) {
        const at = part.indexOf(':');
        const [value, important] = part.slice(at + 1).trim().split(/\s*!\s*(?=important$)/);
        if (at > 0) el.style.setProperty(part.slice(0, at).trim(), value, important ?? '');
      }
    },
    'remove-attr': (name) => (el) => el.removeAttribute(name),
    'remove-class': (name) => (el) => el.classList.remove(name),
  };
  // `div:has-text(Ad):upward(2)` in its steps.
  const operator = /:(has-text|-abp-contains|upward|matches-path|matches-attr|matches-css(?:-before|-after)?|min-text-length|xpath)\(/y;
  const split = (text) => {
    const found = [];
    let [from, depth, quote] = [0, 0, ''];
    const plain = (until) => { const css = text.slice(from, until); if (css.trim()) found.push({ type: 'css-selector', arg: css }); };
    for (let i = 0; i < text.length; i += 1) {
      const c = text[i];
      if (c === '\\') { i += 1; continue; }
      if (quote) { if (c === quote) quote = ''; continue; }
      if (c === '"' || c === "'") { quote = c; continue; }
      if (c === '(' || c === '[') depth += 1;
      else if (c === ')' || c === ']') depth -= 1;
      operator.lastIndex = i;
      const named = c === ':' && depth === 0 ? operator.exec(text) : null;
      if (!named) continue;
      plain(i);
      const start = i + named[0].length;
      // A pattern may have brackets of its own.
      let end = start + (/^\/(?:\\.|\[(?:\\.|[^\]])*\]|[^/\\])+\/[a-z]*(?=\))/.exec(text.slice(start))?.[0].length ?? 0);
      for (let open = 0; end < text.length && (open > 0 || text[end] !== ')'); end += 1) {
        if (text[end] === '\\') end += 1;
        else if (text[end] === '(') open += 1;
        else if (text[end] === ')') open -= 1;
      }
      found.push({ type: named[1] === '-abp-contains' ? 'has-text' : named[1], arg: text.slice(start, end) });
      i = end;
      from = end + 1;
    }
    plain(text.length);
    return found;
  };
  const ready = rules.flatMap((rule) => {
    const { selector: written, action } = typeof rule === 'string' ? { selector: [{ arg: rule }] } : rule;
    const selector = written.flatMap(({ arg }) => split(arg));
    const plan = selector.map(({ type, arg }) => steps[type]?.(arg));
    const act = actions[action?.type ?? 'hide']?.(action?.arg);
    // Style alone is what style sheets are for, and they act before anything is drawn.
    if (selector.length === 1 && selector[0].type === 'css-selector' && action?.type === 'style') {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(`${selector[0].arg}{${action.arg}}`);
      document.adoptedStyleSheets.push(sheet);
      return [];
    }
    return act && plan.every(Boolean) ? [{ plan, act, done: new WeakSet() }] : [];
  });
  if (!ready.length) return;
  const look = () => {
    for (const { plan, act, done } of ready) {
      try {
        const found = plan.reduce((all, step, i) => (i && !all.length ? all : step(all, i === 0)), []);
        for (const el of found) if (!done.has(el)) { done.add(el); act(el); }
      } catch { /* a selector that the engine does not know */ }
    }
  };
  // Long pages change all the time. The more a look costs, the longer the next one waits.
  let isWaiting = false;
  let pause = 100;
  const plan = () => {
    if (isWaiting) return;
    isWaiting = true;
    setTimeout(() => {
      const from = performance.now();
      isWaiting = false;
      look();
      pause = Math.min(2000, Math.max(100, (performance.now() - from) * 20));
    }, pause);
  };
  const start = () => { look(); new MutationObserver(plan).observe(document, { childList: true, subtree: true }); };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', start, { once: true }); else start();
})
