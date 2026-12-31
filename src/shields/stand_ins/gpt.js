(() => {
  // Answers in place of Google Publisher Tag: every slot stays empty.
  const chain = (extra = {}) => { const self = new Proxy(extra, { get: (from, name) => (name in from ? from[name] : name === 'then' ? undefined : () => self) }); return self; };
  const none = { getTargeting: () => [], getTargetingKeys: () => [], getSlots: () => [], getAttributeKeys: () => [], getSizes: () => [], getAttribute: () => null };
  const ads = chain({ ...none });
  const slot = (path, _, id = '') => chain({ ...none, getAdUnitPath: () => path, getSlotElementId: () => id, getSlotId: () => ({ getId: () => id, getName: () => path, getDomId: () => id }) });
  const tag = window.googletag ??= {};
  const waiting = Array.isArray(tag.cmd) ? tag.cmd : [];
  const run = (f) => { try { if (typeof f === 'function') f(); } catch { /* theirs */ } return 1; };
  Object.assign(tag, {
    apiReady: true, pubadsReady: true, pubads: () => ads, companionAds: () => ads, content: () => ads, sizeMapping: () => chain({ build: () => null }),
    defineSlot: slot, defineOutOfPageSlot: (path, id) => slot(path, null, id), destroySlots: () => true, display() {}, enableServices() {}, openConsole() {},
    disablePublisherConsole() {}, setAdIframeTitle() {}, getVersion: () => '', setConfig() {}, getConfig: () => ({}), enums: chain(), cmd: { push: (...list) => { list.forEach(run); return 1; } },
  });
  waiting.forEach(run);
})();
