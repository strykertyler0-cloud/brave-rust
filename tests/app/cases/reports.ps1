param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# The privacy page: what it says happened, cookies, what single sites may do, and advice.
$EngineOptions = '--host-resolver-rules="MAP *.doubleclick.net 127.0.0.1, MAP *.google-analytics.com 127.0.0.1, MAP cdn.other.example 127.0.0.1"'
function Request-From([int]$Site, [string]$Address) {
    In-Site $Site "fetch('http://$($Address -replace '/', ":$SitePort/")', { mode: 'no-cors' }).then(() => 1, () => 1)" | Out-Null
}
function Get-Log { (Invoke-WebRequest -UseBasicParsing (Site 1 '/log')).Content }
function Get-Text([string]$Id) { In-Interface "document.getElementById('$Id')?.textContent" }
function Open-Page([string]$Section) { Send-Command @{ cmd = 'open_builtin'; page = 'privacy'; section = $Section } }
function Press([string]$Selector) { In-Interface "document.querySelector('$Selector').click(); 1" | Out-Null }

Start-Browser
Set-Settings @{ motion = 'off' }
Send-Command @{ cmd = 'navigate'; input = (Site 1) }
Wait-Equal 'a page is open' { In-Site 1 'document.title' } 'Page 1'
1..3 | ForEach-Object { Request-From 1 'ad.doubleclick.net/one' }
1..2 | ForEach-Object { Request-From 1 'www.google-analytics.com/two' }
In-Site 1 "document.cookie = 'stays=1;max-age=99999'; document.cookie = 'goes=1'; 1" | Out-Null
Open-Tab 2
Request-From 2 'www.google-analytics.com/two'

# Everything together
Open-Page ''
Wait-Equal 'the ads are counted' { In-Interface "document.querySelector('#report-all b[data-kind=ads]')?.textContent" } '3'
Assert-Equal 'and the trackers' (In-Interface "document.querySelector('#report-all b[data-kind=trackers]').textContent") '3'
Assert-Equal 'in the bar of today' (In-Interface "document.querySelector('#report-all .day-bars > :last-child > :first-child').style.height") '50%'
Assert-Equal 'the busiest website comes first' (In-Interface "document.querySelector('#report-sites .text > span').textContent") '127.0.0.1'
Assert-Equal 'who was on most websites too' (In-Interface "document.querySelector('#report-hosts .text > span').textContent") 'www.google-analytics.com'
In-Interface "document.querySelector('#privacy-days [data-value=\`"7\`"]').click(); 1" | Out-Null
Wait-Equal 'another period can be chosen' { In-Interface "document.querySelectorAll('#report-all .day-bars > div').length" } 7

# One website
Press '#report-sites .entry'
Wait-Equal 'a website has a page of its own' { Get-Text 'site-name' } '127.0.0.1'
Assert-Equal 'with who was stopped there' (In-Interface "document.querySelectorAll('#site-hosts li').length") 2
Wait-Equal 'and its cookies' { In-Interface "[...document.querySelectorAll('#site-cookies .text > span')].map((s) => s.textContent).join()" } 'goes,stays'
In-Interface "document.querySelector('#site-cookies li .act').click(); 1" | Out-Null
Wait-Equal 'one can be deleted' { In-Site 1 'document.cookie' } 'stays=1'
Assert-Equal 'every permission is listed' (In-Interface "document.querySelectorAll('#site-may li').length") 10
In-Interface "(() => { const s = document.querySelector('#site-may select'); s.value = 'block'; s.onchange(); return 1; })()" | Out-Null
Wait-Equal 'and can be set beforehand' { In-Interface "document.querySelector('#site-may select').value" } 'block'
Assert-Equal 'which the website notices' (In-Site 1 "navigator.permissions.query({ name: 'camera' }).then((p) => 1)") 1

# Finer switches
Press '#site-switches-allow_ads + .switch, #site-switches .setting:nth-child(1) .switch'
Wait-Equal 'ads can be let through' { In-Interface "document.querySelector('#site-switches .switch').getAttribute('aria-checked')" } 'false'
Request-From 1 'ad.doubleclick.net/allowed'
Request-From 1 'www.google-analytics.com/stopped'
Request-From 2 'ad.doubleclick.net/elsewhere'
$log = Get-Log
Assert-Equal 'then they are' ($log -match 'allowed') True
Assert-Equal 'while trackers are not' ($log -match 'stopped') False
Assert-Equal 'nor ads anywhere else' ($log -match 'elsewhere') False
$load = "new Promise((done) => { const s = document.createElement('script'); s.onload = s.onerror = () => done(1); s.src = 'http://cdn.other.example:$SitePort/NAME'; document.head.append(s); })"
In-Site 1 $load.Replace('NAME', 'before.js') | Out-Null
Press '#site-switches .setting:nth-child(5) .switch'
Wait-Equal 'scripts of others can be blocked' { In-Interface "document.querySelector('#site-switches .setting:nth-child(5) .switch').getAttribute('aria-checked')" } 'true'
In-Site 1 $load.Replace('NAME', 'after.js') | Out-Null
$log = Get-Log
Assert-Equal 'they load before' ($log -match 'before.js') True
Assert-Equal 'and not after' ($log -match 'after.js') False

# In the address bar
Send-Command @{ cmd = 'select_tab'; tab_id = (Get-TabId 'Page 1') }
Wait-Equal 'the shield shows the same switches' { In-Interface "[...document.querySelectorAll('#shields-switches .switch')].map((s) => s.getAttribute('aria-checked')).join()" } 'false,true,true,true,true,false'

# Cookies of all
Open-Page 'cookies'
Wait-Equal 'websites with cookies are listed' { In-Interface "[...document.querySelectorAll('#cookies-list .text > span:first-child')].map((s) => s.textContent).join()" } '127.0.0.1'
In-Interface "document.querySelector('#cookies-list .btn').click(); document.querySelector('#cookies-list .btn').click(); 1" | Out-Null
Wait-Equal 'and can be emptied' { In-Site 1 '"[" + document.cookie + "]"' } '[]'

# Advice
Send-Command @{ cmd = 'set_site_shields'; domain = 'broken.example'; level = 'off' }
Set-Settings @{ block_third_party_cookies = $false }
Open-Page ''
Wait-Equal 'advice says what stands out' { In-Interface "document.querySelectorAll('#advice-list li').length" } 2
In-Interface "document.querySelector('#advice-list .btn').click(); 1" | Out-Null
Wait-Equal 'following it makes it go' { In-Interface "document.querySelectorAll('#advice-list li').length" } 1
In-Interface "document.querySelector('#advice-list .act').click(); 1" | Out-Null
Wait-Equal 'and so does saying no' { In-Interface "document.getElementById('advice').hidden" } True

# What is kept
Stop-Browser
Start-Browser
Open-Page '127.0.0.1'
Wait-Equal 'the report is still there' { In-Interface "document.querySelector('#report-site b[data-kind=ads]')?.textContent" } '3'
Assert-Equal 'and the switches' (In-Interface "document.querySelector('#site-switches .switch').getAttribute('aria-checked')") 'false'
Set-Settings @{ keep_reports = $false }
Open-Tab 3
Request-From 3 'www.google-analytics.com/two'
Send-Command @{ cmd = 'delete_browsing_data'; clear_history = $true; clear_cache = $false; clear_cookies = $false; hours = $null }
Open-Page 'websites'
Wait-Equal 'reports go with the history' { In-Interface "!document.getElementById('websites-none').hidden && document.querySelectorAll('#websites-list li').length" } 0
Assert-Equal 'and nothing new is written without them' (In-Interface "document.getElementById('privacy-note').hidden") False
Stop-Browser
Complete-Test
