param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Crashes, a damaged database, and a new version that does not start.
function Get-Engine { Get-CimInstance Win32_Process -Filter "Name='msedgewebview2.exe' AND ParentProcessId=$($Browser.Id)" | Select-Object -First 1 }
Start-Browser
Set-Settings @{ startup_mode = 'restore' }
Open-Tab 2; Open-Tab 3
$kept = "document.getElementById('bookmarks-bar').textContent.includes('Page 3')"
In-Interface "document.getElementById('btn-star').click(); 1" | Out-Null
Wait-Equal 'a bookmark is made' { In-Interface $kept } True

# The answer never comes, because what would give it is gone.
$page = Get-Page 'chrome-ui'
$crash = [PowerShell]::Create().AddScript({ param($Address)
    $socket = [Net.WebSockets.ClientWebSocket]::new(); $none = [Threading.CancellationToken]::None
    $socket.ConnectAsync([Uri]$Address, $none).Wait()
    $bytes = [Text.Encoding]::UTF8.GetBytes('{"id":1,"method":"Page.crash"}')
    $socket.SendAsync([ArraySegment[byte]]::new($bytes), 'Text', $true, $none).Wait(); Start-Sleep 1 }).AddArgument($page.webSocketDebuggerUrl)
$crash.Invoke() | Out-Null
Wait-Equal 'the interface comes back with its tabs after a crash' { Get-Titles } 'New tab,Page 2,Page 3' 20
$age = ([DateTime]::Now - $Browser.StartTime).TotalSeconds
if ($age -lt 22) { Start-Sleep -Seconds (22 - $age) }
$old = $Browser.Id
Stop-Process -Id (Get-Engine).ProcessId -Force
Find-Browser -Not $old
Wait-Equal 'without its engine the browser starts itself again, tabs and all' { (Get-Titles) -match 'Page 2,Page 3' } True 30
Stop-Browser

$db = "$Data\brave-rust.db"
Copy-Item $db "$db.copy"
Get-ChildItem "$db-*" | Remove-Item
$bytes = [IO.File]::ReadAllBytes($db)
for ($i = 100; $i -lt $bytes.Length; $i++) { $bytes[$i] = 0x5A }
[IO.File]::WriteAllBytes($db, $bytes)
Start-Browser
Wait-Equal 'a damaged database is mended from the safety copy' { In-Interface $kept } True
Wait-Equal 'and the user hears about it' { (In-Interface "document.getElementById('pop-toast').textContent") -match 'safety copy' } True
Assert-Equal 'the damaged file is kept' (Test-Path "$db.damaged") True
Stop-Browser

# The version before is the same program with one more byte, to tell them apart.
$previous = "$Folder\brave-rust.previous.exe"
[IO.File]::WriteAllBytes($previous, [IO.File]::ReadAllBytes($Exe) + [byte]7)
$wanted = (Get-FileHash $previous).Hash
Set-Content "$Folder\brave-rust.trial" '0' -NoNewline
foreach ($try in 1, 2) {
    $dying = Start-Process $Exe -ArgumentList '--portable', '--no-first-run' -WorkingDirectory $Folder -PassThru
    $end = [DateTime]::Now.AddSeconds(8)
    while ((Get-Content "$Folder\brave-rust.trial" -ErrorAction SilentlyContinue) -ne "$try" -and [DateTime]::Now -lt $end) { Start-Sleep -Milliseconds 5 }
    $dying.Kill(); $dying.WaitForExit()
    Assert-Equal "failed start $try is counted" (Get-Content "$Folder\brave-rust.trial") $try
    Start-Sleep -Milliseconds 900
}
$failing = Start-Process $Exe -ArgumentList '--portable', '--no-first-run' -WorkingDirectory $Folder -PassThru
$null = $failing.WaitForExit(10000)
Find-Browser -Not $failing.Id
$null = Get-Page 'chrome-ui' 30
Assert-Equal 'after two failed starts the version before is back' (Get-FileHash $Exe).Hash $wanted
Wait-Equal 'and nothing is left over' { @(Get-ChildItem $Folder -Filter 'brave-rust.*' | ForEach-Object { $_.Name }) -join ' ' } 'brave-rust.exe' 20
Wait-Equal 'with everything in it' { In-Interface $kept } True
Stop-Browser
Complete-Test
