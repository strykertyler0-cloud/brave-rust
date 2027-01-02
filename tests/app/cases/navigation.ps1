param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Going back and forth, and an address bar that cannot be fooled.
$EngineOptions = '--host-resolver-rules="MAP *.test 127.0.0.1"'
function Get-Place { ((Get-Part 'back'), (Get-Part 'forward') | ForEach-Object { if ($_.Off) { '-' } else { '+' } }) -join '' | ForEach-Object { "$_ $(Get-Chosen)" } }
function Step([string]$Command, [string]$Wanted) {
    Send-Command @{ cmd = $Command }
    Wait-Equal "$Command leads to $Wanted" { Get-Place } $Wanted
}

Start-Browser
Send-Command @{ cmd = 'navigate'; input = (Site 1) }
Wait-Equal 'the first page' { Get-Place } '+- Page 1'
Send-Command @{ cmd = 'navigate'; input = (Site 2) }
Wait-Equal 'the second page' { Get-Place } '+- Page 2'
Send-Command @{ cmd = 'navigate'; input = 'brave://history' }
Wait-Equal 'a page of the browser' { Get-Place } '+- History'
Press-Bar 'back'
Wait-Equal 'the button for it works' { Get-Place } '++ Page 2'
Step 'go_back' '++ Page 1'
Step 'go_back' '-+ New tab'
Step 'go_forward' '++ Page 1'
Step 'go_forward' '++ Page 2'
Step 'go_forward' '+- History'

$long = 'accounts.google.com.' + ('secure-session-0123456789.' * 5) + 'evil.test'
Send-Command @{ cmd = 'navigate'; input = "http://${long}:$SitePort/page" }
Wait-Equal 'a long name opens' { Get-Address } "http://${long}:$SitePort/page"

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
Assert-Equal 'or pages of the browser' ((Get-Chosen) -match 'Settings') False
Stop-Browser
Complete-Test
