# Starry Night screensaver: per-user install (no administrator rights needed).
#
# Copies StarryNight.scr to %LOCALAPPDATA%\Programs\StarryNight, makes it
# the current user's screensaver, then opens the Screen Saver Settings
# dialog so you can pick a timeout and see the preview.
#
# Run from the unzipped folder by double-clicking install.cmd, or directly:
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\install.ps1
param(
    [string]$Source,
    [switch]$NoDialog
)

$ErrorActionPreference = 'Stop'

if ($Source) {
    $src = $Source
} else {
    $sibling = Join-Path $PSScriptRoot 'StarryNight.scr'
    $cargoOut = Join-Path $PSScriptRoot '..\..\target\release\starry-scr.exe'
    if (Test-Path -LiteralPath $sibling) {
        $src = $sibling
    } elseif (Test-Path -LiteralPath $cargoOut) {
        $src = $cargoOut
    } else {
        throw "Could not find StarryNight.scr next to install.ps1 or at '$cargoOut'. Pass -Source <path> or run build-windows.ps1 first."
    }
}

if (-not (Test-Path -LiteralPath $src)) {
    throw "Screensaver binary not found: $src"
}
$src = (Resolve-Path -LiteralPath $src).Path

$dest = Join-Path $env:LOCALAPPDATA 'Programs\StarryNight'
New-Item -ItemType Directory -Force -Path $dest | Out-Null
$scr = Join-Path $dest 'StarryNight.scr'
Copy-Item -LiteralPath $src -Destination $scr -Force

# Downloaded files carry a "mark of the web" that makes Windows prompt
# every time the screensaver starts. This build is unsigned, so clear it.
Unblock-File -LiteralPath $scr -ErrorAction SilentlyContinue

# Windows has historically launched SCRNSAVE.EXE paths containing spaces
# unreliably; use the 8.3 short path when the volume provides one.
if ($scr.Contains(' ')) {
    try {
        $fso = New-Object -ComObject Scripting.FileSystemObject
        $short = $fso.GetFile($scr).ShortPath
        if ($short -and -not $short.Contains(' ')) { $scr = $short }
    } catch {
        # Short paths may be disabled on the volume; keep the full path.
    }
}

$desk = 'HKCU:\Control Panel\Desktop'
Set-ItemProperty $desk -Name 'SCRNSAVE.EXE' -Value $scr
Set-ItemProperty $desk -Name 'ScreenSaveActive' -Value '1'

$timeout = (Get-ItemProperty $desk -Name 'ScreenSaveTimeOut' -ErrorAction SilentlyContinue).ScreenSaveTimeOut
if ([string]::IsNullOrWhiteSpace($timeout) -or $timeout -eq '0') {
    Set-ItemProperty $desk -Name 'ScreenSaveTimeOut' -Value '600'
}

if (-not ('StarryNight.NativeMethods' -as [type])) {
    Add-Type -Namespace StarryNight -Name NativeMethods -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
public static extern bool SystemParametersInfoW(uint uiAction, uint uiParam, System.IntPtr pvParam, uint fWinIni);
'@
}
# SPI_SETSCREENSAVEACTIVE (0x0011), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE (0x03)
[void][StarryNight.NativeMethods]::SystemParametersInfoW(0x0011, 1, [IntPtr]::Zero, 0x03)

# Remember exactly what we wrote so uninstall.ps1 only reverts our setting.
$marker = 'HKCU:\Software\StarryNight'
New-Item -Force -Path $marker | Out-Null
Set-ItemProperty $marker -Name 'ScrnsaveValue' -Value $scr

Write-Host "Installed: $scr"
Write-Host "Settings file (created on first 'Settings...' click): $env:APPDATA\starry\config.toml"
if (-not $NoDialog) {
    Start-Process control.exe -ArgumentList 'desk.cpl,,@screensaver'
}
