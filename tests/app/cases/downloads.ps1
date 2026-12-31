param($Program, $SitePort, $Folder)
. "$PSScriptRoot\..\lib.ps1" @PSBoundParameters

# Downloads in one piece and in parts, paused, broken off, cancelled and carried on later.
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
Get-File 'small.bin' 'kb=300'
Wait-Equal 'a small file arrives' { Get-State 'small.bin' } 'completed'
Assert-Equal 'and is whole' (Test-File 'small.bin' 300) 'whole'
Get-File 'parts.bin' 'kb=12000&kbps=2500'
Wait-Equal 'a large one comes in parts' { Get-State 'parts.bin' } 'completed' 30
Assert-Equal 'and is whole' (Test-File 'parts.bin' 12000) 'whole'
Get-File 'single.bin' 'kb=6000&kbps=6000&ranges=0'
Wait-Equal 'one from a server without parts' { Get-State 'single.bin' } 'completed' 30
Assert-Equal 'is whole' (Test-File 'single.bin' 6000) 'whole'
Get-File 'cut.bin' 'kb=3000&cut=900'
Wait-Equal 'one whose connection breaks off goes on by itself' { Get-State 'cut.bin' } 'completed' 40
Assert-Equal 'and is whole' (Test-File 'cut.bin' 3000) 'whole'

Get-File 'gone.bin' 'kb=30000&kbps=400'
Wait-Equal 'one runs' { Get-State 'gone.bin' } 'in_progress'
Start-Sleep -Milliseconds 800
Press 'gone.bin' 'Cancel'
Wait-Equal 'cancelling leaves nothing' { @(Get-ChildItem "$files\gone*").Count } 0
Get-File 'later.bin' 'kb=16000&kbps=900'
Wait-Equal 'another runs' { Get-State 'later.bin' } 'in_progress'
Start-Sleep -Milliseconds 1800
Press 'later.bin' 'Pause'
Wait-Equal 'it pauses' { Get-State 'later.bin' } 'paused'
Stop-Browser

Start-Browser
Send-Command @{ cmd = 'open_builtin'; page = 'downloads'; section = '' }
Wait-Equal 'it is still paused after a restart' { Get-State 'later.bin' } 'paused'
Press 'later.bin' 'Resume'
Wait-Equal 'and goes on' { Get-State 'later.bin' } 'completed' 40
Assert-Equal 'to a whole file' (Test-File 'later.bin' 16000) 'whole'
Stop-Browser
Complete-Test
