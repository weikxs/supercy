# Builds supercy.exe (release, 64-bit) and its installer,
# <out>/supercy_<version>_windows_amd64-setup.exe, from packaging/windows/supercy.nsi. Release and Full
# workflows only, on a Windows runner: NSIS is installed there with Chocolatey (pinned version).
#
# usage: pwsh scripts/release/build-windows.ps1 <version> <out>
#   e.g. build-windows.ps1 0.1.0 dist
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Out
)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$NsisVersion = '3.10'

if ($Version -notmatch '^\d+\.\d+\.\d+(-rc\.\d+)?$') { throw "build-windows: '$Version' is not X.Y.Z or X.Y.Z-rc.N" }
# The installer's file version has no pre-release part.
$base = $Version -replace '-.*$', ''
Set-Location (Join-Path $PSScriptRoot '../..')

cargo build -p supercy-windows --release --locked
if ($LASTEXITCODE -ne 0) { throw 'build-windows: cargo build failed' }
$exe = (Resolve-Path 'target/release/supercy.exe').Path

$makensis = Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'
if (-not (Test-Path $makensis)) {
    choco install nsis --version $NsisVersion --no-progress -y
    if ($LASTEXITCODE -ne 0) { throw 'build-windows: NSIS could not be installed' }
}

New-Item -ItemType Directory -Force $Out | Out-Null
$setup = Join-Path (Resolve-Path $Out).Path "supercy_${Version}_windows_amd64-setup.exe"
& $makensis /V2 "/DVERSION=$base" "/DEXE=$exe" "/DOUTFILE=$setup" 'packaging/windows/supercy.nsi'
if ($LASTEXITCODE -ne 0) { throw 'build-windows: makensis failed' }
Write-Output "build-windows: $setup ($((Get-Item $setup).Length) bytes)"
