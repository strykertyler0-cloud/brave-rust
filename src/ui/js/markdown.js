  /** The part of Markdown that release notes use, as elements. The installer shares it. */
  function markdown(text) {
    const make = (tag, content) => { const el = document.createElement(tag); if (content) el.textContent = content; return el; };
    const out = [];
    for (const raw of text.split('\n')) {
      const line = raw.trim().replace(/\[([^\]]+)\]\([^)]*\)/g, '$1').replace(/[`*]{1,2}([^`*]+)[`*]{1,2}/g, '$1');
      const [, heading, item] = /^(?:#+\s+(.+)|[-*]\s+(.+))$/.exec(line) || [];
      if (heading) out.push(make('h3', heading));
      else if (item) {
        if (out.at(-1)?.tagName !== 'UL') out.push(make('ul'));
        out.at(-1).append(make('li', item));
      } else if (line) out.push(make('p', line));
    }
    return out;
  }

