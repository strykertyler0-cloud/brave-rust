param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The tab strip under the pointer: nothing jumps, nothing is cut off, the topmost pixel counts.
Add-Type -Namespace Edge -Name Window -MemberDefinition @'
[System.Runtime.InteropServices.StructLayout(System.Runtime.InteropServices.LayoutKind.Sequential)] public struct Point { public int X, Y; }
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern System.IntPtr RealChildWindowFromPoint(System.IntPtr window, Point p);
[System.Runtime.InteropServices.DllImport("user32.dll")] public static extern bool ClientToScreen(System.IntPtr window, ref Point p);
'@
function Send-Mouse([string]$Kind, [double]$X, [double]$Y, [int]$Buttons = 0) {
    $button = if ($Kind -eq 'mouseMoved' -and !$Buttons) { 'none' } else { 'left' }
    Invoke-DevTools (Get-Page 'chrome-ui') 'Input.dispatchMouseEvent' @{ type = $Kind; x = $X; y = $Y; button = $button; buttons = $Buttons; clickCount = [int]($Kind -ne 'mouseMoved') } | Out-Null
}
function Press-At([double]$X, [double]$Y) { Send-Mouse 'mouseMoved' $X $Y; Send-Mouse 'mousePressed' $X $Y 1; Send-Mouse 'mouseReleased' $X $Y }
$tab = "[...document.querySelectorAll('.tabs .tab')]"
$chosen = "document.querySelector('.tab[aria-selected=true] .title').textContent"
function Get-Middle([string]$Element) { , @((In-Interface "((r) => [r.left + r.width / 2, r.top + r.height / 2].join())(($Element).getBoundingClientRect())") -split ',' | ForEach-Object { [double]$_ }) }

Start-Browser
Set-Settings @{ motion = 'on'; tab_layout = 'top' }
2..5 | ForEach-Object { Open-Tab $_ }
Wait-Equal 'the tabs are along the top' { In-Interface "document.documentElement.dataset.layout + ' ' + $tab.length" } 'top 5'
Start-Sleep -Milliseconds 700

# The close button comes and goes in its own place.
$at = Get-Middle "$tab[2]"
$where = "((t) => ['.close', '.title', '.icon'].map((c) => Math.round(t.querySelector(c).getBoundingClientRect().left * 10)).join())($tab[2])"
Send-Mouse 'mouseMoved' $at[0] $at[1]
Start-Sleep -Milliseconds 400
$under = In-Interface $where
Wait-Equal 'the pointer brings the close button' { In-Interface "getComputedStyle($tab[2].querySelector('.close')).opacity" } 1
Send-Mouse 'mouseMoved' $at[0] 400
Assert-Equal 'which does not move when the pointer leaves' (In-Interface $where) $under
Wait-Equal 'and fades away there' { In-Interface "getComputedStyle($tab[2].querySelector('.close')).opacity" } 0

# Tabs that come, go and make room, at every moment of the way: none lies on another one,
# and none is cut off by the end of the strip.
$watch = @'
(async (command) => {
  const list = document.getElementById('tabs');
  const all = () => [...document.querySelectorAll('.leaving, .tabs > *, #btn-new-tab')].filter((el) => !el.hidden);
  let worst = 0, seen = 0, lost = 0;
  const cut = (el) => {
    const [, right = 0, , left = right] = (/inset\((.*?)\)/.exec(getComputedStyle(el).clipPath)?.[1] ?? '0 0 0 0').split(' ').map(parseFloat);
    return [Math.max(0, left), Math.max(0, right)];
  };
  const look = () => {
    const box = list.getBoundingClientRect(); const [cutLeft, cutRight] = cut(list);
    const l = { left: box.left + cutLeft, right: box.right - cutRight };
    const [first, last] = [list.children[0], [...list.children].findLast((el) => !el.hidden)];
    const scrolls = last.offsetLeft + last.offsetWidth - first.offsetLeft > list.clientWidth - 17;
    const boxes = all().map((el) => {
      const r = el.getBoundingClientRect(); const [left, right] = cut(el);
      // Too many tabs for the window: they end where the strip does.
      const [from, to] = scrolls && list.contains(el) ? [l.left, l.right] : [-1e5, 1e5];
      return { el, l: Math.max(from, r.left + left), r: Math.min(to, r.right - right) };
    })
      // The background of the chosen one moves by itself, and its text with that.
      .filter((b) => b.el.getAttribute('aria-selected') !== 'true' || b.el.matches('.leaving'))
      .filter((b) => b.r - b.l > 0.5).sort((a, b) => a.l - b.l);
    boxes.slice(1).forEach((b, i) => { worst = Math.max(worst, boxes[i].r - b.l); });
    seen++;
    if (scrolls || getComputedStyle(list).overflowX === 'visible') return;
    for (const b of boxes) if (list.contains(b.el)) lost = Math.max(lost, b.r - l.right, l.left - b.l);
  };
  window.ipc.postMessage(JSON.stringify(command));
  const end = performance.now() + 5000;
  while (performance.now() < end) {
    await new Promise((r) => setTimeout(r, 4));
    const moves = document.getAnimations().filter((a) => a.effect.target.matches('.leaving, .tabs *, #btn-new-tab') && !a.effect.target.matches('.spin'));
    if (!moves.some((a) => a.id === 'glide' || a.effect.target.matches('.leaving'))) continue;
    for (const a of moves) a.pause();
    for (let t = 0; t < 300; t += 10) { for (const a of moves) a.currentTime = t; look(); }
    for (const a of moves) a.finish();
    break;
  }
  if (seen < 20) return 'no movement';
  return worst < 1.5 && lost < 1.5 ? 'fine' : `overlap ${worst.toFixed(1)}, cut off ${lost.toFixed(1)}`;
})
'@
function Watch([hashtable]$Command) { $said = In-Interface "$watch($($Command | ConvertTo-Json -Depth 5 -Compress))"; Start-Sleep -Milliseconds 400; $said }
Assert-Equal 'a closing tab leaves side by side with the next' (Watch @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 3') }) 'fine'
Assert-Equal 'and so does the last one' (Watch @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 5') }) 'fine'
Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'New tab') }
Start-Sleep -Milliseconds 700
Assert-Equal 'a new one comes out behind the others' (Watch @{ cmd = 'new_tab'; url = (Site 3); background = $true }) 'fine'
Start-Sleep -Milliseconds 600
Assert-Equal 'a group gets its label' (Watch @{ cmd = 'create_group'; tab_ids = @((Get-TabId 'Page 2'), (Get-TabId 'Page 4')); name = 'Work'; color = 'tide' }) 'fine'
$group = @{ id = [int](In-Interface "document.querySelector('.chip-group').dataset.gid"); name = 'Work'; color = 'tide'; collapsed = $true }
Assert-Equal 'folds' (Watch @{ cmd = 'update_group'; group = $group }) 'fine'
$group.collapsed = $false
Assert-Equal 'and opens again' (Watch @{ cmd = 'update_group'; group = $group }) 'fine'
6..10 | ForEach-Object { Open-Tab $_ }
Start-Sleep -Milliseconds 700
Assert-Equal 'also when the others become wider' (Watch @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 7') }) 'fine'
Assert-Equal 'or narrower' (Watch @{ cmd = 'new_tab'; url = (Site 7); background = $true }) 'fine'
foreach ($width in 1180, 1024) {
    $Browser.Refresh(); [void][Native]::ShowWindow($Browser.MainWindowHandle, 9)
    [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, $width, 700, $true)
    Start-Sleep -Milliseconds 700
    Assert-Equal "with more tabs than fit into $width" (Watch @{ cmd = 'new_tab'; url = (Site 9 '/page?more'); background = $true }) 'fine'
    Wait-Equal 'one comes' { In-Interface "[...document.querySelectorAll('.tab .title')].filter((t) => t.textContent === 'Page 9').length" } 2
    # Nothing moves for one that is out of sight.
    $said = Watch @{ cmd = 'close_tab'; tab_id = [int](In-Interface "[...document.querySelectorAll('.tab')].findLast((t) => t.querySelector('.title').textContent === 'Page 9').dataset.id") }
    Assert-Equal 'and one goes' ($said -replace 'no movement', 'fine') 'fine'
}

# Held and moved a little: the outline stays within the tab.
$at = Get-Middle "$tab[1]"
Send-Mouse 'mouseMoved' $at[0] $at[1]; Send-Mouse 'mousePressed' $at[0] $at[1] 1; Send-Mouse 'mouseMoved' ($at[0] + 7) $at[1] 1
Start-Sleep -Milliseconds 300
Assert-Equal 'a held tab keeps to its place' (In-Interface "((els) => { const [a, b, c] = els.map((e) => e.getBoundingClientRect()); return [els[1].classList.contains('dragging'), a.right <= b.left, b.right <= c.left, /inset/.test(getComputedStyle(els[1]).boxShadow)].join(); })($tab.slice(0, 3))") 'true,true,true,true'
Send-Mouse 'mouseReleased' ($at[0] + 7) $at[1]
Start-Sleep -Milliseconds 400

# The pointer all the way up, in a window that fills the screen.
if (-not (In-Interface "document.body.classList.contains('maximized')")) { Send-Command @{ cmd = 'toggle_maximize_window' } }
Wait-Equal 'the window fills the screen' { In-Interface "document.body.classList.contains('maximized')" } True
Start-Sleep -Milliseconds 500
foreach ($n in 1, 4) {
    $title = In-Interface "$tab[$n].querySelector('.title').textContent"
    $at = Get-Middle "$tab[$n].querySelector('.icon')"
    Press-At $at[0] 0
    Wait-Equal "a click at the topmost pixel selects tab $n" { In-Interface $chosen } $title
}
$Browser.Refresh()
$at = Get-Middle "$tab[2]"
$point = New-Object Edge.Window+Point; $point.X = [int]$at[0]
$child = [Edge.Window]::RealChildWindowFromPoint($Browser.MainWindowHandle, $point)
[void][Edge.Window]::ClientToScreen($Browser.MainWindowHandle, [ref]$point)
Assert-Equal 'which is the first one of the screen' $point.Y 0
Assert-Equal 'and belongs to the interface' ($child -ne [IntPtr]::Zero -and $child -ne $Browser.MainWindowHandle) True
$count = [int](In-Interface "$tab.length")
$at = Get-Middle "$tab[1].querySelector('.close')"
Press-At $at[0] 0
Wait-Equal 'the close button works from there too' { In-Interface "$tab.length" } ($count - 1)
$at = Get-Middle "document.getElementById('btn-new-tab')"
Press-At $at[0] 0
Wait-Equal 'and so does the one for a new tab' { In-Interface "$tab.length" } $count
Stop-Browser
Complete-Test
