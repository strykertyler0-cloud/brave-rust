param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# What else the download manager can do: many at once, new names, checksums, and waiting.
$files = Join-Path $Folder 'got'
New-Item -ItemType Directory $files | Out-Null
$all = "document.querySelectorAll('#downloads .download')"
function Get-File([string]$Name, [string]$Options) { Send-Command @{ cmd = 'download_addresses'; urls = @(Site 1 "/download?name=$Name&$Options") } }
function Get-State([string]$Name) { In-Interface "[...$all].find((d) => d.querySelector('.text > span').textContent === '$Name')?.dataset.state" }
function Press([string]$Name, [string]$Button) { In-Interface "[...$all].find((d) => d.querySelector('.text > span').textContent === '$Name').querySelector('[aria-label=$Button]').click(); 1" | Out-Null }
# The server makes every byte from its place, so a part in the wrong place shows.
function Test-File([string]$Name, [int]$Kilobytes) {
    $bytes = [IO.File]::ReadAllBytes("$files\$Name")
    if ($bytes.Length -ne $Kilobytes * 1024) { return "$($bytes.Length) bytes" }
    for ($i = 0; $i -lt $bytes.Length; $i += 9973) {
        if ($bytes[$i] -ne ((([uint64]$i * 2654435761) -shr 13) -band 255)) { return "wrong at $i" }
    }
    'whole'
}

Start-Browser
Set-Settings @{ download_dir = $files; check_downloads = $false; max_parallel_downloads = 6; https_upgrade_enabled = $false }
Send-Command @{ cmd = 'open_builtin'; page = 'downloads'; section = '' }
Send-Command @{ cmd = 'download_addresses'; urls = @((Site 1 '/download?name=one.txt&kb=40'), (Site 1 '/download?name=two.txt&kb=90')) }
Wait-Equal 'several addresses at once: the first' { Get-State 'one.txt' } 'completed'
Wait-Equal 'and the second' { Get-State 'two.txt' } 'completed'
function Choose([string]$Name, [string]$What) {
    In-Interface "(() => { [...$all].find((d) => d.querySelector('.text > span').textContent === '$Name').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })); [...document.querySelectorAll('#pop-tab button')].find((b) => b.textContent.includes('$What')).click(); return 1; })()" | Out-Null
}
function Rename-To([string]$Old, [string]$New) {
    Choose $Old 'Rename'
    In-Interface "(() => { document.getElementById('rename-name').value = '$New'; document.getElementById('rename-form').requestSubmit(); return 1; })()" | Out-Null
}
Rename-To 'one.txt' 'two.txt'
Start-Sleep -Milliseconds 300
Assert-Equal 'no other file is replaced by a new name' (Test-File 'two.txt' 90) 'whole'
Rename-To 'one.txt' 'first'
Wait-Equal 'a new name keeps the ending' { Get-State 'first.txt' } 'completed'
Assert-Equal 'on the disk too' (Test-Path "$files\first.txt") True
Choose 'first.txt' 'Check the file'
$real = (Get-Sum "$files\first.txt").Replace('-', '').ToLower()
Wait-Equal 'the checksum is that of Windows' { In-Interface "document.getElementById('check-hash').textContent" } $real
function Compare-With([string]$Given) { In-Interface "(() => { const g = document.getElementById('check-given'); g.value = '$Given'; g.dispatchEvent(new Event('input')); return document.getElementById('check-result').dataset.state; })()" }
Assert-Equal 'the same one matches' (Compare-With "SHA256: $($real.ToUpper())") 'same'
Assert-Equal 'another does not' (Compare-With ('0' * 64)) 'other'
In-Interface "document.getElementById('check-dialog').close(); 1" | Out-Null

Set-Settings @{ max_parallel_downloads = 1 }
Get-File 'slow.bin' 'kb=30000&kbps=300'
Wait-Equal 'one takes the only place' { Get-State 'slow.bin' } 'in_progress'
Get-File 'waits.bin' 'kb=50'
Wait-Equal 'the next one waits' { Get-State 'waits.bin' } 'queued'
Press 'waits.bin' '"Start now"'
Wait-Equal 'unless it is told not to' { Get-State 'waits.bin' } 'completed'
Press 'slow.bin' 'Cancel'
Get-File 'gap.bin' 'kb=9000&kbps=1500&cut=600&gap=14000'
Wait-Equal 'without a connection it waits' { Get-State 'gap.bin' } 'paused' 30
Wait-Equal 'and goes on by itself' { Get-State 'gap.bin' } 'completed' 40
Assert-Equal 'to a whole file as well' (Test-File 'gap.bin' 9000) 'whole'
Stop-Browser
Complete-Test
