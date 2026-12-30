((salt, base, levels, protect, gpc) => {
  // Adds a little noise to what pages can read back from drawings and sound, different
  // for every site and session, so that those readings cannot be used to follow you.
  // It does not make you anonymous: your address, screen, language and logins remain.
  // Nothing runs until a page reads such a value; the changes cannot be seen or heard.
  const { apply } = Reflect;
  const { defineProperty, getOwnPropertyDescriptor } = Object;

  // Pages can print a function to see whether it was replaced. Answer for the original.
  const originals = new WeakMap();
  const print = Function.prototype.toString;
  const stand = (fn, traps) => {
    const proxy = new Proxy(fn, traps);
    originals.set(proxy, fn);
    return proxy;
  };
  const patchPrint = () => {
    const d = getOwnPropertyDescriptor(Function.prototype, 'toString');
    d.value = stand(print, { apply: (fn, self, args) => apply(fn, originals.get(self) ?? self, args) });
    defineProperty(Function.prototype, 'toString', d);
  };

  if (gpc && !('globalPrivacyControl' in Navigator.prototype)) {
    const like = getOwnPropertyDescriptor(Navigator.prototype, 'webdriver').get;
    const get = stand(like, { apply: (fn, self, args) => { apply(fn, self, args); return true; } });
    defineProperty(Navigator.prototype, 'globalPrivacyControl', { get, set: undefined, enumerable: true, configurable: true });
  }

  const parents = location.ancestorOrigins;
  let host = location.hostname;
  // Frames share the identity of the site in the address bar.
  if (parents && parents.length) try { host = new URL(parents[parents.length - 1]).hostname; } catch { /* opaque origin */ }
  const level = Object.hasOwn(levels, host) ? levels[host] : base;
  if (!protect || !level) { if (gpc) patchPrint(); return; }

  let seed = 2166136261;
  for (const c of salt + host) seed = Math.imul(seed ^ c.charCodeAt(0), 16777619);
  const random = (extra) => {
    let a = seed ^ extra;
    return () => {
      a = (a + 0x6d2b79f5) | 0;
      let t = Math.imul(a ^ (a >>> 15), 1 | a);
      t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  };

  /** Replace a method or getter. */
  const wrap = (type, name, handler) => {
    const proto = globalThis[type]?.prototype;
    const d = proto && getOwnPropertyDescriptor(proto, name);
    const slot = d && (d.value ? 'value' : 'get');
    if (!d || !d.configurable) return;
    d[slot] = stand(d[slot], { apply: (fn, self, args) => handler(() => apply(fn, self, args), self, args) });
    defineProperty(proto, name, d);
  };

  // Flip the lowest bit of a few pixels. Tiny reads are left exact, because pages use
  // them to find out what was clicked, and so are plain areas, which tell nothing apart.
  // The noise depends on the picture: a page cannot learn it from one it knows.
  const MIN_PIXELS = 64;
  const MAX_PIXELS = 1 << 24;
  const digest = (data) => {
    const words = new Uint32Array(data.buffer, data.byteOffset, data.byteLength >> 2);
    const step = Math.max(1, words.length >> 13);
    let hash = 0;
    let plain = true;
    for (let i = 0; i < words.length; i += step) {
      if (words[i] !== words[0]) plain = false;
      hash = Math.imul(hash ^ words[i], 16777619) ^ (hash >>> 13);
    }
    return plain ? null : hash;
  };
  const speckle = (data, width) => {
    if (!(data instanceof Uint8ClampedArray || data instanceof Uint8Array) || data.byteOffset & 3) return;
    const pixels = data.length >> 2;
    if (pixels < MIN_PIXELS) return;
    const hash = digest(data);
    if (hash === null) return;
    const next = random(hash ^ pixels ^ (width << 8));
    const count = Math.min(2048, Math.max(16, pixels >> 5));
    const step = pixels / count;
    for (let i = 0; i < count; i++) {
      const at = Math.floor((i + next()) * step) * 4;
      if (data[at + 3]) data[at + Math.floor(next() * 3)] ^= 1;
    }
  };

  const read2d = CanvasRenderingContext2D.prototype.getImageData;
  const put2d = CanvasRenderingContext2D.prototype.putImageData;
  const draw2d = CanvasRenderingContext2D.prototype.drawImage;
  const context = HTMLCanvasElement.prototype.getContext;
  const create = Document.prototype.createElement;

  /** A speckled copy to export instead, or null to export the original. */
  const copyOf = (canvas) => {
    const { width, height } = canvas;
    if (width * height < MIN_PIXELS || width * height > MAX_PIXELS) return null;
    try {
      const copy = apply(create, document, ['canvas']);
      copy.width = width;
      copy.height = height;
      const ctx = apply(context, copy, ['2d', { willReadFrequently: true }]);
      apply(draw2d, ctx, [canvas, 0, 0]);
      const image = apply(read2d, ctx, [0, 0, width, height]);
      speckle(image.data, width);
      apply(put2d, ctx, [image, 0, 0]);
      return copy;
    } catch { return null; }
  };
  const toDataURL = HTMLCanvasElement.prototype.toDataURL;
  const toBlob = HTMLCanvasElement.prototype.toBlob;
  const isCanvas = (el) => el instanceof HTMLCanvasElement;
  wrap('HTMLCanvasElement', 'toDataURL', (run, self, args) => {
    const copy = isCanvas(self) && copyOf(self);
    return copy ? apply(toDataURL, copy, args) : run();
  });
  wrap('HTMLCanvasElement', 'toBlob', (run, self, args) => {
    const copy = isCanvas(self) && copyOf(self);
    return copy ? apply(toBlob, copy, args) : run();
  });
  for (const type of ['CanvasRenderingContext2D', 'OffscreenCanvasRenderingContext2D']) {
    wrap(type, 'getImageData', (run) => {
      const image = run();
      speckle(image.data, image.width);
      return image;
    });
  }

  for (const type of ['WebGLRenderingContext', 'WebGL2RenderingContext']) {
    wrap(type, 'readPixels', (run, self, args) => {
      run();
      if (args[6]) speckle(args[6], args[2]);
    });
  }

  // Sound: nudge sparse samples once per buffer, by about a millionth.
  const nudged = new WeakSet();
  const nudge = (samples) => {
    if (nudged.has(samples)) return;
    nudged.add(samples);
    const next = random(samples.length);
    const step = Math.max(16, samples.length >> 12);
    for (let i = Math.floor(next() * step); i < samples.length; i += step) samples[i] *= 1 + (next() - 0.5) * 4e-6;
  };
  const channel = globalThis.AudioBuffer?.prototype.getChannelData;
  wrap('AudioBuffer', 'getChannelData', (run) => { const samples = run(); nudge(samples); return samples; });
  wrap('AudioBuffer', 'copyFromChannel', (run, self, args) => {
    if (self instanceof AudioBuffer && args[1] < self.numberOfChannels) nudge(apply(channel, self, [args[1]]));
    return run();
  });
  const nudgeLevels = (run, self, args) => {
    run();
    const levels = args[0];
    if (!levels) return;
    const next = random(levels.length);
    for (let i = Math.floor(next() * 32); i < levels.length; i += 32) {
      if (levels instanceof Uint8Array) levels[i] ^= 1;
      else levels[i] *= 1 + (next() - 0.5) * 4e-6;
    }
  };
  for (const name of ['getFloatFrequencyData', 'getByteFrequencyData', 'getFloatTimeDomainData', 'getByteTimeDomainData']) wrap('AnalyserNode', name, nudgeLevels);

  // Strict: say what most PCs would say instead of what this one is.
  if (level > 1) {
    const cores = navigator.hardwareConcurrency;
    wrap('Navigator', 'hardwareConcurrency', (run) => { run(); return Math.min(cores, 8); });
    wrap('Navigator', 'deviceMemory', (run) => { run(); return 8; });
    // The name of the graphics card, and of its maker.
    const card = { 37445: 'Google Inc. (Microsoft)', 37446: 'ANGLE (Microsoft, Microsoft Basic Render Driver Direct3D11 vs_5_0 ps_5_0, D3D11)' };
    for (const type of ['WebGLRenderingContext', 'WebGL2RenderingContext']) {
      wrap(type, 'getParameter', (run, self, args) => { const value = run(); return typeof value === 'string' && card[args[0]] || value; });
    }
    // Only what every request tells anyway.
    wrap('NavigatorUAData', 'getHighEntropyValues', (run, self) => run().then(() => ({ brands: self.brands, mobile: self.mobile, platform: self.platform })));
    wrap('SpeechSynthesis', 'getVoices', (run) => run().filter((voice) => voice.default));
  }

  // Brave leaves this one out as well.
  delete Navigator.prototype.getBattery;
  patchPrint();
})
