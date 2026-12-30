param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# What once kept real websites from showing.
Start-Browser
Send-Command @{ cmd = 'navigate'; input = (Site 1 '/banner') }
Wait-Equal 'a page named after its cookie banner shows' { In-Site 1 "getComputedStyle(document.documentElement).display + ' ' + document.querySelector('main').checkVisibility()" } 'block true'
Wait-Equal 'without the banner' { In-Site 1 "document.getElementById('cookie-banner').checkVisibility()" } False
Send-Command @{ cmd = 'navigate'; input = (Site 2 '/headers') }
Wait-Equal 'sites hear about the wish for privacy' { (In-Site 2 'document.body.textContent') -match '(?i)sec-gpc: 1' } True
Assert-Equal 'and not the name of this browser, which few people have' ((In-Site 2 'document.body.textContent') -match 'brave-rust') False
Stop-Browser
Complete-Test
