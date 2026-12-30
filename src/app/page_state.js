(() => {
  const isSearch = (e) => e.type === 'search' || e.getAttribute('role') === 'combobox' || e.closest('[role=search]');
  const typed = (e) => {
    if (e.isContentEditable) return e.textContent.trim() !== '';
    if (e.type === 'checkbox' || e.type === 'radio') return e.checked !== e.defaultChecked;
    if (e.type === 'file') return e.files.length > 0;
    if (/^(hidden|button|submit|reset|image|range|color)$/.test(e.type) || isSearch(e)) return false;
    return e.value !== '' && e.value !== e.defaultValue;
  };
  const fields = document.querySelectorAll('input,textarea,[contenteditable=""],[contenteditable="true"],[contenteditable="plaintext-only"]');
  return [scrollX, scrollY, !!window.onbeforeunload || [...fields].some(typed)];
})()
