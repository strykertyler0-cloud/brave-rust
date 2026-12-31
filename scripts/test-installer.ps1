<#
.SYNOPSIS
    Installs Brave Rust for the current user, checks the result and removes it again.
    Meant for the release build machine; it refuses to run where Brave Rust is installed.
#>
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Setup)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$folder = Join-Path $env:LOCALAPPDATA 'BraveRust'
$exe = Join-Path $folder 'brave-rust.exe'
$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Brave Rust.lnk'
$entry = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BraveRust'
$keys = @(
    $entry,
    'HKCU:\Software\Classes\BraveRustHTML',
    'HKCU:\Software\Classes\AppUserModelId\BraveRust',
    'HKCU:\Software\Clients\StartMenuInternet\BraveRust'
)

$run = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"

function Assert([bool]$Condition, [string]$What) {
    if (-not $Condition) { throw "Failed: $What" }
    Write-Host "ok  $What"
}

if (Test-Path -LiteralPath $folder) { throw "Brave Rust is already installed in $folder" }

function Install([string]$When) {
    $done = Start-Process $Setup -ArgumentList '--quiet' -Wait -PassThru
    Assert ($done.ExitCode -eq 0) "$When finishes"
    Assert ((Get-FileHash $exe).Hash -eq (Get-FileHash $Setup).Hash) "$When puts the program in place"
}

Install 'installing'
Assert (Test-Path -LiteralPath $link) 'the Start menu has it'
$target = (New-Object -ComObject WScript.Shell).CreateShortcut($link).TargetPath
Assert ($target -eq $exe) 'the Start menu entry opens it'
foreach ($key in $keys) { Assert (Test-Path $key) "registered: $key" }
$open = (Get-Item 'HKCU:\Software\Classes\BraveRustHTML\shell\open\command').GetValue('')
Assert ($open -eq "`"$exe`" `"%1`"") 'links open in it'

# Its data goes into a temporary folder, away from any real profile.
$work = Join-Path ([IO.Path]::GetTempPath()) "brave-rust-test-$PID"
New-Item -ItemType Directory $work | Out-Null
$app = Start-Process $exe -ArgumentList '--portable' -WorkingDirectory $work -PassThru
Start-Sleep -Seconds 8
$app.Refresh()
Assert (-not $app.HasExited) 'the installed program starts and keeps running'

Install 'updating while it runs'
# What the setting "Get ready when Windows starts" writes.
New-ItemProperty $run "Brave Rust" -Value "`"$exe`" --ready" -Force | Out-Null
$refused = Start-Process $exe -ArgumentList '--uninstall', '--quiet' -Wait -PassThru
Assert ($refused.ExitCode -ne 0) 'it is not removed while it runs'
Assert (Test-Path $exe) 'and stays complete'
$app.Refresh()
[void]$app.CloseMainWindow()
if (-not $app.WaitForExit(15000)) { $app.Kill(); throw 'Failed: closing the window ends the program' }
Write-Host 'ok  closing the window ends the program'

$removal = Start-Process $exe -ArgumentList '--uninstall', '--quiet' -Wait -PassThru
Assert ($removal.ExitCode -eq 0) 'removing finishes'
Assert (-not (Test-Path -LiteralPath $folder)) 'the program folder is gone'
Assert (-not (Test-Path -LiteralPath $link)) 'the Start menu entry is gone'
foreach ($key in $keys) { Assert (-not (Test-Path $key)) "unregistered: $key" }
Assert ($null -eq (Get-Item $run).GetValue("Brave Rust")) "Windows does not start it any more"

Start-Sleep -Seconds 2
Remove-Item -Recurse -Force -LiteralPath $work -ErrorAction SilentlyContinue
Write-Host 'The installer works.'
