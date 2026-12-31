param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Hundreds of clicks at random, faster than anybody would: nothing may break or hang.
$harmless = @'
(async (seed) => {
  let a = seed;
  const random = (n) => { a = (a + 0x6d2b79f5) | 0; let t = Math.imul(a ^ (a >>> 15), 1 | a); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) % n; };
  // Nothing that opens another program or a dialog, deletes, asks the internet or ends the browser.
  const leave = /file|folder|choose|change|exit|close|default|reset|delete|remove|check now|update|store|import|export|print|install|window|minimi|maximi|restore|restart|full ?screen|developer|microsoft|private|download|save|gaming|sleep|discover|search the|extension|your image|github|youtube|wikipedia|docs|brave search/i;
  const name = (e) => [e.innerText, e.title, e.ariaLabel, e.id, e.dataset.section, e.dataset.url].join(' ');
  for (let i = 0; i < 30; i++) {
    const all = [...document.querySelectorAll('button, [role=tab], .tab, input[type=checkbox]')].filter((e) => e.checkVisibility() && !e.disabled && !e.closest('[inert], #pop-install') && !leave.test(name(e)));
    if (!all.length) break;
    const e = all[random(all.length)];
    e.dispatchEvent(new MouseEvent('mousedown', { bubbles: true }));
    e.click();
    if (!random(5)) (document.activeElement || document).dispatchEvent(new KeyboardEvent('keydown', { key: ['Escape', 'ArrowDown', 'Tab'][random(3)], bubbles: true }));
    await new Promise((done) => setTimeout(done, random(4) ? 12 : 90));
  }
  return 1;
})
'@
Start-Browser
2..4 | ForEach-Object { Open-Tab $_ }
foreach ($round in 1..20) { In-Interface "$harmless($($round * 7919))" | Out-Null }
Assert-Equal 'six hundred clicks without an error' (In-Interface "testErrors.join('; ')") ''
Send-Command @{ cmd = 'new_tab'; url = (Site 9) }
Wait-Equal 'a page still opens' { In-Interface "document.querySelector('.tab[aria-selected=true] .title').textContent" } 'Page 9'
Assert-Equal 'and one tab is chosen' (In-Interface "document.querySelectorAll('.tab[aria-selected=true]').length") 1
Stop-Browser
Complete-Test
