# Starry Night screensaver: per-user install (no administrator rights needed).
#
# Copies StarryNight.scr to %LOCALAPPDATA%\Programs\StarryNight, makes it
# the current user's screensaver, then opens the Screen Saver Settings
# dialog so you can pick a timeout and see the preview.
#
# Run from the unzipped folder:
#   powershell -ExecutionPolicy Bypass -File .\install.ps1
$ErrorActionPreference = 'Stop'

$src  = Join-Path $PSScriptRoot 'StarryNight.scr'
$dest = Join-Path $env:LOCALAPPDATA 'Programs\StarryNight'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item $src $dest -Force
$scr = Join-Path $dest 'StarryNight.scr'

# Downloaded files carry a "mark of the web" that makes Windows prompt
# every time the screensaver starts. This build is unsigned, so clear it.
Unblock-File $scr

# Windows has historically launched SCRNSAVE.EXE paths containing spaces
# unreliably; use the 8.3 short path when the volume provides one.
$fso = New-Object -ComObject Scripting.FileSystemObject
$short = $fso.GetFile($scr).ShortPath
if ($short -and -not $short.Contains(' ')) { $scr = $short }

$desk = 'HKCU:\Control Panel\Desktop'
Set-ItemProperty $desk -Name 'SCRNSAVE.EXE'     -Value $scr
Set-ItemProperty $desk -Name 'ScreenSaveActive' -Value '1'

# Remember exactly what we wrote so uninstall.ps1 only reverts our setting.
$marker = 'HKCU:\Software\StarryNight'
New-Item -Force -Path $marker | Out-Null
Set-ItemProperty $marker -Name 'ScrnsaveValue' -Value $scr

Write-Host "Installed: $scr"
Write-Host "Settings file (created on first 'Settings...' click): $env:APPDATA\starry\config.toml"
Start-Process control.exe -ArgumentList 'desk.cpl,,@screensaver'
