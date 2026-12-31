param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Groups, locks, closed tabs, sleep, and the tabs from last time.
$look = "[...document.querySelectorAll('.tab')].map((t) => t.querySelector('.title').textContent + (t.dataset.color ? ':' + t.dataset.color : '')).join()"
Start-Browser
2..5 | ForEach-Object { Open-Tab $_ }
Wait-Equal 'they open in order' { In-Interface $look } 'New tab,Page 2,Page 3,Page 4,Page 5'
Send-Command @{ cmd = 'create_group'; tab_ids = @((Get-TabId 'Page 2'), (Get-TabId 'Page 4')); name = 'Work'; color = 'tide' }
Wait-Equal 'a group keeps its tabs together' { In-Interface $look } 'New tab,Page 2:tide,Page 4:tide,Page 3,Page 5'
$locked = Get-TabId 'Page 4'
Send-Command @{ cmd = 'toggle_lock_tab'; tab_id = $locked }
Send-Command @{ cmd = 'close_tab'; tab_id = $locked }
Send-Command @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Page 2') }
Wait-Equal 'a locked tab stays, others close' { In-Interface $look } 'New tab,Page 4:tide,Page 3,Page 5'
Send-Command @{ cmd = 'reopen_closed_tab' }
Wait-Equal 'a closed tab comes back to its place' { In-Interface $look } 'New tab,Page 2:tide,Page 4:tide,Page 3,Page 5'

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

$here = "document.querySelector('.tab[aria-selected=true]').dataset.id"
Send-Command @{ cmd = 'duplicate_tab'; tab_id = $tab }
Wait-Equal 'a copy opens beside its page' { [int](In-Interface $here) -ne $tab } True
Send-Command @{ cmd = 'close_tab'; tab_id = [int](In-Interface $here) }
Wait-Equal 'closing it leads back there' { [int](In-Interface $here) } $tab

# Faster than the browser can answer.
$press = "((...titles) => { for (const title of titles) { const tab = [...document.querySelectorAll('.tab')].find((t) => t.querySelector('.title').textContent === title); for (const type of ['pointerdown', 'pointerup']) tab.dispatchEvent(new PointerEvent(type, { bubbles: true })); } return 1; })"
$chosen = "[...document.querySelectorAll('.tab[aria-selected=true]')].map((t) => t.querySelector('.title').textContent).join()"
In-Interface "$press('Page 2', 'Page 4', 'Page 5')" | Out-Null
Start-Sleep -Milliseconds 700
Wait-Equal 'of three quick presses the last one counts' { In-Interface $chosen } 'Page 5'
In-Interface "$press('Page 2', 'Page 5')" | Out-Null
Start-Sleep -Milliseconds 700
Wait-Equal 'and so does a quick way back' { In-Interface $chosen } 'Page 5'
Start-Sleep -Milliseconds 2500
Stop-Browser

Start-Browser
Assert-Equal 'nothing on the page asks about the last time' (In-Interface "/last time|reopen/i.test(document.getElementById('ntp').innerText)") False
In-Interface "document.getElementById('btn-menu').click(); 1" | Out-Null
Wait-Equal 'the tabs from last time are in the menu' { In-Interface "var item = [...document.querySelectorAll('#pop-menu .item')].find((b) => /from last time/.test(b.textContent)); item?.click(); !!item" } True
Wait-Equal 'and come back with their group' { (In-Interface $look) -match 'Page 2:tide,Page 4:tide,Page 3,Page 5' } True

# Resting on a sleeping tab wakes it before it is chosen; if nobody comes, it goes on sleeping.
# In a window too narrow for all tabs, a new one is wholly in sight.
$Browser.Refresh(); [void][Native]::ShowWindow($Browser.MainWindowHandle, 9); [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, 620, 520, $true)
Send-Command @{ cmd = 'new_tab' }
Start-Sleep -Milliseconds 700
Wait-Equal 'a new tab is in sight in a narrow window' { In-Interface "(() => { const list = document.getElementById('tabs').getBoundingClientRect(); const tab = document.querySelector('#tabs .tab[aria-selected=true]').getBoundingClientRect(); return tab.width > 100 && tab.left >= list.left && tab.right <= list.right + 0.5; })()" } True
$Browser.Refresh(); [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, 1300, 800, $true)
Start-Sleep -Milliseconds 400

$sleeps = "[...document.querySelectorAll('.tab')].find((t) => t.querySelector('.title').textContent === 'Page 3').classList.contains('asleep')"
Send-Command @{ cmd = 'sleep_tab'; tab_id = (Get-TabId 'Page 3') }
Wait-Equal 'a tab can be put to sleep' { In-Interface $sleeps } True
$middle = (In-Interface "((r) => [r.left + r.width / 2, r.top + r.height / 2].join())([...document.querySelectorAll('.tab')].find((t) => t.querySelector('.title').textContent === 'Page 3').getBoundingClientRect())") -split ','
$rest = @{ type = 'mouseMoved'; x = [double]$middle[0]; y = [double]$middle[1] }
Invoke-DevTools (Get-Page 'chrome-ui') 'Input.dispatchMouseEvent' $rest | Out-Null
# Only a computer with memory to spare loads it ahead.
$os = Get-CimInstance Win32_OperatingSystem
if ($os.FreePhysicalMemory / $os.TotalVisibleMemorySize -gt 0.45) {
    Wait-Equal 'and wakes when the pointer rests on it' { In-Interface $sleeps } False
    Wait-Equal 'but not for long if it is not chosen' { In-Interface $sleeps } True 40
}
Stop-Browser
Complete-Test
