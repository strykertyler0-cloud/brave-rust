param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Started by Windows at sign-in: ready, but out of sight until somebody wants a window.
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$ToolsPort --remote-allow-origins=* $EngineOptions"
function Start-Again([string[]]$With) { $p = Start-Process $Exe -ArgumentList (@('--portable', '--no-first-run') + $With) -WorkingDirectory $Folder -PassThru; $null = $p.Handle; $p }
# Not `MainWindowHandle`: that also finds an empty helper window.
function Get-Window {
    $window = [IntPtr]::Zero; $owner = 0
    while (($window = [Native]::FindWindowEx([IntPtr]::Zero, $window, "Window Class", [NullString]::Value)) -ne [IntPtr]::Zero) {
        [void][Native]::GetWindowThreadProcessId($window, [ref]$owner)
        if ($owner -eq $Browser.Id -and [Native]::IsWindowVisible($window)) { return $true }
    }
    $false
}
$script:Browser = Start-Again '--ready'
$null = Get-Page 'chrome-ui' 30
foreach ($i in 1..25) { if (Get-Window) { break }; Start-Sleep -Milliseconds 120 }
Assert-Equal 'it shows no window' (Get-Window) False
$again = Start-Again '--ready'
Assert-Equal 'a second one like that ends' ($again.WaitForExit(10000)) True
Start-Sleep -Milliseconds 500
Assert-Equal 'and shows nothing either' (Get-Window) False
$watch = [Diagnostics.Stopwatch]::StartNew()
$asked = Start-Again @()
while (-not (Get-Window) -and $watch.ElapsedMilliseconds -lt 10000) { Start-Sleep -Milliseconds 5 }
Write-Host "a window after $($watch.ElapsedMilliseconds) ms"
Assert-Equal 'a normal start hands over' ($asked.WaitForExit(10000)) True
Assert-Equal 'and the window is there' (Get-Window) True
Wait-Equal 'with a new tab' { Get-Titles } 'New tab'
Wait-Equal 'and the cursor in the address bar' { In-Interface 'document.activeElement.id' } 'omnibox'
Send-Command @{ cmd = 'navigate'; input = (Site 1) }
Wait-Equal 'websites open in it' { Get-Titles } 'Page 1'
# With that chosen, nothing says that Windows has animations turned off, over the next message.
Set-Settings @{ motion = 'on' }
Set-Settings @{ ready_at_login = $true }
Wait-Equal 'only an installed copy may start with Windows' { (In-Interface "document.getElementById('pop-toast').textContent") -match 'installed' } True
Stop-Browser

$script:Browser = Start-Again '--ready'
$null = Get-Page 'chrome-ui' 30
Start-Sleep 2
$link = Start-Again (Site 3)
Assert-Equal 'a link from another program' ($link.WaitForExit(10000)) True
Wait-Equal 'opens in the waiting window' { Get-Titles } 'Page 3'
Stop-Browser
Complete-Test
