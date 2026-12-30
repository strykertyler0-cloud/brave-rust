param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Settings, bookmarks and history are there again after a restart.
Start-Browser
Set-Settings @{ theme = 'light'; accent = 'plum'; tab_layout = 'vertical'; zoom_percent = 125; search_engine = @{ kind = 'brave' }; startup_mode = 'pages'; startup_pages = @((Site 11), (Site 12)) }
$look = "(({ theme, accent, layout }) => [theme, accent, layout].join())(document.documentElement.dataset)"
Wait-Equal 'the look changes at once' { In-Interface $look } 'light,plum,vertical'
Open-Tab 5
In-Interface "document.getElementById('btn-star').click(); 1" | Out-Null
Wait-Equal 'the star makes a bookmark' { In-Interface "document.getElementById('bookmarks-bar').textContent.includes('Page 5')" } True
1..4 | ForEach-Object { Send-Command @{ cmd = 'navigate'; input = (Site $_) }; $null = Get-Page "0\.${_}:"; Start-Sleep -Milliseconds 400 }
Send-Command @{ cmd = 'open_builtin'; page = 'history'; section = '' }
$visits = "[...document.querySelectorAll('#history-list .visit .text > span')].map((v) => v.textContent).join()"
Wait-Equal 'history has every page, newest first' { In-Interface $visits } 'Page 4,Page 3,Page 2,Page 1,Page 5'
In-Interface "document.querySelectorAll('.visit input')[1].click(); document.getElementById('history-remove').click(); 1" | Out-Null
Wait-Equal 'one is removed' { In-Interface $visits } 'Page 4,Page 2,Page 1,Page 5'
Stop-Browser

Start-Browser
Wait-Equal 'the chosen pages open' { Get-Titles } 'Page 11,Page 12'
Assert-Equal 'the look is the same' (In-Interface $look) 'light,plum,vertical'
Assert-Equal 'the bookmark is there' (In-Interface "document.getElementById('bookmarks-bar').textContent.includes('Page 5')") True
Send-Command @{ cmd = 'open_builtin'; page = 'history'; section = '' }
Wait-Equal 'what was removed from history stays away' { (In-Interface $visits) -match 'Page 3' } False
Send-Command @{ cmd = 'open_builtin'; page = 'settings'; section = 'appearance' }
Wait-Equal 'the zoom is kept' { In-Interface "document.getElementById('set-zoom').textContent" } '125%'
Stop-Browser
Complete-Test
