  // ---------------------------------------------------------------- movement

  /** The springs of `motion.rs`, as a duration and a curve. */
  const SPRING = {/*springs*/};
  const isCalm = () => root.dataset.calm === 'true';
  const mayMove = () => !booting && !isCalm() && !document.hidden;

  /** Something new comes into view where it is. */
  function arrive(el, from = { opacity: 0, transform: 'scale(0.7)' }) {
    if (mayMove()) el.animate([from, { opacity: 1, transform: 'none' }], SPRING.pop);
  }

  /** A nod to a press that did something. */
  const nod = (el) => { if (mayMove()) el.animate([{ scale: 0.7 }, { scale: 1 }], SPRING.pop); };

  /** What goes fades where it was, as a picture of itself: nothing has to wait for it. */
  function leave(el, to = { opacity: 0, transform: 'scale(0.96)' }) {
    const r = el.getBoundingClientRect();
    if (!mayMove() || !r.width) return;
    const ghost = el.cloneNode(true);
    for (const part of [ghost, ...all('[id]', ghost)]) part.removeAttribute('id');
    ghost.setAttribute('aria-hidden', 'true');
    ghost.inert = true;
    ghost.classList.add('ghost');
    Object.assign(ghost.style, { left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px` });
    document.body.append(ghost);
    ghost.animate([{ opacity: 1, transform: 'none' }, to], { duration: 120, easing: 'ease-out', fill: 'forwards' }).finished.finally(() => ghost.remove());
  }

  /** With more than this, measuring them costs more than the movement is worth. */
  const MOST_GLIDING = 60;
  const placesOf = (els) => new Map(els.map((el) => [el, el.getBoundingClientRect()]));
  /** Elements slide from where they were; `enter` says how far away a new one starts. */
  function glide(els, before, enter = [0, 0]) {
    for (const el of els) for (const a of el.getAnimations()) if (a.id === 'glide') a.cancel();
    const moves = els.map((el) => [el, before.get(el), el.getBoundingClientRect()]);
    for (const [el, old, now] of moves) {
      const [x, y] = old ? [old.left - now.left, old.top - now.top] : enter;
      if (old && !x && !y) continue;
      el.animate([{ transform: `translate(${x}px, ${y}px)`, ...(!old && { opacity: 0 }) }, { transform: 'none' }], SPRING.glide).id = 'glide';
    }
  }

  /** `el` starts out with the place and size of `old` and becomes itself. */
  function growFrom(el, old) {
    const now = el.getBoundingClientRect();
    if (!mayMove() || !old?.width || !now.width || (old.left === now.left && old.top === now.top)) return;
    const from = `translate(${old.left - now.left}px, ${old.top - now.top}px) scale(${old.width / now.width}, ${old.height / now.height})`;
    el.animate([{ transform: from }, { transform: 'none' }], SPRING.glide);
  }

  /** A menu opens. A website under it is cut out to the menu's box, which then must stand
      still: there only what is inside moves. */
  function unfold(el, from = 'translateY(-8px)') {
    if (!mayMove()) return;
    if (!onPage() && !splitNow()) {
      el.animate([{ opacity: 0, transform: `${from} scale(0.96)` }, { opacity: 1, transform: 'none' }], SPRING.pop).finished.then(syncOverlays, () => {});
      return;
    }
    for (const part of el.children) part.animate([{ opacity: 0, transform: from }, { opacity: 1, transform: 'none' }], SPRING.pop);
  }

