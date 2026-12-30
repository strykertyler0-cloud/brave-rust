function (x, y) {
  const until = performance.now() + 5000;
  const signs = ['wheel', 'pointerdown', 'keydown', 'touchstart'];
  let isTouched = false;
  const stop = () => { isTouched = true; };
  signs.forEach((s) => addEventListener(s, stop, { capture: true, once: true, passive: true }));
  const step = () => {
    if (isTouched || performance.now() > until) return;
    const root = document.scrollingElement;
    if (root && root.scrollHeight - innerHeight >= y - 1) scrollTo({ left: x, top: y, behavior: 'instant' });
    if (!root || Math.abs(scrollY - y) > 2 || document.readyState !== 'complete') setTimeout(step, 50);
  };
  step();
}
