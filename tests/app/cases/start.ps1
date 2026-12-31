param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Opening the browser, the cursor in the address bar, and links from other programs.
$focus = "document.activeElement.id"
$typed = "document.getElementById('omnibox').value"
function Add-Text([string]$Text) { Invoke-DevTools (Get-Page 'chrome-ui') 'Input.insertText' @{ text = $Text } | Out-Null }

Start-Browser
Wait-Equal 'the cursor is in the address bar at the start' { In-Interface $focus } 'omnibox'
Add-Text 'rust'
Assert-Equal 'typing goes there' (In-Interface $typed) 'rust'
Send-Command @{ cmd = 'navigate'; input = (Site 1) }
Wait-Equal 'an address opens' { In-Interface $focus; Get-Titles } ' Page 1'
Send-Command @{ cmd = 'new_tab' }
Wait-Equal 'the cursor is there in a new tab' { In-Interface $focus } 'omnibox'
Assert-Equal 'which is empty' (In-Interface $typed) ''
# On a slow computer the page can have the keyboard before the interface knows that it is there.
Add-Text 'rust'
In-Interface "(() => { const inner = window.__BRAVE_EVENT__; window.__BRAVE_EVENT__ = (e) => { if (e.event !== 'page_focused') inner(e); }; inner({ event: 'page_focused' }); return 1; })()" | Out-Null
Send-Command @{ cmd = 'navigate'; input = (Site 2) }
Wait-Equal 'the address bar follows a page that was quick' { In-Interface $focus; In-Interface "$typed.includes('127.0.0.2')" } ' True'
Send-Command @{ cmd = 'new_tab' }
Wait-Equal 'and is ready again after it' { In-Interface $focus; In-Interface $typed } 'omnibox '
Send-Command @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 2') }
Wait-Equal 'and the page can be closed behind it' { Get-Titles } 'Page 1,New tab'

# Windows starts the program anew for every link in another program.
$second = Start-Process $Exe -ArgumentList '--portable', (Site 2) -WorkingDirectory $Folder -PassThru
$null = $second.Handle
Assert-Equal 'a second start hands over and ends' ($second.WaitForExit(10000)) True
Wait-Equal 'and its link opens here' { Get-Titles } 'Page 1,New tab,Page 2'
Stop-Browser

Set-Content "$Data\instance.lock" 'left behind by a crash'
Start-Browser
Assert-Equal 'a lock file left behind does not matter' ([bool](Get-Titles)) True
Stop-Browser

# Another version works in the same folder, and starts the engine in its own way.
Start-Browser
$other = $Browser
Remove-Item "$Data\instance.lock"
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = '--another-version'
$blocked = Start-Process $Exe -ArgumentList '--portable', '--no-first-run' -WorkingDirectory $Folder -PassThru
$null = $blocked.Handle
Wait-Equal 'the user hears that another version is open' { (Get-Content "$Data\brave-rust.log" -Raw) -match 'the engine is used by .*brave-rust\.exe' } True 20
$dialog = [IntPtr]::Zero
Wait-Equal 'in a window' { $script:dialog = [Native]::FindWindow('#32770', 'Brave Rust'); $dialog -ne [IntPtr]::Zero } True
Assert-Equal 'the other version is left alone' ($other.HasExited) False
Send-Command @{ cmd = 'exit_app' }
$null = $other.WaitForExit(15000)
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$ToolsPort --remote-allow-origins=* $EngineOptions"
# TDM_CLICK_BUTTON, "Try again". The browser it starts inherits what this one was given,
# so it cannot be asked anything, but it can be seen to run.
[void][Native]::SendMessage($dialog, 0x466, [IntPtr]101, [IntPtr]::Zero)
Assert-Equal 'the first try ends' ($blocked.WaitForExit(15000)) True
Find-Browser -Not $blocked.Id
Wait-Equal 'and trying again works once that is closed' { $Browser.Refresh(); $Browser.MainWindowTitle -match 'Brave Rust' } True 20
Assert-Equal 'with a window that can be closed' ($Browser.CloseMainWindow() -and $Browser.WaitForExit(15000)) True
Complete-Test
