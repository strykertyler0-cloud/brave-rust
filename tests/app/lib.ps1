# What every test in `cases` uses. A test starts the real program with a profile of its own
# and looks at it, and at the pages in it, through the engine's DevTools.
param([Parameter(Mandatory)][string]$Program, [Parameter(Mandatory)][int]$SitePort, [Parameter(Mandatory)][string]$Folder)

Set-StrictMode -Version 2
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class Native {
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr window, int how);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindow(string kind, string title);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowEx(IntPtr parent, IntPtr after, string kind, string title);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr window, uint message, IntPtr a, IntPtr b);
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr window, int x, int y, int width, int height, bool redraw);
}
'@

$script:Browser = $null
$script:Failures = 0
$script:EngineOptions = ''
$script:Exe = Join-Path $Folder 'brave-rust.exe'
$script:Data = Join-Path $Folder 'data'
# A port that is free now. Each test has its own, so they can run side by side.
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$listener.Start(); $script:ToolsPort = $listener.LocalEndpoint.Port; $listener.Stop()

New-Item -ItemType Directory -Force $Folder | Out-Null
Copy-Item $Program $Exe
$loader = Join-Path (Split-Path $Program) 'WebView2Loader.dll'
if (Test-Path $loader) { Copy-Item $loader $Folder }

# ---- Results ------------------------------------------------------------------------

function Assert-Equal([string]$What, $Got, $Wanted) {
    if ("$Got" -ceq "$Wanted") { "  ok    $What"; return }
    $script:Failures++
    "  FAIL  $What", "        got:    $Got", "        wanted: $Wanted"
}

# Waits until `Probe` gives what is wanted: a slow machine is no failure, a wrong answer is.
# (PowerShell shows the names in here to `Probe` as well, so a test should not use them.)
function Wait-Equal([string]$What, [scriptblock]$Probe, $Wanted, [int]$Seconds = 12) {
    $end = [DateTime]::Now.AddSeconds($Seconds); $got = $null
    do {
        try { $got = & $Probe } catch { $got = "error: $($_.Exception.Message)" }
        if ("$got" -ceq "$Wanted") { break }
        Start-Sleep -Milliseconds 120
    } while ([DateTime]::Now -lt $end)
    Assert-Equal $What $got $Wanted
}

function Complete-Test {
    if (Test-Path "$Data\brave-rust.log") {
        $panics = @(Get-Content "$Data\brave-rust.log" | Where-Object { $_ -match ' panic ' })
        Assert-Equal 'the log has no crash' ($panics -join '; ') ''
    }
    "result: $Failures failed"
    exit [Math]::Min(1, $Failures)
}

# ---- DevTools -----------------------------------------------------------------------

# `Get-FileHash` is missing when a newer PowerShell started this one.
function Get-Sum([string]$File) { [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash([IO.File]::ReadAllBytes($File))) }

function Get-Pages {
    try { @((Invoke-RestMethod "http://127.0.0.1:$ToolsPort/json/list" -TimeoutSec 3) | ForEach-Object { $_ } | Where-Object { $_.type -eq 'page' }) }
    catch { @() }
}

function Get-Page([string]$Address, [int]$Seconds = 15) {
    $end = [DateTime]::Now.AddSeconds($Seconds)
    do {
        $page = Get-Pages | Where-Object { $_.url -match $Address } | Select-Object -First 1
        if ($page) { return $page }
        Start-Sleep -Milliseconds 80
    } while ([DateTime]::Now -lt $end)
    throw "there is no page $Address"
}

function Invoke-DevTools($Page, [string]$Method, [hashtable]$Params = @{}) {
    $socket = [Net.WebSockets.ClientWebSocket]::new(); $none = [Threading.CancellationToken]::None
    try {
        $socket.ConnectAsync([Uri]$Page.webSocketDebuggerUrl, $none).Wait()
        $bytes = [Text.Encoding]::UTF8.GetBytes((@{ id = 1; method = $Method; params = $Params } | ConvertTo-Json -Depth 8 -Compress))
        $socket.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, $none).Wait()
        $buffer = [byte[]]::new(65536)
        while ($true) {
            $message = [IO.MemoryStream]::new()
            do {
                $part = $socket.ReceiveAsync([ArraySegment[byte]]::new($buffer), $none)
                if (-not $part.Wait(20000)) { throw "no answer to $Method" }
                $message.Write($buffer, 0, $part.Result.Count)
            } until ($part.Result.EndOfMessage)
            $answer = [Text.Encoding]::UTF8.GetString($message.ToArray()) | ConvertFrom-Json
            if (-not $answer.PSObject.Properties['id']) { continue }
            if ($answer.PSObject.Properties['error']) { throw $answer.error.message }
            return $answer.result
        }
    } finally { $socket.Dispose() }
}

function Invoke-Script($Page, [string]$Code) {
    $answer = Invoke-DevTools $Page 'Runtime.evaluate' @{ expression = $Code; awaitPromise = $true; returnByValue = $true; userGesture = $true }
    if ($answer.PSObject.Properties['exceptionDetails']) { throw "script: $($answer.exceptionDetails.exception.description)" }
    if ($answer.result.PSObject.Properties['value']) { $answer.result.value }
}

# In the page of a website, and in the browser's own interface.
function In-Site([int]$Site, [string]$Code) { Invoke-Script (Get-Page "^http://127\.0\.0\.${Site}:") $Code }
function In-Interface([string]$Code) { Invoke-Script (Get-Page 'chrome-ui') $Code }

# ---- The browser -------------------------------------------------------------------

function Start-Browser([string[]]$With = @()) {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$ToolsPort --remote-allow-origins=* $EngineOptions"
    $all = @('--portable', '--no-first-run') + $With
    $script:Browser = Start-Process $Exe -ArgumentList $all -WorkingDirectory $Folder -PassThru
    # Without this, the exit code is lost.
    $null = $Browser.Handle
    $null = Get-Page 'chrome-ui' 30
    $end = [DateTime]::Now.AddSeconds(15)
    while (-not (In-Interface "!!document.querySelector('.tab')") -and [DateTime]::Now -lt $end) { Start-Sleep -Milliseconds 60 }
    In-Interface "window.testErrors ??= (addEventListener('error', (e) => testErrors.push(e.message)), []); 1" | Out-Null
}

# The browser that runs from this test's folder, after it has started itself again.
function Find-Browser([int]$Not = 0, [int]$Seconds = 15) {
    $end = [DateTime]::Now.AddSeconds($Seconds)
    do {
        $found = Get-Process brave-rust -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $Exe -and $_.Id -ne $Not } | Select-Object -First 1
        if ($found) { $script:Browser = $found; $null = $found.Handle; return }
        Start-Sleep -Milliseconds 120
    } while ([DateTime]::Now -lt $end)
    throw 'the browser did not start itself again'
}

function Stop-Browser {
    Assert-Equal 'the interface had no errors' (In-Interface "(window.testErrors || []).join('; ')") ''
    Send-Command @{ cmd = 'exit_app' }
    Assert-Equal 'the browser closes' ($Browser.WaitForExit(15000)) True
    if (-not $Browser.HasExited) { $Browser.Kill() }
    # The engine still writes for a moment.
    Start-Sleep -Milliseconds 700
}

function Send-Command([hashtable]$Command) {
    $json = ($Command | ConvertTo-Json -Depth 8 -Compress) | ConvertTo-Json
    In-Interface "window.ipc.postMessage($json); 1" | Out-Null
}

function Set-Settings([hashtable]$Settings) { Send-Command @{ cmd = 'update_settings'; settings = $Settings }; Start-Sleep -Milliseconds 300 }

function Site([int]$Number, [string]$Path = '/page') { "http://127.0.0.${Number}:$SitePort$Path" }

function Open-Tab([int]$Number, [string]$Path = '/page') {
    Send-Command @{ cmd = 'new_tab'; url = (Site $Number $Path) }
    $null = Get-Page "^http://127\.0\.0\.${Number}:"
    Start-Sleep -Milliseconds 250
}

function Get-Titles { In-Interface "[...document.querySelectorAll('.tab .title')].map((t) => t.textContent).join()" }
function Get-TabId([string]$Title) {
    $end = [DateTime]::Now.AddSeconds(8)
    do {
        # A page has its title only after a moment.
        $id = In-Interface "[...document.querySelectorAll('.tab')].find((t) => t.querySelector('.title').textContent === '$Title')?.dataset.id ?? ''"
        if ($id) { return [int]$id }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::Now -lt $end)
    throw "no tab is called $Title, only $(Get-Titles)"
}
function Get-Address { In-Interface "document.getElementById('omnibox-display').textContent" }
