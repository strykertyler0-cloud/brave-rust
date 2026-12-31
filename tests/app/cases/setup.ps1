param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The installer's window, on every page of it. It only rehearses: nothing is installed.
$audit = [IO.File]::ReadAllText("$PSScriptRoot\..\audit.js")
function Start-Setup([string[]]$With) {
    $env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$ToolsPort --remote-allow-origins=*"
    $script:Browser = Start-Process $Exe -ArgumentList $With -WorkingDirectory $Folder -PassThru
    $null = $Browser.Handle
    $null = Get-Page 'chrome-ui' 90
    $end = [DateTime]::Now.AddSeconds(90)
    $isThere = { In-Interface "!!document.querySelector('.screen:not([hidden]) h1')" }
    while (-not (& $isThere) -and [DateTime]::Now -lt $end) { Start-Sleep -Milliseconds 100 }
    if (-not (& $isThere)) { throw 'the installer did not show its first page' }
    Start-Sleep -Milliseconds 900
}
function Look([string]$Page) {
    Assert-Equal "page '$Page' is shown" (In-Interface "document.querySelector('.screen:not([hidden])')?.dataset.step") $Page
    Assert-Equal "page '$Page' has no flaws" ((In-Interface $audit) -join "`n") ''
    # What lies on top of each button is the button itself.
    Assert-Equal "page '$Page' has buttons that answer" (In-Interface "[...document.querySelectorAll('.screen:not([hidden]) footer button:not([hidden])')].filter((b) => { const r = b.getBoundingClientRect(); return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) !== b; }).map((b) => b.id).join()") ''
}
function Press([string]$Id) { In-Interface "document.getElementById('$Id').click(); 1" | Out-Null }
function Wait-Page([string]$Page) { Wait-Equal "it goes on to '$Page'" { In-Interface "document.querySelector('.screen:not([hidden])')?.dataset.step" } $Page 25; Start-Sleep -Milliseconds 1400 }
function Close-Setup([string]$With) { Press $With; Assert-Equal "'$With' closes it" ($Browser.WaitForExit(10000)) True; Start-Sleep -Milliseconds 700 }

Start-Setup '--install', '--rehearse=0.0.1'
Look 'update'
Press 'btn-update'
Wait-Equal 'the logo fills up in one piece' { In-Interface "document.getElementById('emblem').dataset.state + new Set([...document.querySelectorAll('.mark path')].map((p) => getComputedStyle(p).transform)).size" } 'work1'
Wait-Page 'done'
Look 'done'
In-Interface "window.__SETUP__({ event: 'failed', message: 'The disk is full.' }); 1" | Out-Null
Wait-Page 'failed'
Look 'failed'
Close-Setup 'btn-give-up'

Start-Setup '--install', '--rehearse='
Look 'welcome'
Press 'btn-install'
Wait-Page 'done'
Look 'done'
Assert-Equal 'which ends with a whole logo' (In-Interface "getComputedStyle(document.getElementById('mark')).getPropertyValue('--full')") '104%'
In-Interface "document.getElementById('btn-close').click(); 1" | Out-Null
Assert-Equal 'it closes' ($Browser.WaitForExit(10000)) True
Start-Sleep -Milliseconds 700

Start-Setup '--uninstall', '--rehearse=0.0.1'
Look 'remove'
Close-Setup 'btn-keep'
Complete-Test
