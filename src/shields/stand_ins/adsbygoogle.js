(() => {
  // Answers in place of AdSense: places for ads count as filled and stay empty.
  const fill = () => { for (const el of document.querySelectorAll('ins.adsbygoogle:not([data-adsbygoogle-status])')) el.dataset.adsbygoogleStatus = 'done'; };
  window.adsbygoogle = { loaded: true, push: () => { fill(); return 1; } };
  if (document.readyState === 'loading') addEventListener('DOMContentLoaded', fill); else fill();
})();
