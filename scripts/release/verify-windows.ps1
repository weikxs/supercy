# Installs the release's Windows installer silently on a fresh Windows runner, checks what it put in
# place, starts the installed supercy.exe (it must still run after a few seconds), then uninstalls it
# silently and checks that the program, the shortcut and the Settings > Apps entry are gone.
#
# usage: pwsh scripts/release/verify-windows.ps1 <folder with supercy_*_windows_amd64-setup.exe>
param([Parameter(Mandatory = $true)][string]$Dist)
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
$RunSeconds = 8

$setup = @(Get-ChildItem (Join-Path $Dist 'supercy_*_windows_amd64-setup.exe'))
if ($setup.Count -ne 1) { throw "verify-windows: expected one installer in $Dist, found $($setup.Count)" }
$dir = Join-Path $env:LOCALAPPDATA 'Programs/Supercy'
$exe = Join-Path $dir 'supercy.exe'
$link = Join-Path ([Environment]::GetFolderPath('Programs')) 'Supercy.lnk'
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\Supercy'

Start-Process -FilePath $setup[0].FullName -ArgumentList '/S' -Wait
foreach ($path in @($exe, (Join-Path $dir 'uninstall.exe'), $link)) {
    if (-not (Test-Path $path)) { throw "verify-windows: the installer did not create $path" }
}
$entry = Get-ItemProperty $key
Write-Output "verify-windows: installed $($entry.DisplayName) $($entry.DisplayVersion) in $dir"

$process = Start-Process -FilePath $exe -PassThru
Start-Sleep -Seconds $RunSeconds
if ($process.HasExited) { throw "verify-windows: supercy.exe exited with code $($process.ExitCode)" }
Stop-Process -Id $process.Id
$process.WaitForExit()
Write-Output "verify-windows: supercy.exe started and kept running for ${RunSeconds}s"

# The uninstaller copies itself to a temporary folder and returns at once: wait for the files to go.
Start-Process -FilePath (Join-Path $dir 'uninstall.exe') -ArgumentList '/S' -Wait
for ($i = 0; $i -lt 30 -and ((Test-Path $exe) -or (Test-Path $key)); $i++) { Start-Sleep -Seconds 1 }
foreach ($path in @($exe, $link, $key)) {
    if (Test-Path $path) { throw "verify-windows: the uninstaller left $path" }
}
Write-Output 'verify-windows: uninstalled; program, shortcut and Settings > Apps entry removed'
