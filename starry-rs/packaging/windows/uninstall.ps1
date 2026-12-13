# Starry Night screensaver: remove the per-user install made by install.ps1.
# Your settings file (%APPDATA%\starry\config.toml) is left in place.
param(
    [switch]$Quiet
)

$ErrorActionPreference = 'Stop'

function Remove-Tree {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return }
    try {
        Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop
    } catch {
        & cmd.exe /c "rmdir /s /q `"$Path`"" 2>$null | Out-Null
    }
}

$dest    = Join-Path $env:LOCALAPPDATA 'Programs\StarryNight'
$desk    = 'HKCU:\Control Panel\Desktop'
$marker  = 'HKCU:\Software\StarryNight'
$arpKey  = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\StarryNight'

# Stop running instances cleanly so executables aren't locked.
$running = Get-Process -Name 'StarryNight', 'starry-app' -ErrorAction SilentlyContinue
if ($running) {
    $running | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 250
}

$ours    = (Get-ItemProperty $marker -Name 'ScrnsaveValue' -ErrorAction SilentlyContinue).ScrnsaveValue
$current = (Get-ItemProperty $desk -Name 'SCRNSAVE.EXE' -ErrorAction SilentlyContinue).'SCRNSAVE.EXE'

# Only unset the screensaver if it is still the one we installed.
if ($ours -and $current -eq $ours) {
    Remove-ItemProperty $desk -Name 'SCRNSAVE.EXE'
    Set-ItemProperty $desk -Name 'ScreenSaveActive' -Value '0'

    if (-not ('StarryNight.NativeMethods' -as [type])) {
        Add-Type -Namespace StarryNight -Name NativeMethods -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll", SetLastError = true)]
public static extern bool SystemParametersInfoW(uint uiAction, uint uiParam, System.IntPtr pvParam, uint fWinIni);
'@
    }
    # SPI_SETSCREENSAVEACTIVE (0x0011), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE (0x03)
    [void][StarryNight.NativeMethods]::SystemParametersInfoW(0x0011, 0, [IntPtr]::Zero, 0x03)
}

if (Test-Path $marker) { Remove-Item $marker -Recurse -Force }
if (Test-Path $arpKey) { Remove-Item $arpKey -Recurse -Force }

$startMenu = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs'
foreach ($lnk in @('Starry Night.lnk', 'Starry Night Settings.lnk')) {
    $lnkPath = Join-Path $startMenu $lnk
    if (Test-Path -LiteralPath $lnkPath) { Remove-Item -LiteralPath $lnkPath -Force -ErrorAction SilentlyContinue }
}

# Move out of $dest before deleting it, and schedule delayed cleanup if uninstall.cmd is running from $dest.
Set-Location $env:TEMP
Remove-Tree $dest
if (Test-Path -LiteralPath $dest) {
    Start-Process -FilePath 'cmd.exe' -WindowStyle Hidden -ArgumentList "/c ping -n 2 127.0.0.1 >nul & rmdir /s /q `"$dest`""
}

if (-not $Quiet) {
    Write-Host 'Starry Night screensaver removed.'
}
