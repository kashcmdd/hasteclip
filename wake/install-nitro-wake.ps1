# Installs Nitro Wake for the current user (no admin prompt) and optionally
# starts it now. Run from the folder where NitroWake.exe was unpacked:
#   powershell -ExecutionPolicy Bypass -File .\install-nitro-wake.ps1
param([switch]$NoStart)
$ErrorActionPreference = 'Stop'
$src = Split-Path -Parent $MyInvocation.MyCommand.Path
$exe = Join-Path $src 'NitroWake.exe'
if (-not (Test-Path $exe)) { throw "NitroWake.exe not found next to this script ($src)" }
$dir = Join-Path $env:LOCALAPPDATA 'NitroWake'
New-Item -ItemType Directory -Force $dir | Out-Null
Get-Process NitroWake -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
Copy-Item $exe (Join-Path $dir 'NitroWake.exe') -Force
$dest = Join-Path $dir 'NitroWake.exe'
$runKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run'
New-Item -Path $runKey -Force | Out-Null
Set-ItemProperty -Path $runKey -Name 'NitroWake' -Value ('"' + $dest + '"')
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
New-Item -ItemType Directory -Force $startMenu | Out-Null
try {
    $ws = New-Object -ComObject WScript.Shell
    $shortcut = $ws.CreateShortcut((Join-Path $startMenu 'Nitro Wake.lnk'))
    $shortcut.TargetPath = $dest
    $shortcut.WorkingDirectory = $dir
    $shortcut.IconLocation = "$dest,0"
    $shortcut.Description = 'Nitro Wake - "jarvis give me a blumbkin" wake phrase'
    $shortcut.Save()
} catch {
    Write-Warning "Couldn't create the Start menu shortcut: $_"
}
if (-not $NoStart) { Start-Process -FilePath $dest }
Write-Host "Nitro Wake installed to $dir"
Write-Host "Auto-start is on (HKCU Run value NitroWake). Find the tray icon to turn listening off or quit."
