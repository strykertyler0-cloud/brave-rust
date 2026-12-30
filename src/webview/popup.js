// Runs in an extension's popup: reports the size of its content, as Chrome does.
if (window === top) addEventListener('DOMContentLoaded', () => {
  let last = '';
  const measure = () => {
    const { body, documentElement: root } = document;
    if (!body) return;
    const style = getComputedStyle(body);
    const margin = (side) => parseFloat(style[`margin${side}`]) || 0;
    const width = Math.max(body.offsetWidth, body.scrollWidth) + margin('Left') + margin('Right');
    const height = Math.max(body.offsetHeight, body.scrollHeight) + margin('Top') + margin('Bottom');
    const size = `${Math.ceil(width)}x${Math.ceil(height)}`;
    if (size !== last) window.ipc.postMessage(last = size);
  };
  // Without this the body would be as wide as the view, whatever its content.
  const fit = document.createElement('style');
  fit.textContent = ':where(html){width:max-content;max-width:800px;overflow:auto}:where(body){min-width:25px}';
  document.head.prepend(fit);
  new ResizeObserver(measure).observe(document.body);
  measure();
  addEventListener('load', measure);
  addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.defaultPrevented) window.close(); });
});
