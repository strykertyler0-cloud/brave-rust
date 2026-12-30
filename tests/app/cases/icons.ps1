param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Bookmarks of websites that were never open get their icons, and those stay where they are.
function Get-Requests([int]$Number) { @((Invoke-RestMethod "http://127.0.0.1:$SitePort/log") -split "`n" | Where-Object { $_ -match "127\.0\.0\.${Number}/" }) }
$marks = "[...document.querySelectorAll('#bookmarks-bar-list .icon')].map((i) => i.querySelector('img')?.naturalWidth ? 'icon' : i.textContent).join()"
Start-Browser
Set-Settings @{ show_bookmarks_bar = $true; find_icons = $false }
foreach ($site in 41..43) { Send-Command @{ cmd = 'add_bookmark'; title = "Mark $site"; url = (Site $site '/never') } }
Wait-Equal 'without asking there are letters' { In-Interface $marks } '1,1,1'
Start-Sleep -Milliseconds 1300
Set-Settings @{ find_icons = $true }
In-Interface "document.querySelector('#bookmarks-bar-list button').dataset.same = 1" | Out-Null
Send-Command @{ cmd = 'toggle_side_panel'; panel = 'bookmarks' }
Wait-Equal 'icons are found in the usual place and where the front page says' { In-Interface $marks } 'icon,icon,1'
Wait-Equal 'in the panel as well' { In-Interface "document.querySelectorAll('#bookmarks-list .icon img').length" } 2
Assert-Equal 'nothing was drawn anew for it' (In-Interface "document.querySelector('#bookmarks-bar-list button').dataset.same") 1
$null = Get-Requests 1
Send-Command @{ cmd = 'toggle_side_panel'; panel = 'bookmarks' }
Send-Command @{ cmd = 'toggle_side_panel'; panel = 'bookmarks' }
Start-Sleep -Milliseconds 1800
Assert-Equal 'a website without an icon is not asked again' @(Get-Requests 43).Count 0
Send-Command @{ cmd = 'delete_browsing_data'; clear_history = $true; clear_cache = $false; clear_cookies = $false; hours = $null }
Start-Sleep -Milliseconds 600
Assert-Equal 'the icons of bookmarks outlast the history' (In-Interface $marks) 'icon,icon,1'
Stop-Browser
Start-Browser
Wait-Equal 'and the next start' { In-Interface $marks } 'icon,icon,1'
Stop-Browser
Complete-Test
