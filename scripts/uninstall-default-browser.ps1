<#
.SYNOPSIS
    Removes an installed Brave Rust: the program, its Start menu entry and its
    registration as a browser. Close its windows first.

.PARAMETER RemoveData
    Also delete %LOCALAPPDATA%\brave-rust with the bookmarks, history, passwords and
    settings of every profile. By default this data is kept.
#>
[CmdletBinding()]
param(
    [switch]$RemoveData
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$exe = Join-Path $env:LOCALAPPDATA 'BraveRust\brave-rust.exe'
if (Test-Path -LiteralPath $exe -PathType Leaf) {
    $run = Start-Process -FilePath $exe -ArgumentList '--uninstall', '--quiet' -Wait -PassThru
    if ($run.ExitCode -ne 0) { throw 'Close all windows of Brave Rust first, then try again.' }
    Write-Host 'Brave Rust is removed.' -ForegroundColor Green
} else {
    Write-Host 'Brave Rust is not installed.'
}

if ($RemoveData) {
    $data = Join-Path $env:LOCALAPPDATA 'brave-rust'
    if (Test-Path -LiteralPath $data) {
        Remove-Item -LiteralPath $data -Recurse -Force
        Write-Host "Deleted $data"
    }
}
