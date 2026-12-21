# Removes Nitro Wake for the current user (stops it, removes auto-start,
# Start menu shortcut and %LOCALAPPDATA%\NitroWake).
$ErrorActionPreference = 'SilentlyContinue'
Get-Process NitroWake | Stop-Process -Force
Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'NitroWake'
Remove-Item -Force (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\Nitro Wake.lnk')
$dir = Join-Path $env:LOCALAPPDATA 'NitroWake'
Start-Sleep -Milliseconds 500
Remove-Item -Recurse -Force $dir
Write-Host "Nitro Wake uninstalled."
