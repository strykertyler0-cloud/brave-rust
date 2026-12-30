param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Going back and forth, and an address bar that cannot be fooled.
$EngineOptions = '--host-resolver-rules="MAP *.test 127.0.0.1"'
$place = "['btn-back','btn-forward'].map((b) => document.getElementById(b).disabled ? '-' : '+').join('') + ' ' + document.querySelector('.tab[aria-selected=true] .title').textContent"
function Step([string]$Command, [string]$Wanted) {
    Send-Command @{ cmd = $Command }
    Wait-Equal "$Command leads to $Wanted" { In-Interface $place } $Wanted
}

Start-Browser
Send-Command @{ cmd = 'navigate'; input = (Site 1) }
Wait-Equal 'the first page' { In-Interface $place } '+- Page 1'
Send-Command @{ cmd = 'navigate'; input = (Site 2) }
Wait-Equal 'the second page' { In-Interface $place } '+- Page 2'
Send-Command @{ cmd = 'navigate'; input = 'brave://history' }
Wait-Equal 'a page of the browser' { In-Interface $place } '+- History'
Step 'go_back' '++ Page 2'
Step 'go_back' '++ Page 1'
Step 'go_back' '-+ New tab'
Step 'go_forward' '++ Page 1'
Step 'go_forward' '++ Page 2'
Step 'go_forward' '+- History'

$long = 'accounts.google.com.' + ('secure-session-0123456789.' * 5) + 'evil.test'
Send-Command @{ cmd = 'navigate'; input = "http://${long}:$SitePort/page" }
Wait-Equal 'a long name shows the site it belongs to' { In-Interface "(() => { const bar = document.getElementById('omnibox-display'), box = bar.getBoundingClientRect(), range = document.createRange(), walk = document.createTreeWalker(bar, NodeFilter.SHOW_TEXT); while (walk.nextNode()) { const at = walk.currentNode.data.indexOf('evil.test'); if (at < 0) continue; range.setStart(walk.currentNode, at); range.setEnd(walk.currentNode, at + 9); const text = range.getBoundingClientRect(); return text.left >= box.left - 1 && text.right <= box.right + 1; } return 'not shown'; })()" } True

Send-Command @{ cmd = 'navigate'; input = (Site 3) }
$null = Get-Page '^http://127\.0\.0\.3:'
Start-Sleep -Milliseconds 500
In-Site 3 "window.fake = window.open('about:blank'); fake.document.write('<title>Bank</title>Password?'); 1" | Out-Null
Wait-Equal 'a window that its opener wrote has no address' { Get-Address } 'about:blank'
Send-Command @{ cmd = 'close_tab'; tab_id = (Get-TabId 'Bank') }
$before = (Get-Titles).Split(',').Count
foreach ($address in 'brave://settings/passwords', 'chrome-ui://app/index.html', 'file:///C:/Windows/win.ini') {
    In-Site 3 "window.open('$address'); 1" | Out-Null
}
Start-Sleep -Milliseconds 1200
$shown = @(Get-Pages | Where-Object { $_.url -match '^file:|win\.ini' }).Count
Assert-Equal 'a website cannot open files' $shown 0
Assert-Equal 'or pages of the browser' ((In-Interface "document.querySelector('.tab[aria-selected=true] .title').textContent") -match 'Settings') False
Stop-Browser
Complete-Test
