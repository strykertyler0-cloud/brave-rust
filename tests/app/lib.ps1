# What every test in `cases` uses. A test starts the real program with a profile of its own
# and looks at it: at the pages through the engine's DevTools, at the bar like a screen reader.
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
# A page can be found before it is there, above all when many tests run at once.
function Wait-Loaded($Page, [string]$IsThere) {
    $end = [DateTime]::Now.AddSeconds(5)
    while (-not (Invoke-Script $Page $IsThere) -and [DateTime]::Now -lt $end) { Start-Sleep -Milliseconds 40 }
}
function In-Site([int]$Site, [string]$Code) { $page = Get-Page "^http://127\.0\.0\.${Site}:"; Wait-Loaded $page "document.readyState == 'complete'"; Invoke-Script $page $Code }
function In-Interface([string]$Code) { $page = Get-Page 'chrome-ui'; Wait-Loaded $page "document.readyState != 'loading' && !!window.ipc"; Invoke-Script $page $Code }

# ---- The browser -------------------------------------------------------------------

function Start-Browser([string[]]$With = @()) {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$ToolsPort --remote-allow-origins=* $EngineOptions"
    $all = @('--portable', '--no-first-run') + $With
    $script:Browser = Start-Process $Exe -ArgumentList $all -WorkingDirectory $Folder -PassThru
    # Without this, the exit code is lost.
    $null = $Browser.Handle
    $null = Get-Page 'chrome-ui' 30
    $end = [DateTime]::Now.AddSeconds(15)
    while (-not (Get-Titles) -and [DateTime]::Now -lt $end) { Start-Sleep -Milliseconds 60 }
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

# ---- The bar -------------------------------------------------------------------------
# The program draws the tabs, the toolbar and the bookmarks itself. They are read the way a
# screen reader does it, and pressed with the messages that a mouse causes.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, WindowsBase
Add-Type -ReferencedAssemblies UIAutomationClient, UIAutomationTypes, WindowsBase -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
using System.Windows.Automation;
public class Part { public string Key, Name, Value, State, Help; public bool On, Off; public IntPtr Window; public double X, Y, W, H; }
public static class Bar {
    [StructLayout(LayoutKind.Sequential)] public struct Box { public int left, top, right, bottom; }
    [StructLayout(LayoutKind.Sequential)] public struct Thread { public int size, flags; public IntPtr active, focus, capture, menu, moved, caret; public Box place; }
    delegate bool Each(IntPtr window, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumWindows(Each each, IntPtr data);
    [DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr window, Each each, IntPtr data);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
    [DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Box box);
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr window, out int process);
    [DllImport("user32.dll")] static extern bool GetGUIThreadInfo(uint thread, ref Thread about);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint message, IntPtr a, IntPtr b);

    public static string KindOf(IntPtr window) { var name = new StringBuilder(64); GetClassName(window, name, 64); return name.ToString(); }
    /// The windows of a program of a kind that can be seen, those within others as well.
    public static List<IntPtr> Find(int process, string kind) {
        var found = new List<IntPtr>();
        Each look = (w, d) => { if (IsWindowVisible(w) && KindOf(w) == kind) found.Add(w); return true; };
        EnumWindows((w, d) => { int owner; GetWindowThreadProcessId(w, out owner); if (owner == process) { look(w, d); EnumChildWindows(w, look, d); } return true; }, IntPtr.Zero);
        return found;
    }
    public static Box Place(IntPtr window) { Box box; GetWindowRect(window, out box); return box; }
    /// What kind of window has the keyboard.
    public static string Focus(int process) {
        foreach (var window in Find(process, "BraveRustBar")) {
            int owner; var about = new Thread(); about.size = Marshal.SizeOf(about);
            if (GetGUIThreadInfo(GetWindowThreadProcessId(window, out owner), ref about)) return KindOf(about.focus);
        }
        return "";
    }
    static object Get(AutomationElement e, AutomationProperty p) { var v = e.GetCachedPropertyValue(p, true); return v == AutomationElement.NotSupported ? null : v; }
    public static List<Part> Read(int process) {
        var parts = new List<Part>();
        var ask = new CacheRequest();
        foreach (var p in new[] { AutomationElement.AutomationIdProperty, AutomationElement.NameProperty, AutomationElement.BoundingRectangleProperty, AutomationElement.IsEnabledProperty,
            AutomationElement.ItemStatusProperty, AutomationElement.HelpTextProperty, ValuePattern.ValueProperty, SelectionItemPattern.IsSelectedProperty, TogglePattern.ToggleStateProperty }) ask.Add(p);
        foreach (var window in Find(process, "BraveRustBar")) {
            Box box; GetWindowRect(window, out box);
            AutomationElementCollection all;
            using (ask.Activate()) all = AutomationElement.FromHandle(window).FindAll(TreeScope.Children, Condition.TrueCondition);
            foreach (AutomationElement e in all) {
                var key = Get(e, AutomationElement.AutomationIdProperty) as string;
                if (string.IsNullOrEmpty(key)) continue;
                // A tab that is scrolled away has no place.
                var r = (Get(e, AutomationElement.BoundingRectangleProperty) as System.Windows.Rect?) ?? System.Windows.Rect.Empty;
                var toggle = Get(e, TogglePattern.ToggleStateProperty);
                parts.Add(new Part {
                    Key = key, Name = Get(e, AutomationElement.NameProperty) as string, Value = Get(e, ValuePattern.ValueProperty) as string,
                    State = Get(e, AutomationElement.ItemStatusProperty) as string, Help = Get(e, AutomationElement.HelpTextProperty) as string,
                    On = Equals(Get(e, SelectionItemPattern.IsSelectedProperty), true) || (toggle != null && (ToggleState)toggle == ToggleState.On),
                    Off = !(bool)Get(e, AutomationElement.IsEnabledProperty), Window = window,
                    X = r.IsEmpty ? 0 : r.X - box.left, Y = r.IsEmpty ? 0 : r.Y - box.top, W = r.IsEmpty ? 0 : r.Width, H = r.IsEmpty ? 0 : r.Height });
            }
        }
        return parts;
    }
    public static void Mouse(IntPtr window, uint message, int x, int y, int keys) { PostMessage(window, message, (IntPtr)keys, (IntPtr)((y << 16) | (x & 0xffff))); }
}
'@

# Tabs can be closed while it is read.
function Get-Bar {
    foreach ($try in 1..5) { try { return [Bar]::Read($Browser.Id) } catch { if ($try -eq 5) { throw }; Start-Sleep -Milliseconds 60 } }
}
function Get-Part([string]$Key) { Get-Bar | Where-Object { $_.Key -eq $Key } | Select-Object -First 1 }
function Get-Tabs { @(Get-Bar | Where-Object { $_.Key -like 'tab-*' }) }
function Get-Titles { (Get-Tabs | ForEach-Object { $_.Name }) -join ',' }
# With the name of the group a tab is in.
function Get-Strip { (Get-Tabs | ForEach-Object { $_.Name + ($_.Help -replace '^In the group ', ':') }) -join ',' }
function Get-Chosen { (Get-Tabs | Where-Object { $_.On } | ForEach-Object { $_.Name }) -join ',' }
function Get-Marks { (Get-Bar | Where-Object { $_.Key -like 'bookmark-*' } | ForEach-Object { $_.Name }) -join ',' }
function Get-TabId([string]$Title) {
    $end = [DateTime]::Now.AddSeconds(8)
    do {
        # A page has its title only after a moment.
        $tab = Get-Tabs | Where-Object { $_.Name -ceq $Title } | Select-Object -First 1
        if ($tab) { return [int]($tab.Key -replace '\D') }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::Now -lt $end)
    throw "no tab is called $Title, only $(Get-Titles)"
}
function Get-Address { (Get-Part 'address').Value }
# Whether what is typed goes to the address bar.
function Test-Typing { [Bar]::Find($Browser.Id, 'Edit').Count -eq 1 -and [Bar]::Focus($Browser.Id) -eq 'Edit' }
function Add-Text([string]$Text) {
    $end = [DateTime]::Now.AddSeconds(5)
    while (-not ($field = [Bar]::Find($Browser.Id, 'Edit') | Select-Object -First 1) -and [DateTime]::Now -lt $end) { Start-Sleep -Milliseconds 20 }
    foreach ($letter in $Text.ToCharArray()) { [void][Bar]::PostMessage($field, 0x102, [IntPtr][int]$letter, [IntPtr]1) }
}
function Send-Key([int]$Key) { [void][Bar]::PostMessage(([Bar]::Find($Browser.Id, 'Edit') | Select-Object -First 1), 0x100, [IntPtr]$Key, [IntPtr]1) }

# Press a part of the bar: the middle of it, or another place.
function Press-Bar([string]$Key, [string]$Button = 'Left', [double]$Part = 0.5, $Y = $null) {
    $at = Get-Part $Key
    if (-not $at) { throw "there is no $Key in the bar" }
    Press-At $at.Window ($at.X + $at.W * $Part) $(if ($null -ne $Y) { $Y } else { $at.Y + $at.H / 2 }) $Button
}
function Press-At([IntPtr]$Window, [double]$X, [double]$Y, [string]$Button = 'Left') {
    $down, $up, $held = @{ Left = 0x201, 0x202, 1; Right = 0x204, 0x205, 2; Middle = 0x207, 0x208, 16 }[$Button]
    [Bar]::Mouse($Window, 0x200, $X, $Y, 0)
    [Bar]::Mouse($Window, $down, $X, $Y, $held)
    [Bar]::Mouse($Window, $up, $X, $Y, 0)
}
# Take hold at one place and let go at another, both as `@(x, y)` of the same window.
function Move-Held([IntPtr]$Window, $From, $To, [switch]$Hold) {
    [Bar]::Mouse($Window, 0x200, $From[0], $From[1], 0)
    [Bar]::Mouse($Window, 0x201, $From[0], $From[1], 1)
    foreach ($share in 0.1, 0.5, 0.9, 1, 1) {
        [Bar]::Mouse($Window, 0x200, ($From[0] + ($To[0] - $From[0]) * $share), ($From[1] + ($To[1] - $From[1]) * $share), 1)
        Start-Sleep -Milliseconds 90
    }
    if (-not $Hold) { [Bar]::Mouse($Window, 0x202, $To[0], $To[1], 0) }
}
function Get-Middle($Part, [double]$Share = 0.5) { , @(($Part.X + $Part.W * $Share), ($Part.Y + $Part.H / 2)) }
# What a button of the bar opens, also while it is not there.
function Open-FromBar([string]$Name) { In-Interface "__BRAVE_EVENT__({ event: 'bar_pressed', name: '$Name', x: 300, y: 80 }); 1" | Out-Null }
