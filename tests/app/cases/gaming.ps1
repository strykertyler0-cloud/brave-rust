param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Stepping aside for games: how far, what comes back afterwards, and what is shown of it.
function Get-Asleep { [int](In-Interface "document.querySelectorAll('.tab.asleep').length") }
function Get-Text([string]$Id) { In-Interface "document.getElementById('$Id').textContent" }

Start-Browser
Set-Settings @{ motion = 'off' }
2..4 | ForEach-Object { Open-Tab $_ }

# A little: tabs go on.
Set-Settings @{ game_mode = 'light' }
Send-Command @{ cmd = 'set_gaming'; on = $true }
Wait-Equal 'the toolbar shows gaming mode' { In-Interface "!document.getElementById('btn-gaming').hidden" } True
Start-Sleep -Milliseconds 800
Assert-Equal 'stepping aside a little leaves the tabs alone' (Get-Asleep) 0

# Further, while it runs: tabs that were just used are only paused.
Set-Settings @{ game_mode = 'usual' }
Wait-Equal 'normally the tabs in the background sleep' { Get-Asleep } 2
Assert-Equal 'the one on screen does not' (In-Interface "document.querySelector('.tab[aria-selected=true]').classList.contains('asleep')") False
Send-Command @{ cmd = 'set_gaming'; on = $false }
Wait-Equal 'afterwards they are back at work' { Get-Asleep } 0
Wait-Equal 'and really are: a page answers' { In-Site 2 'document.title' } 'Page 2'

# All the way: they are unloaded.
Set-Settings @{ game_mode = 'strong' }
Send-Command @{ cmd = 'set_gaming'; on = $true }
Wait-Equal 'all the way unloads them' { @(Get-Pages | Where-Object { $_.url -match '^http://127' }).Count } 1
Send-Command @{ cmd = 'set_gaming'; on = $false }
Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'Page 2') }
Wait-Equal 'an unloaded tab comes back when it is chosen' { In-Site 2 'document.title' } 'Page 2'

# At a glance.
In-Interface "document.getElementById('btn-menu').click(); [...document.querySelectorAll('#pop-menu .item')].find((i) => i.textContent.startsWith('Performance')).click(); 1" | Out-Null
Wait-Equal 'the performance window opens' { In-Interface "document.getElementById('pop-performance').checkVisibility()" } True
Wait-Equal 'it measures' { (Get-Text 'perf-memory') -match '\d' } True
Wait-Equal 'and lists tabs' { [int](In-Interface "document.querySelectorAll('#perf-list li').length") -ge 1 } True
Assert-Equal 'the tab on screen cannot be put to sleep there' (In-Interface "[...document.querySelectorAll('#perf-list li')].find((l) => l.textContent.includes('Page 2')).lastElementChild.disabled") True
In-Interface "document.getElementById('perf-game').click(); 1" | Out-Null
Wait-Equal 'gaming mode starts from there' { Get-Text 'perf-game' } 'End gaming mode'
In-Interface "document.getElementById('perf-game').click(); 1" | Out-Null
Wait-Equal 'and ends' { Get-Text 'perf-game' } 'Gaming mode'

# Rules of single games.
Set-Settings @{ games = @(@{ program = 'chess'; name = 'Chess'; mode = ''; is_added = $true }, @{ program = 'chess'; name = 'Twice' }, @{ program = 'race'; name = 'Race'; mode = 'nonsense'; limit_kb = 512 }) }
Send-Command @{ cmd = 'open_builtin'; page = 'settings'; section = 'performance' }
Wait-Equal 'the games are listed, each once' { In-Interface "[...document.querySelectorAll('#game-list .text > span')].map((s) => s.textContent).join()" } 'Chess,Race'
In-Interface "(() => { const s = document.querySelector('#game-list select'); s.value = 'off'; s.onchange(); return 1; })()" | Out-Null
Send-Command @{ cmd = 'list_programs' }
Start-Sleep -Milliseconds 500
Assert-Equal 'a rule is kept' (In-Interface "document.querySelector('#game-list select').value") 'off'
In-Interface "document.querySelector('#game-list li .act').click(); 1" | Out-Null
Wait-Equal 'and can be removed' { In-Interface "document.querySelectorAll('#game-list li').length" } 1

Stop-Browser
Start-Browser
Send-Command @{ cmd = 'open_builtin'; page = 'settings'; section = 'performance' }
Wait-Equal 'the next start knows the game' { In-Interface "document.querySelector('#game-list .text > span')?.textContent" } 'Race'
Assert-Equal 'with its downloads' (In-Interface "document.querySelectorAll('#game-list select')[1].value") '512'
Stop-Browser
Complete-Test
