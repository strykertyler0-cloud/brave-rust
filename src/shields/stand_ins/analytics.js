(() => {
  // Answers in place of Google Analytics, so that links and forms that wait for it work.
  const noop = () => {};
  const done = (list) => { for (const a of list) if (a && typeof a.hitCallback === 'function') setTimeout(a.hitCallback, 1); };
  const tracker = new Proxy({}, { get: (_, name) => (name === 'get' ? noop : (...args) => done(args)) });
  const ga = function (...args) {
    done(args);
    const last = args[args.length - 1];
    if (typeof last === 'function') setTimeout(() => last(tracker), 1);
  };
  Object.assign(ga, { create: () => tracker, getByName: () => tracker, getAll: () => [tracker], remove: noop, loaded: true });
  const name = window.GoogleAnalyticsObject || 'ga';
  const waiting = window[name]?.q;
  window[name] = ga;
  if (Array.isArray(waiting)) for (const args of waiting) { try { ga(...args); } catch { /* theirs */ } }
  const { dataLayer } = window;
  const call = (item) => { if (typeof item?.eventCallback === 'function') setTimeout(() => item.eventCallback(), 1); };
  if (Array.isArray(dataLayer)) {
    dataLayer.forEach(call);
    dataLayer.push = (...items) => { items.forEach(call); return Array.prototype.push.apply(dataLayer, items); };
    dataLayer.hide?.end?.();
  }
})();
