((salt, offHosts) => {
  // Makes this browser look slightly different to every site and in every session,
  // so a "fingerprint" cannot follow you around. Nothing runs until a page reads
  // one of these values, and the changes are far too small to see or hear.
  const { apply, ownKeys } = Reflect;
  const { defineProperty, getOwnPropertyDescriptor } = Object;
  const parents = location.ancestorOrigins;
  let host = location.hostname;
  // Frames share the identity of the site in the address bar.
  if (parents && parents.length) try { host = new URL(parents[parents.length - 1]).hostname; } catch { /* opaque origin */ }
  if (offHosts.includes(host)) return;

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

  /** Replace a method or getter. A Proxy still prints as native code. */
  const wrap = (type, name, handler) => {
    const proto = globalThis[type]?.prototype;
    const d = proto && getOwnPropertyDescriptor(proto, name);
    const slot = d && (d.value ? 'value' : 'get');
    if (!d || !d.configurable) return;
    d[slot] = new Proxy(d[slot], { apply: (fn, self, args) => handler(() => apply(fn, self, args), self, args) });
    defineProperty(proto, name, d);
  };

  // Flip the lowest bit of a few pixels. Tiny reads are left exact: pages use them
  // to find out what was clicked.
  const MIN_PIXELS = 64;
  const MAX_PIXELS = 1 << 24;
  const speckle = (data, width) => {
    if (!(data instanceof Uint8ClampedArray || data instanceof Uint8Array)) return;
    const pixels = data.length >> 2;
    if (pixels < MIN_PIXELS) return;
    const next = random(pixels ^ (width << 8));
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
    wrap(type, 'getParameter', (run, self, args) => {
      const value = run();
      if (args[0] !== 37446 || typeof value !== 'string') return value;
      // Keep the make, which pages use to pick quality; drop the exact model.
      const m = /^ANGLE \(([^,]+),.*?(Direct3D\w*|OpenGL|Vulkan)/.exec(value);
      return m ? `ANGLE (${m[1]}, ${m[1]} ${m[2]}, ${m[2]})` : value;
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

  // Hardware: never more than is really there, and never less than half of it.
  const pick = random(7);
  const share = pick();
  const memoryShare = pick();
  wrap('Navigator', 'hardwareConcurrency', (run) => {
    const cores = run();
    const least = Math.max(2, Math.ceil(cores / 2));
    return cores <= 4 ? cores : least + Math.floor(share * (cores - least + 1));
  });
  wrap('Navigator', 'deviceMemory', (run) => {
    const real = run();
    return real > 4 && memoryShare < 0.5 ? real / 2 : real;
  });
  // Brave leaves these out as well.
  if (ownKeys(Navigator.prototype).includes('getBattery')) delete Navigator.prototype.getBattery;
  delete Navigator.prototype.connection;
})
