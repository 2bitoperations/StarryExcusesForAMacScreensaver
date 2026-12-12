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
if (Test-Path $dest)   { Remove-Item $dest -Recurse -Force }
Write-Host 'Starry Night screensaver removed.'
