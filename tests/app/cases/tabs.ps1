param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Groups, locks, closed tabs, sleep, and the tabs from last time.
Start-Browser
2..5 | ForEach-Object { Open-Tab $_ }
Wait-Equal 'they open in order' { Get-Strip } 'New tab,Page 2,Page 3,Page 4,Page 5'
Send-Command @{ cmd = 'create_group'; tab_ids = @((Get-TabId 'Page 2'), (Get-TabId 'Page 4')); name = 'Work'; color = 'tide' }
Wait-Equal 'a group keeps its tabs together' { Get-Strip } 'New tab,Page 2:Work,Page 4:Work,Page 3,Page 5'
$locked = Get-TabId 'Page 4'
Send-Command @{ cmd = 'toggle_lock_tab'; tab_id = $locked }
Send-Command @{ cmd = 'close_tab'; tab_id = $locked }
Send-Command @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 2') }
Wait-Equal 'a locked tab stays, others close' { Get-Strip } 'New tab,Page 4:Work,Page 3,Page 5'
Send-Command @{ cmd = 'reopen_closed_tab' }
Wait-Equal 'a closed tab comes back to its place' { Get-Strip } 'New tab,Page 2:Work,Page 4:Work,Page 3,Page 5'

$tab = Get-TabId 'Page 3'
Send-Command @{ cmd = 'select_tab'; tab_id = $tab }
Start-Sleep -Milliseconds 400
In-Site 3 'scrollTo(0, 1234); 1' | Out-Null
Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'Page 5') }
Start-Sleep -Milliseconds 300
Send-Command @{ cmd = 'sleep_tab'; tab_id = $tab }
Wait-Equal 'a tab that sleeps gives its page back' { @(Get-Pages | Where-Object { $_.url -match '127\.0\.0\.3:' }).Count } 0
Send-Command @{ cmd = 'select_tab'; tab_id = $tab }
Wait-Equal 'and wakes where it was' { In-Site 3 'Math.round(scrollY)' } 1234

Open-Tab 6 '/form'
Start-Sleep -Milliseconds 300
In-Site 6 "const text = document.getElementById('text'); text.value = 'half a letter'; text.dispatchEvent(new Event('input', { bubbles: true })); 1" | Out-Null
$form = Get-TabId 'Form'
Send-Command @{ cmd = 'select_tab'; tab_id = $tab }
Send-Command @{ cmd = 'sleep_tab'; tab_id = $form }
Start-Sleep -Milliseconds 900
Assert-Equal 'a page with typed text does not sleep' (In-Site 6 "document.getElementById('text').value") 'half a letter'
Send-Command @{ cmd = 'close_tab'; tab_id = $form }
Start-Sleep -Milliseconds 600

function Get-Here { [int]((Get-Tabs | Where-Object { $_.On }).Key -replace '\D') }
Send-Command @{ cmd = 'duplicate_tab'; tab_id = $tab }
Wait-Equal 'a copy opens beside its page' { (Get-Here) -ne $tab } True
Send-Command @{ cmd = 'close_tab'; tab_id = (Get-Here) }
Wait-Equal 'closing it leads back there' { (Get-Here) } $tab

# Faster than the browser can answer.
function Press-Tabs([string[]]$Titles) { foreach ($tab in @(foreach ($title in $Titles) { Get-Tabs | Where-Object { $_.Name -eq $title } })) { $at = Get-Middle $tab; Press-At $tab.Window $at[0] $at[1] } }
Press-Tabs 'Page 2', 'Page 4', 'Page 5'
Start-Sleep -Milliseconds 700
Wait-Equal 'of three quick presses the last one counts' { Get-Chosen } 'Page 5'
Press-Tabs 'Page 2', 'Page 5'
Start-Sleep -Milliseconds 700
Wait-Equal 'and so does a quick way back' { Get-Chosen } 'Page 5'
Start-Sleep -Milliseconds 2500
Stop-Browser

Start-Browser
Assert-Equal 'nothing on the page asks about the last time' (In-Interface "/last time|reopen/i.test(document.getElementById('ntp').innerText)") False
Press-Bar 'menu'
Wait-Equal 'the tabs from last time are in the menu' { In-Interface "var item = [...document.querySelectorAll('#pop-menu .item')].find((b) => /from last time/.test(b.textContent)); item?.click(); !!item" } True
Wait-Equal 'and come back with their group' { (Get-Strip) -match 'Page 2:Work,Page 4:Work,Page 3,Page 5' } True

# Resting on a sleeping tab wakes it before it is chosen; if nobody comes, it goes on sleeping.
# In a window too narrow for all tabs, a new one is wholly in sight.
$Browser.Refresh(); [void][Native]::ShowWindow($Browser.MainWindowHandle, 9); [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, 620, 520, $true)
Send-Command @{ cmd = 'new_tab' }
Start-Sleep -Milliseconds 700
Wait-Equal 'a new tab is in sight in a narrow window' { $tab = Get-Tabs | Where-Object { $_.On }; $tab.W -gt 100 -and $tab.X -ge 40 -and $tab.X + $tab.W -le (Get-Part 'newtab').X + 1 } True
$Browser.Refresh(); [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, 1300, 800, $true)
Start-Sleep -Milliseconds 400

function Test-Asleep { (Get-Tabs | Where-Object { $_.Name -eq 'Page 3' }).State -match 'Asleep' }
Send-Command @{ cmd = 'sleep_tab'; tab_id = (Get-TabId 'Page 3') }
Wait-Equal 'a tab can be put to sleep' { Test-Asleep } True
$reach = { Send-Command @{ cmd = 'reach_for'; tab_id = (Get-TabId 'Page 3') }; Test-Asleep }
# Only a computer with memory to spare loads it ahead.
$os = Get-CimInstance Win32_OperatingSystem
if ($os.FreePhysicalMemory / $os.TotalVisibleMemorySize -gt 0.45) {
    Wait-Equal 'and wakes when the pointer rests on it' $reach False
    Wait-Equal 'but not for long if it is not chosen' { Test-Asleep } True 40
}
Stop-Browser
Complete-Test
