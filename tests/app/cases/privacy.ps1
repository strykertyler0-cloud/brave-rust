param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Shields, fingerprinting, permissions, and private windows that leave nothing.
$EngineOptions = '--host-resolver-rules="MAP *.doubleclick.net 127.0.0.1"'
Start-Browser
Send-Command @{ cmd = 'navigate'; input = (Site 1) }
Wait-Equal 'a page is open' { In-Site 1 'document.title' } 'Page 1'
Assert-Equal 'sites are asked not to sell data' (In-Site 1 'navigator.globalPrivacyControl') True
In-Site 1 "fetch('http://ad.doubleclick.net:$SitePort/advert', { mode: 'no-cors' }).then(() => 1, () => 1)" | Out-Null
$requests = (Invoke-WebRequest -UseBasicParsing (Site 1 '/log')).Content
Assert-Equal 'an advertiser is never asked' ($requests -match 'advert') False
Wait-Equal 'and counted' { [int](In-Interface "document.getElementById('shields-count')?.textContent || 0") -ge 1 } True

$draw = "(() => { const c = document.createElement('canvas'); c.width = 200; c.height = 50; const g = c.getContext('2d'); g.font = '20px Arial'; g.fillStyle = '#069'; g.fillText('fingerprint', 4, 30); return c.toDataURL(); })()"
$first = In-Site 1 $draw
Assert-Equal 'a drawing reads the same every time on one site' ((In-Site 1 $draw) -ceq $first) True
Open-Tab 2
Assert-Equal 'and differently on another' ((In-Site 2 $draw) -ceq $first) False
Assert-Equal 'what is replaced looks like the original' (In-Site 2 "/\[native code\]/.test(HTMLCanvasElement.prototype.toDataURL + '')") True
Assert-Equal 'the way functions are printed is not touched' (In-Site 2 "Function.prototype.toString.name + Function.prototype.toString.toString().length") (In-Interface "Function.prototype.toString.name + Function.prototype.toString.toString().length")

Open-Tab 3 '/outer'
In-Site 3 "window.got = new Promise((done) => addEventListener('message', (e) => done('[' + e.data + ']'))); document.querySelector('iframe').src += '?'; 1" | Out-Null
Assert-Equal 'a site inside another one cannot store cookies' (In-Site 3 'window.got') '[]'
Assert-Equal 'the site itself can' (In-Site 3 'document.cookie') 'own=1'

$locate = "window.answer = ''; navigator.geolocation.getCurrentPosition(() => answer = 'yes', (e) => answer = 'no ' + e.code); 1"
In-Site 3 $locate | Out-Null
Wait-Equal 'a site has to ask for the location' { In-Interface "document.getElementById('pop-permission').hidden + ' ' + document.getElementById('permission-site').textContent" } 'false 127.0.0.3'
In-Interface "document.getElementById('permission-block').click(); 1" | Out-Null
Wait-Equal 'no is no' { In-Site 3 'answer' } 'no 1'
In-Site 3 $locate | Out-Null
Wait-Equal 'and is remembered' { (In-Site 3 'answer') + (In-Interface "document.getElementById('pop-permission').hidden") } 'no 1True'

Set-Settings @{ shields_level = 'off' }
In-Site 1 "fetch('http://ad.doubleclick.net:$SitePort/advert', { mode: 'no-cors' }).then(() => 1, () => 1)" | Out-Null
$requests = (Invoke-WebRequest -UseBasicParsing (Site 1 '/log')).Content
Assert-Equal 'without Shields it would be' ($requests -match 'advert') True
Set-Settings @{ shields_level = 'standard' }

Send-Command @{ cmd = 'new_private_window' }
$isPrivate = "document.documentElement.dataset.private"
$private = $null; $end = [DateTime]::Now.AddSeconds(15)
while (-not $private -and [DateTime]::Now -lt $end) {
    Start-Sleep -Milliseconds 300
    $private = Get-Pages | Where-Object { $_.url -match 'chrome-ui' -and (Invoke-Script $_ $isPrivate) -eq 'true' } | Select-Object -First 1
}
Start-Sleep -Milliseconds 600
$go = @{ cmd = 'navigate'; input = (Site 44) } | ConvertTo-Json -Compress | ConvertTo-Json
Invoke-Script $private "window.ipc.postMessage($go); 1" | Out-Null
Wait-Equal 'a private window opens pages' { In-Site 44 'document.title' } 'Page 44'
In-Site 44 "document.cookie = 'secret=1;max-age=999'; 1" | Out-Null
$exit = @{ cmd = 'exit_app' } | ConvertTo-Json -Compress | ConvertTo-Json
Invoke-Script $private "window.ipc.postMessage($exit); 1" | Out-Null
Assert-Equal 'all windows close' ($Browser.WaitForExit(15000)) True
Start-Sleep -Milliseconds 700

Start-Browser
Send-Command @{ cmd = 'open_builtin'; page = 'history'; section = '' }
Wait-Equal 'history has the normal pages' { In-Interface "document.getElementById('history-list').textContent.includes('Page 1')" } True
Assert-Equal 'and nothing private' (In-Interface "document.getElementById('history-list').textContent.includes('Page 44')") False
Open-Tab 44
Assert-Equal 'no private cookie is left' ('[' + (In-Site 44 'document.cookie') + ']') '[]'
Stop-Browser
Complete-Test
