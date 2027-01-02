param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The bar under the mouse and the keyboard: every button, the topmost pixel, dragging.
# How tabs move meanwhile is tested in `src/bar`.
function Test-Open([string]$Pop) { In-Interface "!document.getElementById('pop-$Pop').hidden" }
function Get-Menu { In-Interface "[...document.querySelectorAll('#pop-tab .item')].length" }
function Close-All { In-Interface "__BRAVE_EVENT__({ event: 'bar_touched' }); 1" | Out-Null }
# Nothing may lie on anything else, be cut off or leave the window.
function Find-Flaws {
    $parts = @(Get-Bar | Where-Object { $_.W -gt 0 })
    $inner = '^(close-|sound-|engine|shields|zoom|addthis|split|logins)'
    foreach ($a in $parts) {
        if (-not $a.Name) { "$($a.Key) has no name" }
        if ($a.X -lt -0.5 -or $a.Y -lt -0.5) { "$($a.Key) leaves the window" }
        foreach ($b in $parts) {
            if ($a.Key -ge $b.Key -or $a.Window -ne $b.Window -or $a.Key -match $inner -or $b.Key -match $inner) { continue }
            $w = [Math]::Min($a.X + $a.W, $b.X + $b.W) - [Math]::Max($a.X, $b.X); $h = [Math]::Min($a.Y + $a.H, $b.Y + $b.H) - [Math]::Max($a.Y, $b.Y)
            if ($w -gt 1 -and $h -gt 1) { "$($a.Key) and $($b.Key) overlap by $([int]$w) x $([int]$h)" }
        }
    }
}

Start-Browser
Set-Settings @{ motion = 'on'; tab_layout = 'top'; show_home = $true }
2..5 | ForEach-Object { Open-Tab $_ }
Wait-Equal 'the tabs are along the top' { Get-Titles } 'New tab,Page 2,Page 3,Page 4,Page 5'

# The buttons, by mouse.
foreach ($pop in 'menu', 'shields') {
    Press-Bar $pop
    Wait-Equal "$pop opens" { Test-Open $pop } True
    Wait-Equal 'and its button shows that' { (Get-Part $pop).State } 'Open'
    Press-Bar $pop
    Wait-Equal 'pressed again it closes' { Test-Open $pop } False
}
Press-Bar 'menu'; Wait-Equal 'the menu is open' { Test-Open 'menu' } True
Press-Bar 'address'
Wait-Equal 'a press elsewhere closes it' { Test-Open 'menu' } False
Wait-Equal 'and the address can be typed over' { Test-Typing } True
Send-Key 0x1B; Send-Key 0x1B
Wait-Equal 'Escape leads back to the page' { Test-Typing } False
Press-Bar 'star'
Wait-Equal 'the star keeps the page' { (Get-Part 'star').On; Get-Marks } 'True Page 5'
Press-Bar 'star'
Wait-Equal 'and forgets it' { (Get-Part 'star').On } False
Press-Bar 'home'
Wait-Equal 'home is a new tab' { Get-Titles } 'New tab,Page 2,Page 3,Page 4,New tab'
Press-Bar 'back'
Wait-Equal 'back leads to the page' { Get-Titles } 'New tab,Page 2,Page 3,Page 4,Page 5'
Press-Bar 'home' 'Middle'
Wait-Equal 'the middle button opens it behind this one' { "$((Get-Tabs).Count) $(Get-Chosen)" } '6 Page 5'
Press-Bar (Get-Tabs)[-1].Key 'Middle'
Wait-Equal 'and closes a tab' { (Get-Tabs).Count } 5
Press-Bar 'tabsearch'
Wait-Equal 'the list of tabs opens' { In-Interface "document.body.classList.contains('panel-open')" } True
Press-Bar 'tabsearch'
Wait-Equal 'and closes' { In-Interface "document.body.classList.contains('panel-open')" } False

# Typing.
Press-Bar 'address'
Add-Text 'page'
Wait-Equal 'while typing there are suggestions' { [Bar]::Find($Browser.Id, 'BraveRustFloat').Count } 1
Press-Bar 'engine'
Wait-Equal 'the menu of search engines takes their place' { "$(Test-Open 'tab') $([Bar]::Find($Browser.Id, 'BraveRustFloat').Count)" } 'True 0'
Close-All
Wait-Equal 'without it nobody types any more' { Test-Typing } False
Press-Bar 'address'; Add-Text 'e'
Wait-Equal 'and the typing goes on' { "$(Get-Address) $([Bar]::Find($Browser.Id, 'BraveRustFloat').Count)" } 'e 1'
Send-Key 0x1B
Wait-Equal 'Escape brings back what was typed' { "$(Get-Address) $([Bar]::Find($Browser.Id, 'BraveRustFloat').Count)" } 'e 0'
Press-Bar (Get-Tabs)[1].Key
Wait-Equal 'another tab has its own address' { Get-Address } (Site 2)
Wait-Equal 'and nothing floats any more' { [Bar]::Find($Browser.Id, 'BraveRustFloat').Count } 0
Press-Bar 'address'; Add-Text 'Page 4'
Wait-Equal 'an open tab is found by its name' { [Bar]::Find($Browser.Id, 'BraveRustFloat').Count } 1
Send-Key 0x28; Send-Key 0x0D
Wait-Equal 'and chosen with the arrows and Enter' { Get-Chosen } 'Page 4'
Press-Bar (Get-Tabs)[1].Key
Wait-Equal 'the second tab again' { Get-Chosen } 'Page 2'
Press-Bar 'address'; Add-Text "127.0.0.6:$SitePort/page"; Send-Key 0x0D
Wait-Equal 'an address that is typed opens' { Get-Titles } 'New tab,Page 6,Page 3,Page 4,Page 5'

# Menus of a tab and a group, and folding.
Press-Bar (Get-Tabs)[2].Key 'Right'
Wait-Equal 'the right button opens the menu of a tab' { (Test-Open 'tab') -and (Get-Menu) -gt 8 } True
Close-All
Send-Command @{ cmd = 'create_group'; tab_ids = @((Get-TabId 'Page 3'), (Get-TabId 'Page 4')); name = 'Work'; color = 'tide' }
Wait-Equal 'a group has its label' { (Get-Bar | Where-Object { $_.Key -like 'group-*' }).Name } 'Work, 2 tabs'
$group = (Get-Bar | Where-Object { $_.Key -like 'group-*' }).Key
Press-Bar $group
Wait-Equal 'a press on it folds its tabs' { Get-Titles } 'New tab,Page 6,Page 5'
Press-Bar $group
Wait-Equal 'and opens them again' { Get-Titles } 'New tab,Page 6,Page 3,Page 4,Page 5'
Press-Bar $group 'Right'
Wait-Equal 'the right button opens its menu' { Test-Open 'group' } True
Close-All

# Dragging.
function Find-Tab([string]$Title) { Get-Tabs | Where-Object { $_.Name -eq $Title } | Select-Object -First 1 }
$from = Find-Tab 'Page 6'; $to = Find-Tab 'New tab'
Move-Held $from.Window (Get-Middle $from) (Get-Middle $to 0.2)
Wait-Equal 'a tab can be dragged to another place' { Get-Strip } 'Page 6,New tab,Page 3:Work,Page 4:Work,Page 5'
$from = Find-Tab 'Page 5'; $to = Find-Tab 'Page 4'
Move-Held $from.Window (Get-Middle $from) (Get-Middle $to 0.3)
Wait-Equal 'and into a group' { Get-Strip } 'Page 6,New tab,Page 3:Work,Page 5:Work,Page 4:Work'
$from = Find-Tab 'Page 4'
Move-Held $from.Window (Get-Middle $from) @(1100, 20)
Wait-Equal 'and out of it' { Get-Strip } 'Page 6,New tab,Page 3:Work,Page 5:Work,Page 4'
$from = Get-Part $group
Move-Held $from.Window (Get-Middle $from) @(20, 20)
Wait-Equal 'a group moves with its tabs' { Get-Strip } 'Page 3:Work,Page 5:Work,Page 6,New tab,Page 4'
Press-Bar (Find-Tab 'Page 6').Key
Start-Sleep -Milliseconds 300
$from = Find-Tab 'Page 4'
Move-Held $from.Window (Get-Middle $from) @(200, 500)
Wait-Equal 'over the page it is shown beside it' { [bool](Get-Part 'split') } True
Assert-Equal 'nothing of the drags is left' ([Bar]::Find($Browser.Id, 'BraveRustFloat').Count) 0
Press-Bar 'split'
Wait-Equal 'with a button for the two' { Get-Menu } 3
Close-All
Send-Command @{ cmd = 'unsplit' }
Wait-Equal 'alone again' { [bool](Get-Part 'split') } False

# The pointer all the way up, in a window that fills the screen.
if ((Get-Part 'maximize').Name -ne 'Restore') { Press-Bar 'maximize' }
Wait-Equal 'the window fills the screen' { (Get-Part 'maximize').Name } 'Restore'
Start-Sleep -Milliseconds 400
foreach ($title in 'Page 3', 'Page 4') {
    Press-Bar (Find-Tab $title).Key 'Left' 0.3 0
    Wait-Equal "a click at the topmost pixel selects $title" { Get-Chosen } $title
}
$box = [Bar]::Place((Get-Part 'newtab').Window)
Assert-Equal 'which is the first one of the screen' $box.top 0
Press-Bar ((Find-Tab 'Page 5').Key -replace 'tab', 'close') 'Left' 0.5 0
Wait-Equal 'the close button works from there too' { Get-Titles } 'Page 3,Page 6,New tab,Page 4'
Press-Bar 'newtab' 'Left' 0.5 0
Wait-Equal 'and so does the one for a new tab' { Get-Titles } 'Page 3,Page 6,New tab,Page 4,New tab'
Assert-Equal 'everything has its place' ((Find-Flaws) -join '; ') ''

# With the keyboard.
Wait-Equal 'the cursor is in the address bar' { Test-Typing } True
Send-Key 0x09
Wait-Equal 'Tab leads to the buttons behind it' { [Bar]::Focus($Browser.Id) } 'BraveRustBar'

# Few and many, wide and narrow, at the top and at the side.
foreach ($round in @('top', $false), @('vertical', $false), @('vertical', $true)) {
    Set-Settings @{ tab_layout = $round[0]; sidebar_collapsed = $round[1] }
    foreach ($width in 1300, 620) {
        $Browser.Refresh(); [void][Native]::ShowWindow($Browser.MainWindowHandle, 9); [void][Native]::MoveWindow($Browser.MainWindowHandle, 20, 20, $width, 560, $true)
        Start-Sleep -Milliseconds 400
        Assert-Equal "everything has its place: $($round -join ', '), $width wide" ((Find-Flaws) -join '; ') ''
    }
    1..8 | ForEach-Object { Send-Command @{ cmd = 'new_tab'; background = $true } }
    Start-Sleep -Milliseconds 400
    Assert-Equal 'with more tabs as well' ((Find-Flaws) -join '; ') ''
}
Press-Bar 'foot-4'
Wait-Equal 'the settings are at the foot' { Get-Chosen } 'Settings'
Stop-Browser
Complete-Test
