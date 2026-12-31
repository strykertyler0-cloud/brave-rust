(() => {
  // Answers in place of Amazon's ad auction: nobody bids.
  const waiting = window.apstag?._Q ?? [];
  const run = (kind, args) => { const done = [...args].find((a) => typeof a === 'function'); if ((kind === 'f' || kind === 'i') && done) setTimeout(() => done([]), 1); };
  window.apstag = { init: (...a) => run('i', a), fetchBids: (...a) => run('f', a), setDisplayBids() {}, targetingKeys: () => [], renderImp() {} };
  for (const [kind, args] of waiting) run(kind, args);
})();
