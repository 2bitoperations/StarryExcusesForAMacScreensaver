# Starry Night screensaver: remove the per-user install made by install.ps1.
# Your settings file (%APPDATA%\starry\config.toml) is left in place.
$ErrorActionPreference = 'Stop'

$dest   = Join-Path $env:LOCALAPPDATA 'Programs\StarryNight'
$desk   = 'HKCU:\Control Panel\Desktop'
$marker = 'HKCU:\Software\StarryNight'

$ours    = (Get-ItemProperty $marker -Name 'ScrnsaveValue' -ErrorAction SilentlyContinue).ScrnsaveValue
$current = (Get-ItemProperty $desk -Name 'SCRNSAVE.EXE' -ErrorAction SilentlyContinue).'SCRNSAVE.EXE'

# Only unset the screensaver if it is still the one we installed.
if ($ours -and $current -eq $ours) {
    Remove-ItemProperty $desk -Name 'SCRNSAVE.EXE'
    Set-ItemProperty $desk -Name 'ScreenSaveActive' -Value '0'
}
if (Test-Path $marker) { Remove-Item $marker -Recurse -Force }
if (Test-Path $dest)   { Remove-Item $dest -Recurse -Force }
Write-Host 'Starry Night screensaver removed.'
