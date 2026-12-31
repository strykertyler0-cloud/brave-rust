(() => {
  // For pages that ask whether ads are blocked: they are told no.
  class None { constructor() { return new Proxy(this, { get: (_, name) => { if (name === 'onNotDetected' || name === 'on') return (a, b) => { const run = b ?? a; if (a !== true && typeof run === 'function') setTimeout(run, 1); return this; }; return name === 'then' ? undefined : () => this; } }); } }
  for (const name of ['FuckAdBlock', 'BlockAdBlock', 'SniffAdBlock']) window[name] = None;
  for (const name of ['fuckAdBlock', 'blockAdBlock', 'sniffAdBlock']) window[name] = new None();
})();
