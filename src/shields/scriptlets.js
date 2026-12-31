// What filter lists may ask for with `+js(name, …)`: small scripts that take ads out of a
// page where blocking addresses is not enough. All are written for this browser, after the
// documented behaviour of the names. Each part begins with `/// name, other names` and may
// be followed by `/// needs: …` and `/// trusted`. A trusted one only obeys the lists that
// are kept for blockers like this one. None of them puts code from a list into a page.

/// br-match.fn
function brMatch(text) {
  // '' fits everything, `/…/` is a pattern, a `!` in front turns it around.
  text = `${text ?? ''}`;
  const isNot = text.length > 1 && text[0] === '!';
  if (isNot) text = text.slice(1);
  const re = /^\/(.+)\/([gimsu]*)$/.exec(text);
  let test = (s) => s.includes(text);
  if (re) {
    try { const pattern = new RegExp(re[1], re[2].replace('g', '')); test = (s) => pattern.test(s); }
    catch { test = () => false; }
  }
  return (s) => test(`${s}`) !== isNot;
}

/// br-options.fn
function brOptions(rest) {
  const found = {};
  for (let i = 0; i + 1 < rest.length; i += 2) if (rest[i]) found[rest[i]] = rest[i + 1];
  return found;
}

/// br-abort.fn
function brAbort() {
  if (!brAbort.word) {
    brAbort.word = Math.random().toString(36).slice(2, 12);
    addEventListener('error', (e) => {
      if (`${e.message} ${e.error?.message}`.includes(brAbort.word)) { e.preventDefault(); e.stopImmediatePropagation(); }
    }, true);
  }
  throw new ReferenceError(brAbort.word);
}

/// br-chain.fn
function brChain(owner, chain, end) {
  // Calls `end(owner, name)` for `a.b.name`, now or as soon as the page has made `a.b`.
  const dot = chain.indexOf('.');
  if (dot < 0) { end(owner, chain); return; }
  const [name, rest] = [chain.slice(0, dot), chain.slice(dot + 1)];
  const isObject = (v) => (typeof v === 'object' && v !== null) || typeof v === 'function';
  let value = owner[name];
  if (isObject(value)) { brChain(value, rest, end); return; }
  const old = Object.getOwnPropertyDescriptor(owner, name);
  if (old && (!old.configurable || old.get || old.set)) return;
  Object.defineProperty(owner, name, {
    configurable: true,
    enumerable: true,
    get: () => value,
    set(v) { value = v; if (isObject(v)) brChain(v, rest, end); },
  });
}

/// br-wrap.fn
function brWrap(owner, name, apply) {
  // A proxy still looks like the engine's own function to the page.
  const inner = owner?.[name];
  if (typeof inner !== 'function') return;
  owner[name] = new Proxy(inner, { apply });
}

/// br-value.fn
function brValue(raw) {
  const noop = function () {};
  const values = {
    undefined, false: false, true: true, null: null, "''": '', '': '', emptyObj: {}, '{}': {}, emptyArr: [], '[]': [],
    noopFunc: noop, trueFunc: () => true, falseFunc: () => false, throwFunc: () => { throw ''; },
    noopCallbackFunc: () => noop, noopPromiseResolve: () => Promise.resolve(new Response()),
    noopPromiseReject: () => Promise.reject(), yes: 'yes', no: 'no', on: 'on', off: 'off',
  };
  if (Object.hasOwn(values, raw)) return { value: values[raw] };
  const number = Number(raw);
  return raw !== '' && Math.abs(number) <= 0x7fff ? { value: number } : null;
}

/// br-pin.fn
/// needs: br-chain.fn
function brPin(chain, value) {
  brChain(window, chain, (owner, name) => {
    const old = Object.getOwnPropertyDescriptor(owner, name);
    if (old && !old.configurable) { if (old.writable) owner[name] = value; return; }
    Object.defineProperty(owner, name, { configurable: false, enumerable: old?.enumerable ?? true, get: () => value, set() {} });
  });
}

/// br-when.fn
function brWhen(state, run) {
  if (/^\d+$/.test(state)) { setTimeout(run, +state); return; }
  const levels = { loading: 0, asap: 1, interactive: 1, end: 1, 2: 1, complete: 2, idle: 2, 3: 2 };
  const wanted = levels[state] ?? 0;
  const isDue = () => ({ loading: 0, interactive: 1, complete: 2 })[document.readyState] >= wanted;
  if (isDue()) { run(); return; }
  const look = () => { if (isDue()) { document.removeEventListener('readystatechange', look); run(); } };
  document.addEventListener('readystatechange', look);
}

/// br-follow.fn
/// needs: br-when.fn
function brFollow(run, behavior = '') {
  // Now, once the page is there, and with `stay` whenever it changes.
  const words = `${behavior}`.split(/\s+/);
  const start = () => {
    run();
    if (!words.includes('stay')) return;
    let isWaiting = false;
    new MutationObserver(() => {
      if (isWaiting) return;
      isWaiting = true;
      requestAnimationFrame(() => { isWaiting = false; run(); });
    }).observe(document, { subtree: true, childList: true, attributes: true, attributeFilter: ['class', 'href', 'style'] });
  };
  if (words.includes('asap')) run();
  brWhen(words.includes('complete') ? 'complete' : 'interactive', start);
}

/// br-request.fn
/// needs: br-match.fn
function brRequest(wanted) {
  // `text`, `/pattern/` or `method:GET url:/pattern/ body:text`: all of it has to fit.
  const tests = `${wanted ?? ''}`.trim().split(/\s+(?=[a-z]+:|$)/i).filter(Boolean).map((part) => {
    const named = /^(url|method|body|mode|credentials|referrer|headers):(.*)$/s.exec(part);
    return named ? [named[1], brMatch(named[2])] : ['url', brMatch(part)];
  });
  return (about) => tests.length > 0 && tests.every(([name, fits]) => fits(about[name] ?? ''));
}

/// br-fetch-info.fn
function brFetchInfo([what, init]) {
  const isRequest = what instanceof Request;
  const about = { url: isRequest ? what.url : `${what}`, method: 'GET' };
  for (const from of [isRequest ? what : null, init]) {
    if (!from) continue;
    for (const name of ['method', 'mode', 'credentials', 'referrer']) if (from[name]) about[name] = from[name];
  }
  if (typeof init?.body === 'string') about.body = init.body;
  try { about.url = new URL(about.url, document.baseURI).href; } catch { /* as it is */ }
  return about;
}

/// br-body.fn
function brBody(wanted) {
  const length = /^length:(\d+)(?:-(\d+))?$/.exec(wanted);
  if (length) return 'x'.repeat(Math.min(+length[2] || +length[1], 100000));
  return { emptyObj: '{}', emptyArr: '[]', true: 'true', false: 'false', emptyStr: '' }[wanted] ?? '';
}

/// br-answer.fn
function brAnswer(text, url, type = 'basic', from = null) {
  const answer = new Response(text, from ? { status: from.status, statusText: from.statusText, headers: from.headers } : { status: 200, statusText: 'OK' });
  Object.defineProperties(answer, { url: { value: url }, type: { value: type || 'basic' }, ok: { value: from?.ok ?? true } });
  return answer;
}

/// br-prune.fn
/// needs: br-match.fn
function brPrune(chains, needles, stack = '') {
  // Takes `a.[].b` out of data. `*` is any name, `[-]` and `{-}` the entry that has the rest.
  const list = (text) => `${text ?? ''}`.split(/\s+/).filter(Boolean).map((chain) => chain.split('.'));
  const has = (at, [name, ...rest]) => {
    if (at === null || typeof at !== 'object') return false;
    if (name === '[]' || name === '*' || name === '{}' || name === '[-]' || name === '{-}') return Object.values(at).some((v) => !rest.length || has(v, rest));
    return Object.hasOwn(at, name) && (!rest.length || has(at[name], rest));
  };
  const cut = (at, [name, ...rest]) => {
    if (at === null || typeof at !== 'object') return false;
    let any = false;
    if (name === '[-]' || name === '{-}') {
      for (const key of Object.keys(at).reverse()) {
        if (rest.length && !has(at[key], rest)) continue;
        if (Array.isArray(at)) at.splice(+key, 1); else delete at[key];
        any = true;
      }
      return any;
    }
    for (const key of name === '[]' || name === '*' || name === '{}' ? Object.keys(at) : [name]) {
      if (!Object.hasOwn(at, key)) continue;
      if (rest.length) any = cut(at[key], rest) || any;
      else { delete at[key]; any = true; }
    }
    return any;
  };
  const [wanted, required] = [list(chains), list(needles)];
  const inStack = stack ? brMatch(stack) : null;
  return (data) => {
    if (data === null || typeof data !== 'object' || !wanted.length) return false;
    if (required.length && !required.every((chain) => has(data, chain))) return false;
    if (inStack && !inStack(new Error().stack)) return false;
    let any = false;
    for (const chain of wanted) any = cut(data, chain) || any;
    return any;
  };
}

/// br-edit-fetch.fn
/// needs: br-wrap.fn, br-fetch-info.fn, br-answer.fn
function brEditFetch(fits, edit) {
  brWrap(window, 'fetch', (target, self, args) => {
    const asked = Reflect.apply(target, self, args);
    let isWanted = false;
    try { isWanted = fits(brFetchInfo(args)); } catch { /* not ours */ }
    if (!isWanted) return asked;
    return asked.then((response) => response.clone().text().then((text) => {
      const changed = edit(text);
      return changed === null || changed === text ? response : brAnswer(changed, response.url, response.type, response);
    }, () => response));
  });
}

/// br-edit-xhr.fn
function brEditXhr(fits, edit) {
  const about = new WeakMap();
  const Inner = window.XMLHttpRequest;
  window.XMLHttpRequest = class extends Inner {
    open(method, url, ...rest) {
      try { about.set(this, { method, url: new URL(url, document.baseURI).href }); } catch { about.delete(this); }
      return super.open(method, url, ...rest);
    }
    send(body) {
      const known = about.get(this);
      if (known && typeof body === 'string') known.body = body;
      return super.send(body);
    }
    brEdited(inner) {
      const known = about.get(this);
      if (!known || this.readyState !== 4) return inner;
      const isData = this.responseType === 'json';
      if (!isData && typeof inner !== 'string') return inner;
      if (known.from === inner) return known.to;
      let to = inner;
      try {
        if (fits(known)) {
          const text = isData ? JSON.stringify(inner) : inner;
          const changed = edit(text);
          if (changed !== null && changed !== text) to = isData ? JSON.parse(changed) : changed;
        }
      } catch { /* leave it */ }
      Object.assign(known, { from: inner, to });
      return to;
    }
    get response() { return this.brEdited(super.response); }
    get responseText() { return this.brEdited(super.responseText); }
  };
}

/// br-replace.fn
function brReplace(pattern, to) {
  const re = /^\/(.+)\/([gimsu]*)$/s.exec(pattern);
  if (pattern === '*') return () => to;
  const what = re ? new RegExp(re[1], re[2]) : pattern;
  return (text) => (re ? text.replace(what, to) : text.replaceAll(what, () => to));
}

/// br-timer.fn
/// needs: br-match.fn, br-wrap.fn
function brTimer(name, needle, delay, change) {
  const fits = brMatch(needle);
  const [, not, from, to] = /^(!?)(\d*)-?(\d*)$/.exec(delay) ?? [];
  const isDue = (ms) => {
    if (from === undefined || (from === '' && to === '')) return true;
    const isRange = `${delay}`.includes('-');
    return (isRange ? ms >= +from && (to === '' || ms <= +to) : ms === +from) !== (not === '!');
  };
  brWrap(window, name, (target, self, args) => {
    const [run, ms] = args;
    if (fits(typeof run === 'function' ? Function.prototype.toString.call(run) : run) && isDue(Math.floor(+ms || 0))) change(args);
    return Reflect.apply(target, self, args);
  });
}

/// set-constant.js, set.js
/// needs: br-value.fn, br-pin.fn, br-options.fn, br-when.fn
function brSetConstant(chain = '', raw = '', ...rest) {
  const found = brValue(raw);
  if (!chain || !found) return;
  const { runAt } = brOptions(rest);
  brWhen(runAt ?? rest[0] ?? '', () => brPin(chain, found.value));
}

/// trusted-set-constant.js, trusted-set.js
/// needs: br-value.fn, br-pin.fn
/// trusted
function brTrustedSet(chain = '', raw = '') {
  let found = brValue(raw);
  if (/^json:|^\{/.test(raw)) {
    try { const data = JSON.parse(raw.replace(/^json:/, '')); found = { value: raw[0] === '{' && Object.hasOwn(data, 'value') ? data.value : data }; } catch { return; }
  }
  if (chain && found) brPin(chain, found.value);
}

/// abort-on-property-read.js, aopr.js
/// needs: br-chain.fn, br-abort.fn
function brAbortRead(chain = '') {
  if (!chain) return;
  brChain(window, chain, (owner, name) => {
    const old = Object.getOwnPropertyDescriptor(owner, name);
    if (old && !old.configurable) return;
    Object.defineProperty(owner, name, { configurable: false, get: brAbort, set() {} });
  });
}

/// abort-on-property-write.js, aopw.js
/// needs: br-chain.fn, br-abort.fn
function brAbortWrite(chain = '') {
  if (!chain) return;
  brChain(window, chain, (owner, name) => {
    const old = Object.getOwnPropertyDescriptor(owner, name);
    if (old && !old.configurable) return;
    delete owner[name];
    Object.defineProperty(owner, name, { configurable: false, set: brAbort });
  });
}

/// br-guard.fn
/// needs: br-chain.fn
function brGuard(chain, check) {
  brChain(window, chain, (owner, name) => {
    const old = Object.getOwnPropertyDescriptor(owner, name);
    if (old && !old.configurable) return;
    let value = old?.get ? undefined : owner[name];
    Object.defineProperty(owner, name, {
      configurable: true,
      enumerable: old?.enumerable ?? false,
      get() { check(); return old?.get ? old.get.call(this) : value; },
      set(v) { check(); if (old?.set) old.set.call(this, v); else value = v; },
    });
  });
}

/// abort-current-script.js, acs.js, abort-current-inline-script.js, acis.js
/// needs: br-guard.fn, br-abort.fn, br-match.fn
function brAbortScript(chain = '', needle = '', context = '') {
  if (!chain) return;
  const [fits, comesFrom] = [brMatch(needle), brMatch(context)];
  const textOf = (script) => {
    if (script.textContent || !script.src.startsWith('data:')) return script.textContent;
    const [, isEncoded, data] = /^data:[^,]*?(;base64)?,(.*)$/s.exec(script.src) ?? [];
    try { return isEncoded ? atob(data) : decodeURIComponent(data); } catch { return ''; }
  };
  brGuard(chain, () => {
    const script = document.currentScript;
    if (!(script instanceof HTMLScriptElement)) return;
    if (context && !comesFrom(script.src)) return;
    if (fits(textOf(script))) brAbort();
  });
}

/// abort-on-stack-trace.js, aost.js
/// needs: br-guard.fn, br-abort.fn, br-match.fn
function brAbortStack(chain = '', needle = '') {
  if (!chain || !needle) return;
  const fits = brMatch(needle);
  const page = location.href.replace(/#.*$/, '');
  let isBusy = false;
  brGuard(chain, () => {
    if (isBusy) return;
    isBusy = true;
    const lines = (new Error().stack ?? '').split('\n').slice(3).map((line) => line.trim().replace(page, 'inlineScript').replace('<anonymous>', 'injectedScript'));
    isBusy = false;
    if (fits(lines.join('\n'))) brAbort();
  });
}

/// addEventListener-defuser.js, aeld.js, prevent-addEventListener.js
/// needs: br-match.fn, br-options.fn, br-wrap.fn, br-when.fn
function brNoListener(type = '', needle = '', ...rest) {
  if (!type && !needle) return;
  const { elements, runAt } = brOptions(rest);
  const [isType, fits] = [brMatch(type), brMatch(needle)];
  const isTarget = (self) => {
    if (!elements) return true;
    if (elements === 'window') return self === window;
    if (elements === 'document') return self === document;
    return self instanceof Element && self.matches(elements);
  };
  brWhen(runAt ?? '', () => brWrap(EventTarget.prototype, 'addEventListener', (target, self, args) => {
    const [name, run] = args;
    let isHit = false;
    try {
      const code = typeof run === 'function' ? Function.prototype.toString.call(run) : Function.prototype.toString.call(run?.handleEvent);
      isHit = isType(name) && fits(code) && isTarget(self ?? window);
    } catch { /* not a listener */ }
    return isHit ? undefined : Reflect.apply(target, self, args);
  }));
}

/// no-setTimeout-if.js, nostif.js, prevent-setTimeout.js, setTimeout-defuser.js
/// needs: br-timer.fn
function brNoTimeout(needle = '', delay = '') {
  if (needle || delay) brTimer('setTimeout', needle, delay, (args) => { args[0] = function () {}; });
}

/// no-setInterval-if.js, nosiif.js, prevent-setInterval.js, setInterval-defuser.js
/// needs: br-timer.fn
function brNoInterval(needle = '', delay = '') {
  if (needle || delay) brTimer('setInterval', needle, delay, (args) => { args[0] = function () {}; });
}

/// prevent-requestAnimationFrame.js, no-requestAnimationFrame-if.js, norafif.js
/// needs: br-match.fn, br-wrap.fn
function brNoFrame(needle = '') {
  if (!needle) return;
  const fits = brMatch(needle);
  brWrap(window, 'requestAnimationFrame', (target, self, args) => {
    if (typeof args[0] === 'function' && fits(Function.prototype.toString.call(args[0]))) args[0] = function () {};
    return Reflect.apply(target, self, args);
  });
}

/// br-hurry.fn
/// needs: br-timer.fn
function brHurry(name, needle, delay, boost) {
  const factor = Math.min(Math.max(Number.parseFloat(boost) || 0.05, 0.001), 50);
  brTimer(name, needle, delay === '*' ? '' : delay || '1000', (args) => { args[1] = +args[1] * factor; });
}

/// adjust-setTimeout.js, nano-setTimeout-booster.js, nano-stb.js
/// needs: br-hurry.fn
function brHurryTimeout(needle = '', delay = '', boost = '') { brHurry('setTimeout', needle, delay, boost); }

/// adjust-setInterval.js, nano-setInterval-booster.js, nano-sib.js
/// needs: br-hurry.fn
function brHurryInterval(needle = '', delay = '', boost = '') { brHurry('setInterval', needle, delay, boost); }

/// noeval-if.js, prevent-eval-if.js
/// needs: br-match.fn, br-wrap.fn
function brNoEvalIf(needle = '') {
  if (!needle) return;
  const fits = brMatch(needle);
  brWrap(window, 'eval', (target, self, args) => (fits(args[0]) ? undefined : Reflect.apply(target, self, args)));
}

/// noeval.js, silent-noeval.js
/// needs: br-wrap.fn
function brNoEval() { brWrap(window, 'eval', () => undefined); }

/// no-fetch-if.js, prevent-fetch.js, trusted-prevent-fetch.js
/// needs: br-wrap.fn, br-request.fn, br-fetch-info.fn, br-body.fn, br-answer.fn
function brNoFetch(wanted = '', body = '', type = '') {
  if (!wanted) return;
  const fits = brRequest(wanted);
  brWrap(window, 'fetch', (target, self, args) => {
    let about = null;
    try { about = brFetchInfo(args); } catch { /* let the engine complain */ }
    if (!about || !fits(about)) return Reflect.apply(target, self, args);
    return Promise.resolve(brAnswer(brBody(body), about.url, /^[a-z]+$/.test(type) ? type : 'basic'));
  });
}

/// no-xhr-if.js, prevent-xhr.js, trusted-prevent-xhr.js
/// needs: br-request.fn, br-body.fn
function brNoXhr(wanted = '', body = '') {
  if (!wanted) return;
  const fits = brRequest(wanted);
  const about = new WeakMap();
  const Inner = window.XMLHttpRequest;
  window.XMLHttpRequest = class extends Inner {
    open(method, url, ...rest) {
      about.delete(this);
      try { about.set(this, { method, url: new URL(url, document.baseURI).href }); } catch { /* let the engine complain */ }
      return super.open(method, url, ...rest);
    }
    send(sent) {
      const known = about.get(this);
      if (known && typeof sent === 'string') known.body = sent;
      if (!known || !fits(known)) return super.send(sent);
      const text = brBody(body);
      const { responseType } = this;
      let response = text;
      if (responseType === 'json') { try { response = JSON.parse(text); } catch { response = null; } }
      if (responseType === 'arraybuffer') response = new TextEncoder().encode(text).buffer;
      if (responseType === 'blob') response = new Blob([text]);
      if (responseType === 'document') response = new DOMParser().parseFromString(text, 'text/html');
      const values = { readyState: 4, status: 200, statusText: 'OK', responseURL: known.url, response };
      if (responseType === '' || responseType === 'text') values.responseText = text;
      setTimeout(() => {
        for (const [name, value] of Object.entries(values)) Object.defineProperty(this, name, { value, configurable: true });
        for (const name of ['readystatechange', 'load', 'loadend']) this.dispatchEvent(name === 'readystatechange' ? new Event(name) : new ProgressEvent(name));
      }, 1);
      return undefined;
    }
  };
}

/// window-open-defuser.js, nowoif.js, prevent-window-open.js, no-window-open-if.js
/// needs: br-match.fn, br-wrap.fn
function brNoWindow(pattern = '', delay = '', decoy = '') {
  // The first forms of this one put `1` or `0` and then the pattern.
  if (pattern === '1' || pattern === '0') { pattern = `${pattern === '0' ? '!' : ''}${delay}`; delay = ''; }
  const fits = brMatch(pattern);
  brWrap(window, 'open', (target, self, args) => {
    if (!fits(args.join(' '))) return Reflect.apply(target, self, args);
    if (decoy === 'blank') return Reflect.apply(target, self, ['about:blank', ...args.slice(1)]);
    // A frame that is not shown looks like a window that opened.
    const frame = document.createElement('iframe');
    frame.style.cssText = 'display:none!important';
    (document.body ?? document.documentElement)?.append(frame);
    const opened = frame.contentWindow;
    setTimeout(() => frame.remove(), Math.max(1, Math.min(+delay || 1, 60)) * 1000);
    if (!opened) return null;
    return new Proxy(opened, {
      get(from, name) {
        if (name === 'closed') return false;
        if (name === 'opener') return window;
        const value = Reflect.get(from, name);
        return typeof value === 'function' ? (...with_) => { try { return value.apply(from, with_); } catch { return undefined; } } : value;
      },
      set: () => true,
    });
  });
}

/// remove-node-text.js, rmnt.js
/// needs: br-match.fn, br-options.fn
function brNoText(name = '', needle = '', ...rest) {
  if (!name || !needle) return;
  const { excludes, condition, sedCount } = brOptions(rest);
  const fits = brMatch(needle);
  const isExcluded = excludes ? brMatch(excludes) : () => false;
  const isMeant = brMatch(condition ?? '');
  const isNamed = brMatch(name.startsWith('/') ? name : `/^${name.replace(/[^\w#-]/g, '')}$/i`);
  let left = +sedCount || Infinity;
  const look = (node) => {
    if (left <= 0 || !isNamed(node.nodeName)) return;
    const text = node.textContent;
    if (!text || !fits(text) || !isMeant(text) || isExcluded(text)) return;
    node.textContent = '';
    left -= 1;
  };
  const visit = (node) => {
    look(node);
    if (node.nodeType === 1 && node.firstElementChild) for (const inner of node.querySelectorAll('*')) look(inner);
    if (node.nodeType === 3 && node.parentNode) look(node.parentNode);
  };
  if (document.documentElement) visit(document.documentElement);
  const watcher = new MutationObserver((changes) => {
    for (const { addedNodes } of changes) for (const node of addedNodes) visit(node);
    if (left <= 0) watcher.disconnect();
  });
  watcher.observe(document, { childList: true, subtree: true });
}

/// remove-attr.js, ra.js
/// needs: br-follow.fn
function brNoAttribute(names = '', selector = '', behavior = '') {
  const list = names.split(/\s*\|\s*/).filter(Boolean);
  if (!list.length) return;
  const where = selector || list.map((name) => `[${CSS.escape(name)}]`).join();
  brFollow(() => { for (const el of document.querySelectorAll(where)) for (const name of list) el.removeAttribute(name); }, behavior);
}

/// remove-class.js, rc.js
/// needs: br-follow.fn
function brNoClass(names = '', selector = '', behavior = '') {
  const list = names.split(/\s*\|\s*/).filter(Boolean);
  if (!list.length) return;
  const where = selector || list.map((name) => `.${CSS.escape(name)}`).join();
  brFollow(() => { for (const el of document.querySelectorAll(where)) el.classList.remove(...list); }, behavior);
}

/// json-prune.js
/// needs: br-prune.fn, br-wrap.fn
function brJsonPrune(chains = '', needles = '', stack = '') {
  if (!chains) return;
  const prune = brPrune(chains, needles, stack);
  brWrap(JSON, 'parse', (target, self, args) => { const data = Reflect.apply(target, self, args); prune(data); return data; });
  brWrap(Response.prototype, 'json', (target, self, args) => Reflect.apply(target, self, args).then((data) => { prune(data); return data; }));
}

/// json-prune-fetch-response.js
/// needs: br-prune.fn, br-options.fn, br-request.fn, br-edit-fetch.fn
function brJsonPruneFetch(chains = '', needles = '', ...rest) {
  if (!chains) return;
  const { propsToMatch, stackToMatch } = brOptions(rest);
  const prune = brPrune(chains, needles, stackToMatch);
  brEditFetch(propsToMatch ? brRequest(propsToMatch) : () => true, (text) => {
    if (!/^\s*[[{]/.test(text)) return null;
    try { const data = JSON.parse(text); return prune(data) ? JSON.stringify(data) : null; } catch { return null; }
  });
}

/// json-prune-xhr-response.js
/// needs: br-prune.fn, br-options.fn, br-request.fn, br-edit-xhr.fn
function brJsonPruneXhr(chains = '', needles = '', ...rest) {
  if (!chains) return;
  const { propsToMatch, stackToMatch } = brOptions(rest);
  const prune = brPrune(chains, needles, stackToMatch);
  brEditXhr(propsToMatch ? brRequest(propsToMatch) : () => true, (text) => {
    if (!/^\s*[[{]/.test(text)) return null;
    try { const data = JSON.parse(text); return prune(data) ? JSON.stringify(data) : null; } catch { return null; }
  });
}

/// trusted-replace-fetch-response.js, trusted-rpfr.js
/// needs: br-replace.fn, br-request.fn, br-edit-fetch.fn
/// trusted
function brReplaceFetch(pattern = '', to = '', wanted = '') {
  if (pattern) brEditFetch(wanted ? brRequest(wanted) : () => true, brReplace(pattern, to));
}

/// trusted-replace-xhr-response.js
/// needs: br-replace.fn, br-request.fn, br-edit-xhr.fn
/// trusted
function brReplaceXhr(pattern = '', to = '', wanted = '') {
  if (pattern) brEditXhr(wanted ? brRequest(wanted) : () => true, brReplace(pattern, to));
}

/// trusted-replace-argument.js
/// needs: br-chain.fn, br-wrap.fn, br-value.fn, br-match.fn, br-options.fn
/// trusted
function brReplaceArgument(chain = '', position = '', raw = '', ...rest) {
  let found = brValue(raw);
  if (raw.startsWith('json:')) { try { found = { value: JSON.parse(raw.slice(5)) }; } catch { return; } }
  // Text that would run as a program stays out, whoever asks for it.
  if (!chain || !found || (typeof found.value === 'string' && /^(eval|Function|setTimeout|setInterval)$/.test(chain))) return;
  const fits = brMatch(brOptions(rest).condition ?? '');
  brChain(window, chain, (owner, name) => brWrap(owner, name, (target, self, args) => {
    const at = +position < 0 ? args.length + +position : +position;
    const now = args[at];
    let text = '';
    try { text = typeof now === 'function' ? Function.prototype.toString.call(now) : typeof now === 'object' ? JSON.stringify(now) : `${now}`; } catch { /* unknown */ }
    if (fits(text)) args[at] = found.value;
    return Reflect.apply(target, self, args);
  }));
}

/// br-store.fn
/// needs: br-match.fn
function brStore(kind, key, value) {
  let store;
  try { store = window[kind]; } catch { return; }
  if (value === '$remove$') {
    const fits = key.startsWith('/') ? brMatch(key) : (name) => name === key;
    for (const name of Object.keys(store)) if (fits(name)) store.removeItem(name);
    return;
  }
  try { store.setItem(key, value); } catch { /* full or closed */ }
}

/// br-harmless.fn
function brHarmless(value) {
  const words = ['', 'undefined', 'null', 'true', 'false', 'yes', 'no', 'on', 'off', 'ok', 'accept', 'accepted', 'accepts', 'reject', 'rejected', 'allow', 'allowed', 'deny', 'denied', 'necessary', 'required', 'essential', 'hide', 'hidden', 'dismiss', 'dismissed', 'closed', 'done', 'none', 'enabled', 'disabled', '{}', '[]', '""', '$remove$'];
  const known = { emptyArr: '[]', emptyObj: '{}', emptyStr: '' };
  value = known[value] ?? value;
  return words.includes(value.toLowerCase()) || /^\d{1,5}$/.test(value) ? value : null;
}

/// set-local-storage-item.js
/// needs: br-store.fn, br-harmless.fn
function brSetLocal(key = '', value = '') { const to = brHarmless(value); if (key && to !== null) brStore('localStorage', key, to); }

/// set-session-storage-item.js
/// needs: br-store.fn, br-harmless.fn
function brSetSession(key = '', value = '') { const to = brHarmless(value); if (key && to !== null) brStore('sessionStorage', key, to); }

/// br-time.fn
function brTime(value) { return value.replaceAll('$now$', `${Date.now()}`).replaceAll('$currentDate$', `${new Date()}`).replaceAll('$currentISODate$', new Date().toISOString()); }

/// trusted-set-local-storage-item.js
/// needs: br-store.fn, br-time.fn
/// trusted
function brTrustedLocal(key = '', value = '') { if (key) brStore('localStorage', key, brTime(value)); }

/// br-cookie.fn
function brCookie(name, value, path, seconds) {
  const clean = (text) => (/[;\s]/.test(text) ? encodeURIComponent(text) : text);
  document.cookie = `${clean(name)}=${clean(value)}; path=${path === 'none' ? location.pathname : '/'}${seconds ? `; max-age=${seconds}` : ''}`;
}

/// set-cookie.js
/// needs: br-cookie.fn, br-harmless.fn
function brSetCookie(name = '', value = '', path = '') { const to = brHarmless(value); if (name && to !== null) brCookie(name, to, path, 0); }

/// trusted-set-cookie.js
/// needs: br-cookie.fn, br-time.fn
/// trusted
function brTrustedCookie(name = '', value = '', lasts = '', path = '') {
  if (name) brCookie(name, brTime(value), path, { '1day': 86400, '1year': 31536000 }[lasts] ?? (+lasts || 0));
}

/// remove-cookie.js, cookie-remover.js
/// needs: br-match.fn, br-options.fn
function brNoCookie(needle = '', ...rest) {
  if (!needle) return;
  const fits = needle.startsWith('/') ? brMatch(needle) : (name) => name === needle;
  const { when } = brOptions(rest);
  const clear = () => {
    for (const part of document.cookie.split(';')) {
      const name = part.split('=')[0].trim();
      if (!name || !fits(name)) continue;
      const labels = location.hostname.split('.');
      const places = ['', ...labels.map((_, i) => `; domain=${labels.slice(i).join('.')}`)];
      for (const at of places) for (const path of ['/', location.pathname]) document.cookie = `${name}=; path=${path}${at}; max-age=0`;
    }
  };
  clear();
  addEventListener('load', clear, { once: true });
  addEventListener('beforeunload', clear);
  for (const type of `${when ?? ''}`.split(/\s+/)) if (type === 'scroll' || type === 'keydown') document.addEventListener(type, clear, { passive: true, capture: true });
}

/// href-sanitizer.js
/// needs: br-follow.fn
function brCleanLinks(selector = '', source = '') {
  selector = selector.replace(/^(['"])(.*)\1$/s, '$2');
  if (!selector) return;
  const [first, ...steps] = source.split(/\s+(?=-)/);
  const read = (el) => {
    let found = '';
    if (!first || first === 'text') found = el.textContent.trim();
    else if (first.startsWith('?')) found = new URL(el.href, document.baseURI).searchParams.get(first.slice(1)) ?? '';
    else if (first.startsWith('[')) found = el.getAttribute(first.slice(1, -1)) ?? '';
    else if (first.startsWith('/')) found = new RegExp(first.replace(/^\/|\/$/g, '')).exec(el.href)?.[1] ?? '';
    for (const step of steps) {
      if (step === '-base64') found = atob(found);
      else if (step === '-uricomponent') found = decodeURIComponent(found);
      else if (step === '-https') found = found.replace(/^http:/, 'https:');
      else return '';
    }
    return found;
  };
  brFollow(() => {
    for (const el of document.querySelectorAll(selector)) {
      if (el.localName !== 'a') continue;
      try {
        const to = new URL(read(el));
        if ((to.protocol === 'https:' || to.protocol === 'http:') && to.href !== el.href) el.href = to.href;
      } catch { /* leave the link */ }
    }
  }, 'stay');
}

/// nowebrtc.js
function brNoCalls() {
  const none = new Proxy(function () {}, { construct: () => ({ close() {}, createDataChannel() {}, createOffer: () => Promise.resolve({}), setLocalDescription: () => Promise.resolve(), setRemoteDescription: () => Promise.resolve(), addEventListener() {} }) });
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection']) if (name in window) window[name] = none;
}
