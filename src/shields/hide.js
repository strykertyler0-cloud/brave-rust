((selectors, isGeneric) => {
  // Hides the empty boxes that blocked ads leave behind. The rules stand in a style
  // sheet of their own, so nothing in the page is changed. `isGeneric` pages also say
  // which names they use, since most rules are about names that few pages have.
  const hide = (list) => {
    if (!list.length) return;
    const sheet = new CSSStyleSheet();
    const rule = (s) => `${s}{display:none!important}`;
    // One rule for all is the lightest. A selector that the engine does not know spoils
    // it, and then each gets its own.
    sheet.replaceSync(rule(list.join()));
    if (!sheet.cssRules.length) sheet.replaceSync(list.map(rule).join('\n'));
    document.adoptedStyleSheets.push(sheet);
  };
  hide(selectors);
  const { ipc } = window;
  if (!isGeneric || !ipc) return;

  const seen = new Set();
  let roots = [];
  let waiting = 0;
  const look = () => {
    waiting = 0;
    const names = { classes: [], ids: [] };
    const add = (list, kind, name) => {
      const key = kind + name;
      if (name && name.length < 100 && !seen.has(key) && seen.size < 20000) { seen.add(key); list.push(name); }
    };
    const note = (el) => {
      add(names.ids, '#', el.id);
      for (const name of el.classList) add(names.classes, '.', name);
    };
    for (const root of roots) {
      if (root.nodeType === 1) note(root);
      for (const el of root.querySelectorAll('[class],[id]')) note(el);
    }
    roots = [];
    if (names.classes.length || names.ids.length) ipc.postMessage(JSON.stringify({ hide: names }));
  };
  const plan = (delay) => { waiting ||= setTimeout(() => requestIdleCallback(look, { timeout: 500 }), delay); };
  const start = () => {
    roots = [document];
    look();
    new MutationObserver((changes) => {
      for (const { addedNodes } of changes) for (const node of addedNodes) if (node.nodeType === 1) roots.push(node);
      if (roots.length) plan(700);
    }).observe(document, { childList: true, subtree: true });
  };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', start, { once: true });
  else start();
})
