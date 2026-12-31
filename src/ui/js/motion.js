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

  /** Text in which only what is new moves: the minute of a clock, a number that counts. */
  function turnTo(el, text) {
    if (el.textContent === text) return;
    const old = [...el.children];
    const isFresh = !el.textContent || old.length !== text.length;
    el.replaceChildren(...[...text].map((sign, i) => (old[i]?.textContent === sign ? old[i] : h('span', null, sign))));
    if (isFresh || !mayMove()) return;
    for (const part of el.children) if (!old.includes(part)) part.animate([{ opacity: 0, transform: 'translateY(-0.35em)' }, { opacity: 1, transform: 'none' }], SPRING.drift);
  }

  /** A picture of something that goes, where it is now: nothing has to wait for it. */
  function ghostOf(el) {
    const r = el.getBoundingClientRect();
    if (!mayMove() || !r.width) return null;
    const ghost = el.cloneNode(true);
    for (const part of [ghost, ...all('[id]', ghost)]) part.removeAttribute('id');
    ghost.setAttribute('aria-hidden', 'true');
    ghost.inert = true;
    ghost.classList.add('leaving');
    ghost.classList.toggle('held', el.matches(':hover'));
    Object.assign(ghost.style, { left: `${r.left}px`, top: `${r.top}px`, width: `${r.width}px`, height: `${r.height}px` });
    document.body.append(ghost);
    return ghost;
  }
  const vanish = (ghost, frames, timing) => ghost.animate(frames, { ...timing, fill: 'forwards' }).finished.finally(() => ghost.remove());

  function leave(el) {
    const ghost = ghostOf(el);
    if (ghost) vanish(ghost, [{ opacity: 1, transform: 'none' }, { opacity: 0, transform: 'scale(0.96)' }], { duration: 120, easing: 'ease-out' });
  }

  /** It gives its room to what follows, which glides from `old` to `now` meanwhile: the
      two edges stay side by side the whole way. What comes before it may grow up to `least`. */
  function closeUp(ghost, old, now, least, isColumn) {
    const r = ghost.getBoundingClientRect();
    const [side, move, from, size, shift] = isColumn
      ? ['height', 'translateY', r.top, r.height, now.top - old.top]
      : ['width', 'translateX', r.left, r.width, now.left - old.left];
    // Its edges meet when it is gone, which can be before the others have arrived.
    const pushed = Math.max(0, least - from);
    const gone = Math.min(1, size / Math.max(1, pushed - shift));
    const small = { [side]: `${Math.max(0, size + (shift - pushed) * gone)}px`, padding: 0, transform: `${move}(${pushed * gone}px)` };
    vanish(ghost, [
      { [side]: `${size}px`, transform: `${move}(0)`, opacity: 1 },
      { ...small, offset: gone },
      { ...small, offset: 1 },
    ], SPRING.glide);
    ghost.animate([{ opacity: 1 }, { opacity: 0, offset: 0.6 }, { opacity: 0 }], { ...SPRING.glide, fill: 'forwards' });
  }

  /** With more than this, measuring them costs more than the movement is worth. */
  const MOST_GLIDING = 60;
  const placesOf = (els) => new Map(els.map((el) => [el, el.getBoundingClientRect()]));
  /** Elements slide from where they were; `enter` says how far away a new one starts, and
      `clipOf` how much of one is covered at first. */
  function glide(els, before, enter = [0, 0], clipOf = () => null) {
    for (const el of els) for (const a of el.getAnimations()) if (a.id === 'glide') a.cancel();
    const after = placesOf(els);
    for (const [el, now] of after) {
      const old = before.get(el);
      const [x, y] = old ? [old.left - now.left, old.top - now.top] : enter;
      const clip = clipOf(el, after);
      if (old && !x && !y && !clip) continue;
      el.animate([
        { transform: `translate(${x}px, ${y}px)`, ...(!old && { opacity: 0 }), ...(clip && { clipPath: clip }) },
        { transform: 'none', ...(clip && { clipPath: clip.includes('round') ? clip.replace(/^inset\(\S+ \S+/, 'inset(0px 0px') : 'inset(-12px -1px -4px)' }) },
      ], SPRING.glide).id = 'glide';
    }
    return after;
  }

  /** `change` takes room from a page or gives it back: what is on it glides to its new place. */
  function makeRoom(el, change) {
    const before = mayMove() && placesOf([el]);
    change();
    if (before && before.get(el).width && el.offsetWidth) glide([el], before);
  }

  /** Details open below a row: they come from behind it. */
  function slideOpen(el) {
    if (!mayMove()) return;
    const height = `${el.offsetHeight}px`;
    el.animate([{ height: 0, opacity: 0, overflow: 'hidden' }, { height, opacity: 1, overflow: 'hidden' }], SPRING.glide);
  }

  /** `el` starts out with the place and size of `old` and becomes itself. */
  function growFrom(el, old) {
    const now = el.getBoundingClientRect();
    if (!mayMove() || !old?.width || !now.width || (old.left === now.left && old.top === now.top)) return;
    const from = `translate(${old.left - now.left}px, ${old.top - now.top}px) scale(${old.width / now.width}, ${old.height / now.height})`;
    el.animate([{ transform: from }, { transform: 'none' }], SPRING.glide);
  }

  /** A menu opens. A website under it is cut out to the menu's box, which then must stand
      still: there only what is inside moves, and no further than its edge is away. */
  function unfold(el, from = 'translateY(-8px)') {
    if (!mayMove()) return;
    if (!onPage() && !splitNow()) {
      el.animate([{ opacity: 0, transform: `${from} scale(0.96)` }, { opacity: 1, transform: 'none' }], SPRING.pop).finished.then(syncOverlays, () => {});
      return;
    }
    for (const part of el.children) part.animate([{ opacity: 0, translate: `0 ${from.includes('-') ? -4 : 4}px` }, { opacity: 1, translate: '0 0' }], SPRING.pop);
  }

