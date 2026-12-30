<#
.SYNOPSIS
    Installs a brave-rust.exe you built or extracted for the current user (no
    administrator rights) and registers it as an available default browser.

.PARAMETER SourceExe
    Optional path to brave-rust.exe. Defaults to target\release\brave-rust.exe
    (or .\brave-rust.exe next to the script).

.PARAMETER NoOpenSettings
    Skip opening Windows Settings -> Default Apps afterwards.
#>
[CmdletBinding()]
param(
    [string]$SourceExe,
    [switch]$NoOpenSettings
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if (-not $SourceExe) {
    $repoRoot = Split-Path -Parent $PSScriptRoot
    $SourceExe = @(
        (Join-Path $repoRoot 'target\release\brave-rust.exe'),
        (Join-Path $repoRoot 'brave-rust.exe'),
        (Join-Path $PSScriptRoot 'brave-rust.exe')
    ) | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if (-not $SourceExe -or -not (Test-Path -LiteralPath $SourceExe -PathType Leaf)) {
    throw "Could not find brave-rust.exe. Build it first with 'cargo build --release' or pass -SourceExe <path>."
}

# The program knows how to install itself.
$run = Start-Process -FilePath (Resolve-Path -LiteralPath $SourceExe).Path -ArgumentList '--install', '--quiet' -Wait -PassThru
if ($run.ExitCode -ne 0) { throw 'Brave Rust could not be installed.' }

Write-Host "Brave Rust is installed in $(Join-Path $env:LOCALAPPDATA 'BraveRust')." -ForegroundColor Green
if (-not $NoOpenSettings) {
    Write-Host "Select 'Brave Rust' and click 'Set default' to make it your default browser."
    Start-Process 'ms-settings:defaultapps'
}
