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
Complete-Test
