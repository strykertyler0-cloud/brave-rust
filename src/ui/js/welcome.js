  // ---------------------------------------------------------------- first start

  PAGES.welcome = () => {
    const steps = all('[data-step]', $('welcome'));
    let at = 0;
    /** `null` until the host has looked for other browsers. */
    let sources = null;
    const results = {};
    bindControls($('welcome'));
    $('guide-dots').append(...steps.map(() => h('li')));

    /** The address can ask for the bookmarks alone. */
    const only = () => sectionOf('welcome');

    function show(step) {
      const forward = step >= at;
      at = clamp(step, 0, steps.length - 1);
      const alone = steps.find((s) => s.dataset.step === only());
      const now = alone || steps[at];
      $('welcome').dataset.back = !forward;
      for (const s of steps) s.hidden = s !== now;
      [...$('guide-dots').children].forEach((dot, i) => dot.toggleAttribute('aria-current', i === at));
      for (const id of ['guide-skip', 'guide-dots']) $(id).hidden = !!alone;
      $('guide-back').hidden = !!alone || at === 0;
      setText($('guide-next'), alone ? 'Done' : at === steps.length - 1 ? 'Start browsing' : 'Next');
    }
    const leave = () => send('navigate', { input: NEWTAB });
    $('guide-skip').onclick = leave;
    $('guide-back').onclick = () => show(at - 1);
    $('guide-next').onclick = () => (only() || at === steps.length - 1 ? leave() : show(at + 1));

    function renderSources() {
      $('source-none').hidden = !sources || sources.length > 0;
      emptyNote($('source-none'), 'i-bookmarks', 'No other browser with bookmarks was found on this PC.');
      $('source-list').replaceChildren(...(sources || []).map((s) => {
        const done = results[s.id];
        const button = h('button', { class: 'btn', type: 'button', disabled: !!done, onclick: () => {
          button.disabled = true;
          setText(button, 'Importing');
          send('import_bookmarks', { source: s.id });
        } }, done ? 'Imported' : 'Import');
        return h('li', null, h('span', { class: 'initial', 'aria-hidden': 'true' }, s.name[0]),
          h('span', { class: 'text' }, h('b', null, s.name), h('small', { role: 'status' }, done || plural(s.count, 'bookmark', 'bookmarks'))), button);
      }));
    }

    return {
      opened() { at = 0; show(0); send('list_bookmark_sources'); },
      render() { show(at); renderControls(); },
      showSources(list) { sources = list; renderSources(); },
      showImported({ source, added, known }) {
        const parts = [added && `${plural(added, 'bookmark', 'bookmarks')} added`, known && `${number(known)} already here`];
        results[source] = parts.filter(Boolean).join(', ');
        renderSources();
      },
    };
  };

