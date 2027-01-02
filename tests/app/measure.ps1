param($Program, $SitePort, $Folder)
. "$PSScriptRoot\lib.ps1" @PSBoundParameters

# How fast the browser is and what it takes. Nothing passes or fails here: run it for two
# versions, on a computer that is not busy, and compare.
#     ./scripts/test-app.ps1 <program> -Measure
function Middle($Numbers) { $sorted = @($Numbers | Sort-Object); [Math]::Round($sorted[[int][Math]::Floor($sorted.Count / 2)], 1) }
function Show([string]$What, $Value, [string]$Unit) { "  = {0,-46} {1,8} {2}" -f $What, $Value, $Unit }
function Get-Family {
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name); $ids = @($Browser.Id)
    do { $before = $ids.Count; $ids = @($all | Where-Object { $_.ProcessId -in $ids -or $_.ParentProcessId -in $ids } | ForEach-Object ProcessId | Sort-Object -Unique) } while ($ids.Count -ne $before)
    @(Get-Process -Id $ids -ErrorAction SilentlyContinue)
}
function Get-Cpu { (Get-Family | ForEach-Object { $_.TotalProcessorTime.TotalMilliseconds } | Measure-Object -Sum).Sum }

# ---- Start --------------------------------------------------------------------------
# The first one fills the caches of a new profile, which the engine writes after a few seconds.
$drawn = @(); $ready = @()
foreach ($round in 0..5) {
    Start-Browser
    $began = ([DateTimeOffset]$Browser.StartTime).ToUnixTimeMilliseconds()
    Start-Sleep -Milliseconds $(if ($round) { 1200 } else { 9000 })
    $times = In-Interface "(() => { const n = performance.getEntriesByType('navigation')[0]; const p = performance.getEntriesByName('first-contentful-paint')[0]; return [performance.timeOrigin + n.domContentLoadedEventEnd, p ? performance.timeOrigin + p.startTime : 0].join('/'); })()"
    $domReady, $paint = $times -split '/' | ForEach-Object { [double]::Parse($_, [Globalization.CultureInfo]::InvariantCulture) }
    if ($round) { $ready += $domReady - $began; if ($paint) { $drawn += $paint - $began } }
    if ($round -lt 5) { Send-Command @{ cmd = 'exit_app' }; $null = $Browser.WaitForExit(15000); Start-Sleep -Milliseconds 900 }
}
Show 'start until the interface is ready' (Middle $ready) 'ms'
if ($drawn) { Show 'start until it is drawn' (Middle $drawn) 'ms' }

# ---- Pages and tabs ------------------------------------------------------------------
$loads = foreach ($site in 2..13) {
    $asked = In-Interface "window.ipc.postMessage(JSON.stringify({ cmd: 'new_tab', url: '$(Site $site)' })); performance.timeOrigin + performance.now()"
    $null = Get-Page "^http://127\.0\.0\.${site}:"
    Start-Sleep -Milliseconds 350
    (In-Site $site "performance.timeOrigin + performance.getEntriesByType('navigation')[0].loadEventEnd") - $asked
}
Show 'a website in a new tab' (Middle $loads) 'ms'

# From asking until the tab strip has been drawn anew, and the time the interface works on it.
$switch = @'
(async () => {
  const ids = IDS;
  const inner = window.__BRAVE_EVENT__; let work = 0, seen = null;
  window.__BRAVE_EVENT__ = (e) => { const t = performance.now(); inner(e); work += performance.now() - t; if (e.event === 'tabs_updated') seen?.(); };
  const times = [];
  for (let i = 0; i < 40; i++) {
    const from = performance.now();
    const done = new Promise((r) => { seen = r; });
    window.ipc.postMessage(JSON.stringify({ cmd: 'select_tab', tab_id: ids[i % ids.length] }));
    await done; times.push(performance.now() - from);
    await new Promise((r) => setTimeout(r, 40));
  }
  window.__BRAVE_EVENT__ = inner;
  times.sort((a, b) => a - b);
  return [times[20], times[36], work / 40].map((n) => n.toFixed(2)).join('/');
})()
'@
$typical, $slow, $work = (In-Interface ($switch -creplace 'IDS', "[$(((Get-Tabs)[1..8] | ForEach-Object { $_.Key -replace '\D' }) -join ',')]")) -split '/'
Show 'switching tabs' $typical 'ms'
Show 'switching tabs, slowest tenth' $slow 'ms'
Show 'work of the interface for each switch' $work 'ms'

# ---- Memory and rest -----------------------------------------------------------------
Start-Sleep -Seconds 8
$family = Get-Family
Show 'memory with 13 tabs' ([Math]::Round(($family | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)) 'MB'
Show 'processes' $family.Count ''
$before = Get-Cpu; Start-Sleep -Seconds 30
Show 'processor time in 30 s of rest' ([Math]::Round((Get-Cpu) - $before)) 'ms'
# Tabs that were just used stay loaded for two minutes.
Start-Sleep -Seconds 100
Show 'memory with 13 tabs, a while later' ([Math]::Round((Get-Family | Measure-Object PrivateMemorySize64 -Sum).Sum / 1MB)) 'MB'

# ---- Many bookmarks and tabs ------------------------------------------------------------
# Drawing them is measured with what the host sends, as often as the host sends it.
$lists = @'
(() => {
  const many = Array.from({ length: 300 }, (_, i) => ({ id: i, title: 'Page ' + i, url: `https://site${i}.example/`, folder: i % 3 ? 'Bookmarks Bar' : 'Other', created_at: i }));
  const run = (event) => { const from = performance.now(); for (let i = 0; i < 10; i++) window.__BRAVE_EVENT__(event); document.body.offsetHeight; return (performance.now() - from) / 10; };
  const time = run({ event: 'bookmarks_list', bookmarks: many, is_current_bookmarked: false });
  window.__BRAVE_EVENT__({ event: 'bookmarks_list', bookmarks: [], is_current_bookmarked: false });
  return time.toFixed(2);
})()
'@
Show 'drawing 300 bookmarks' (In-Interface $lists) 'ms'
Stop-Browser
"  = size of the program                            {0,8:n1} MB" -f ((Get-Item $Exe).Length / 1MB)
if (Test-Path "$Data\adblock.dat") { Copy-Item "$Data\adblock.dat" (Join-Path (Split-Path $Program) 'lists.dat') -Force }
Complete-Test
