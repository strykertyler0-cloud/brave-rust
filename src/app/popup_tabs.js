((url, title) => {
  // The engine takes each page view for a window of its own, so an extension that asks
  // for "the active tab" from its popup would get the popup. Answer with the real one.
  const tabs = globalThis.chrome?.tabs;
  if (!tabs?.query || window !== top) return;
  const query = tabs.query.bind(tabs);
  const current = new Promise((resolve) => { try { tabs.getCurrent((t) => resolve(t?.id)); } catch { resolve(); } });
  const active = async () => {
    const own = await current;
    const all = (await query({})).filter((t) => t.id !== own);
    // Without permission for a tab the engine leaves its address out.
    const found = all.find((t) => t.url === url && t.title === title)
      ?? all.find((t) => t.url === url)
      ?? all.filter((t) => !t.url).sort((a, b) => (b.lastAccessed ?? 0) - (a.lastAccessed ?? 0))[0];
    return found ? [{ ...found, active: true, highlighted: true }] : [];
  };
  const patched = (filter, callback) => {
    const { active: isActive, currentWindow, lastFocusedWindow, windowId, ...rest } = filter ?? {};
    const answer = isActive
      ? active().then(async (list) => {
        if (!Object.keys(rest).length || !list.length) return list;
        const match = await query(rest);
        return list.filter((t) => match.some((m) => m.id === t.id));
      })
      : query(windowId === -2 || currentWindow || lastFocusedWindow ? rest : filter ?? {});
    if (typeof callback !== 'function') return answer;
    answer.then(callback);
  };
  try { Object.defineProperty(tabs, 'query', { value: patched, configurable: true, writable: true }); } catch { /* sealed */ }
})
