# Starry Night screensaver: per-user install (no administrator rights needed).
#
# Copies StarryNight.scr (+ starry-app.exe and uninstall helpers) to
# %LOCALAPPDATA%\Programs\StarryNight, registers it in Add/Remove Programs,
# sets it as the current user's screensaver, and opens Screen Saver Settings.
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
$srcDir = Split-Path -Parent $src

$appSrc = Join-Path $srcDir 'starry-app.exe'
if (-not (Test-Path -LiteralPath $appSrc)) {
    $cargoApp = Join-Path $PSScriptRoot '..\..\target\release\starry-app.exe'
    if (Test-Path -LiteralPath $cargoApp) {
        $appSrc = (Resolve-Path -LiteralPath $cargoApp).Path
    } else {
        $appSrc = $null
    }
}

# Stop running instances cleanly before replacing files to avoid sharing violations.
$running = Get-Process -Name 'StarryNight', 'starry-app' -ErrorAction SilentlyContinue
if ($running) {
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 250
}

$dest = Join-Path $env:LOCALAPPDATA 'Programs\StarryNight'
New-Item -ItemType Directory -Force -Path $dest | Out-Null

# Cross-installer ARP hygiene: remove prior Inno Setup entry/uninstaller if switching methods.
$innoArp = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\{7B2E4C91-8A4D-4F6E-9B12-5C8D3E1F4A90}_is1'
if (Test-Path $innoArp) { Remove-Item $innoArp -Recurse -Force }
foreach ($stale in @('unins000.exe', 'unins000.dat')) {
    $stalePath = Join-Path $dest $stale
    if (Test-Path -LiteralPath $stalePath) { Remove-Item -LiteralPath $stalePath -Force -ErrorAction SilentlyContinue }
}

$scr = Join-Path $dest 'StarryNight.scr'
Copy-Item -LiteralPath $src -Destination $scr -Force
Unblock-File -LiteralPath $scr -ErrorAction SilentlyContinue

if ($appSrc) {
    $appDest = Join-Path $dest 'starry-app.exe'
    Copy-Item -LiteralPath $appSrc -Destination $appDest -Force
    Unblock-File -LiteralPath $appDest -ErrorAction SilentlyContinue
}

foreach ($helper in @('uninstall.ps1', 'uninstall.cmd', 'README.txt')) {
    $helperSrc = Join-Path $PSScriptRoot $helper
    if (Test-Path -LiteralPath $helperSrc) {
        $helperDest = Join-Path $dest $helper
        Copy-Item -LiteralPath $helperSrc -Destination $helperDest -Force
        Unblock-File -LiteralPath $helperDest -ErrorAction SilentlyContinue
    }
}

# Windows has historically launched SCRNSAVE.EXE paths containing spaces
# unreliably; use the 8.3 short path when the volume provides one.
$scrRegValue = $scr
if ($scrRegValue.Contains(' ')) {
    try {
        $fso = New-Object -ComObject Scripting.FileSystemObject
        $short = $fso.GetFile($scrRegValue).ShortPath
        if ($short -and -not $short.Contains(' ')) { $scrRegValue = $short }
    } catch {
        # Short paths may be disabled on the volume; keep the full path.
    }
}

$desk = 'HKCU:\Control Panel\Desktop'
Set-ItemProperty $desk -Name 'SCRNSAVE.EXE' -Value $scrRegValue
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
Set-ItemProperty $marker -Name 'ScrnsaveValue' -Value $scrRegValue

# Create Start Menu shortcut.
$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
if (Test-Path -LiteralPath $startMenu) {
    $ws = New-Object -ComObject WScript.Shell
    $shortcutTarget = if ($appSrc) { Join-Path $dest 'starry-app.exe' } else { $scr }
    $lnk = $ws.CreateShortcut((Join-Path $startMenu 'Starry Night.lnk'))
    $lnk.TargetPath = $shortcutTarget
    $lnk.WorkingDirectory = $dest
    $lnk.IconLocation = "$scr,0"
    $lnk.Save()
}

# Register in Add/Remove Programs (Installed Apps) so uninstall works identically to install.exe.
$arpKey = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\StarryNight'
New-Item -Force -Path $arpKey | Out-Null
$ver = (Get-Item -LiteralPath $scr).VersionInfo.ProductVersion
if ([string]::IsNullOrWhiteSpace($ver)) { $ver = '0.2.0' }
$sizeKb = [int][Math]::Ceiling(((Get-ChildItem -LiteralPath $dest -File | Measure-Object -Property Length -Sum).Sum) / 1KB)
$uninstallCmd = Join-Path $dest 'uninstall.cmd'
$uninstallPs1 = Join-Path $dest 'uninstall.ps1'

Set-ItemProperty $arpKey -Name 'DisplayName' -Value 'Starry Night'
Set-ItemProperty $arpKey -Name 'DisplayVersion' -Value $ver
Set-ItemProperty $arpKey -Name 'Publisher' -Value '2bitoperations'
Set-ItemProperty $arpKey -Name 'DisplayIcon' -Value $scr
Set-ItemProperty $arpKey -Name 'InstallLocation' -Value $dest
Set-ItemProperty $arpKey -Name 'URLInfoAbout' -Value 'https://github.com/2bitoperations/StarryExcusesForAMacScreensaver'
Set-ItemProperty $arpKey -Name 'EstimatedSize' -Value $sizeKb -Type DWord
Set-ItemProperty $arpKey -Name 'NoModify' -Value 1 -Type DWord
Set-ItemProperty $arpKey -Name 'NoRepair' -Value 1 -Type DWord
Set-ItemProperty $arpKey -Name 'UninstallString' -Value "`"$uninstallCmd`""
Set-ItemProperty $arpKey -Name 'QuietUninstallString' -Value "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File `"$uninstallPs1`" -Quiet"

Write-Host "Installed: $scrRegValue"
Write-Host "Settings file (created on first 'Settings...' click): $env:APPDATA\starry\config.toml"
if (-not $NoDialog) {
    Start-Process control.exe -ArgumentList 'desk.cpl,,@screensaver'
}
