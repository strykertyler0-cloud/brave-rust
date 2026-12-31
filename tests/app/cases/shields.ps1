param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# What Shields do beyond blocking addresses. A page tries the usual tricks, and rules like
# those in the filter lists stop them.
Start-Browser
# The engine takes a page for clicked when the browser runs a script in it the simple way.
Open-Tab 4 '/activation'
Start-Sleep -Milliseconds 700
$page = Get-Page '^http://127\.0\.0\.4:'
$marks = (Invoke-DevTools $page 'Runtime.evaluate' @{ expression = "marks.map((m) => m.split(':')[1]).join()"; returnByValue = $true }).result.value
Assert-Equal 'a page counts as clicked only after a click' $marks 'false'
$opened = (Invoke-DevTools $page 'Runtime.evaluate' @{ expression = "window.open('$(Site 6)') === null"; returnByValue = $true }).result.value
Assert-Equal 'and may open no windows until then' $opened True
Open-Tab 5 '/ads'
$open = In-Site 5 'finished'
Assert-Equal 'without rules the tricks work' (($open -split "`n" | Select-String -SimpleMatch 'fetch:', 'timer:', 'xhr:' | ForEach-Object Line) -join '; ') 'fetch: 200 9; timer: ran; xhr: 200 an advert'

$rules = @'
127.0.0.5##+js(set, adsOn, false)
127.0.0.5##+js(aopr, adKit.start)
127.0.0.5##+js(aopw, adHook)
127.0.0.5##+js(acs, document.createElement, badword)
127.0.0.5##+js(aost, document.elementFromPoint, adDetector)
127.0.0.5##+js(nostif, adTimer)
127.0.0.5##+js(nosiif, adSpin)
127.0.0.5##+js(nano-stb, countDown, 2000, 0.02)
127.0.0.5##+js(aeld, click, adClick)
127.0.0.5##+js(noeval-if, adcode)
127.0.0.5##+js(json-prune, adPlacements list.[-].ad)
127.0.0.5##+js(json-prune-fetch-response, adPlacements, , propsToMatch, /ads.json)
127.0.0.5##+js(trusted-replace-xhr-response, '"adPlacements"', '"none"', /ads\.json/)
127.0.0.5##+js(nowoif, ads.example)
127.0.0.5##+js(no-fetch-if, ad-request)
127.0.0.5##+js(no-xhr-if, ad-request, length:3)
127.0.0.5##+js(rmnt, script, evilpop)
127.0.0.5##+js(ra, onclick, main)
127.0.0.5##+js(rc, has-ads)
127.0.0.5##+js(href-sanitizer, a[href*="?to="], ?to)
127.0.0.5##+js(set-cookie, consent, necessary)
127.0.0.5##+js(remove-cookie, track_me)
127.0.0.5##+js(set-local-storage-item, ad_seen, $remove$)
127.0.0.5##main:style(margin-top: 0 !important)
127.0.0.5##.label:has-text(/^Sponsored$/):upward(section)
##.ad-box
||127.0.0.60^$script,redirect=noopjs
||127.0.0.60^$image,redirect=1x1.gif
||127.0.0.61^$script,redirect=googletagservices_gpt.js
'@ -replace "`r", ''
Set-Settings @{ own_filters = $rules }
$null = Invoke-WebRequest -UseBasicParsing (Site 1 '/log')
In-Site 5 "window.isOld = true; 1" | Out-Null
Send-Command @{ cmd = 'reload' }
Wait-Equal 'the page is loaded again' { In-Site 5 "!window.isOld && !!window.finished" } True
$wanted = [ordered]@{
    set = 'false'; native = 'true'; read = 'stopped'; write = 'stopped'; stack = 'stopped'; fine = 'ran'; wait = 'short'; eval = 'nothing'
    parse = 'video,list1'; window = 'object false'; fetch = '200 0'; answer = 'video'; xhr = '200 xxx'; xhrAnswer = 'video,none'
    script = 'started'; standIn = 'loaded'; gpt = 'function'; boxes = 'none none block'; style = '0px'; class = ''
    link = 'https://goal.example/'; dot = '1'; cookie = 'false'; consent = 'true'; stored = 'null'
}
$got = @{}
foreach ($line in (In-Site 5 'finished') -split "`n") { $name, $value = $line -split ': ', 2; $got[$name] = $value }
foreach ($name in $wanted.Keys) { Assert-Equal "with rules: $name" $got[$name] $wanted[$name] }
if ($got.set -ne 'false') {
    # Late, or never there at all?
    1..3 | ForEach-Object {
        In-Site 5 "window.isOld = true; 1" | Out-Null; Send-Command @{ cmd = 'reload' }
        Wait-Equal 'loaded once more' { In-Site 5 "!window.isOld && !!window.finished" } True
        Assert-Equal "the scripts at try $_, engine $(In-Site 5 'navigator.userAgent')" ((In-Site 5 'finished') -match 'set: false') True
    }
}
# Also in a tab that has never been there, with the page in the cache.
Send-Command @{ cmd = 'new_tab'; url = (Site 5 '/ads?again') }
$again = Get-Page '127\.0\.0\.5:\d+/ads\?again'
Wait-Equal 'a new tab is there' { Invoke-Script $again '!!window.finished' } True
Assert-Equal 'and has them from the start' ((Invoke-Script $again 'finished') -match 'set: false') True
Assert-Equal 'and what is stopped did not run' ((@('timer', 'spin', 'click', 'inline', 'text') | Where-Object { $got.ContainsKey($_) }) -join ' ') ''
Assert-Equal 'nor was it asked for' ((Invoke-WebRequest -UseBasicParsing (Site 1 '/log')).Content -match '127\.0\.0\.6\d') False

# Another site keeps its own ways, and Shields that are down do nothing.
Open-Tab 6 '/ads'
Assert-Equal 'rules for one site stay there' ((In-Site 6 'finished') -match 'timer: ran') True
Send-Command @{ cmd = 'set_site_shields'; domain = '127.0.0.5'; level = 'off' }
Start-Sleep -Milliseconds 500
Send-Command @{ cmd = 'navigate'; input = (Site 5 '/ads') }
Start-Sleep -Milliseconds 800
$down = In-Site 5 'finished'
Assert-Equal 'nor do they run with Shields down' (($down -match 'timer: ran') -and ($down -match 'set: true')) True

Send-Command @{ cmd = 'open_builtin'; page = 'settings'; section = 'shields' }
Wait-Equal 'the settings have the rules' { (In-Interface "document.getElementById('own-filters')?.value") -like '*adKit*' } True
In-Interface "(() => { const t = document.getElementById('own-filters'); t.value = '||127.0.0.7^'; t.oninput(); document.getElementById('own-filters-save').click(); return 1; })()" | Out-Null
Wait-Equal 'and save them' { In-Interface "document.getElementById('own-filters-save').disabled" } True
In-Site 4 "fetch('$(Site 7 '/asked')', { mode: 'no-cors' }).then(() => 1, () => 1)" | Out-Null
Assert-Equal 'new rules count at once' ((Invoke-WebRequest -UseBasicParsing (Site 1 '/log')).Content -match 'asked') False
Stop-Browser
Complete-Test
