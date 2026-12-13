# Build and package all Windows x64 release artifacts:
#   - starry-night-<version>-windows-x64.zip          (portable + PowerShell installer)
#   - starry-night-<version>-windows-x64-install.exe  (Inno Setup 6 graphical wizard)
#   - starry-night-<version>-windows-x64.msix         (Microsoft Store-ready MSIX)
#
# Usage (from anywhere):
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\starry-rs\packaging\build-windows.ps1
#   pwsh -File starry-rs/packaging/build-windows.ps1 -SkipBuild -RequireInstallers -Version 0.2.2 -OutDir dist-windows
param(
    [switch]$SkipBuild,
    [switch]$Locked,
    [switch]$RequireInstallers,
    [string]$Version,
    [string]$OutDir
)

$ErrorActionPreference = 'Stop'

function Remove-Tree {
    param([string]$Path)
    if (-not (Test-Path -LiteralPath $Path)) { return }
    try {
        Remove-Item -LiteralPath $Path -Recurse -Force -ErrorAction Stop
    } catch {
        & cmd.exe /c "rmdir /s /q `"$Path`"" 2>$null | Out-Null
        if (Test-Path -LiteralPath $Path) {
            throw "Failed to remove directory: $Path"
        }
    }
}

function Find-Iscc {
    $cmd = Get-Command 'iscc' -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    foreach ($p in @(
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe"
    )) {
        if ($p -and (Test-Path -LiteralPath $p)) { return $p }
    }
    return $null
}

function Find-MakeAppx {
    $cmd = Get-Command 'makeappx' -ErrorAction SilentlyContinue
    if ($cmd) { return $cmd.Source }
    $kitsRoot = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    if (Test-Path -LiteralPath $kitsRoot) {
        $match = Get-ChildItem -LiteralPath $kitsRoot -Filter 'makeappx.exe' -Recurse -ErrorAction SilentlyContinue |
            Where-Object { $_.FullName -match '\\x64\\makeappx\.exe$' } |
            Sort-Object FullName -Descending |
            Select-Object -First 1
        if ($match) { return $match.FullName }
    }
    return $null
}

$starryRsDir = Split-Path -Parent $PSScriptRoot
$releaseDir = Join-Path $starryRsDir 'target\release'
$callerCwd = (Get-Location).Path

if (-not $Version) {
    $cargoToml = Get-Content -LiteralPath (Join-Path $starryRsDir 'Cargo.toml') -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $Version = $Matches[1]
    } else {
        throw 'Could not determine workspace version from starry-rs/Cargo.toml'
    }
}
if ($Version -notmatch '^\d+\.\d+\.\d+$') {
    throw "Version must be strict X.Y.Z for PE/Inno/MSIX compatibility, got '$Version'"
}

if (-not $OutDir) {
    $OutDir = Join-Path $releaseDir 'dist-windows'
} elseif (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = [System.IO.Path]::GetFullPath((Join-Path $callerCwd $OutDir))
}

if (-not $SkipBuild) {
    $cargoArgs = @('build', '--release', '-p', 'starry-app')
    if ($Locked) { $cargoArgs += '--locked' }
    Push-Location $starryRsDir
    try {
        & cargo @cargoArgs
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

$scrSrc = Join-Path $releaseDir 'starry-scr.exe'
$appSrc = Join-Path $releaseDir 'starry-app.exe'
if (-not (Test-Path -LiteralPath $scrSrc)) { throw "Missing build artifact: $scrSrc" }
if (-not (Test-Path -LiteralPath $appSrc)) { throw "Missing build artifact: $appSrc" }

Remove-Tree $OutDir
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# 1. Stage portable payload + PowerShell/cmd installer scripts, then zip.
$stageDir = Join-Path $releaseDir '_stage-windows-x64'
Remove-Tree $stageDir
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

Copy-Item -LiteralPath $scrSrc -Destination (Join-Path $stageDir 'StarryNight.scr') -Force
Copy-Item -LiteralPath $appSrc -Destination (Join-Path $stageDir 'starry-app.exe') -Force
foreach ($f in @('install.cmd', 'install.ps1', 'uninstall.cmd', 'uninstall.ps1', 'README.txt')) {
    Copy-Item -LiteralPath (Join-Path $PSScriptRoot "windows\$f") -Destination (Join-Path $stageDir $f) -Force
}

$zipName = "starry-night-$Version-windows-x64.zip"
$zipPath = Join-Path $OutDir $zipName
Compress-Archive -Path (Join-Path $stageDir '*') -DestinationPath $zipPath -Force
Write-Host "Packaged zip:       $zipPath"

# 2. Graphical Inno Setup 6 installer (-install.exe).
$iscc = Find-Iscc
if ($iscc) {
    $issPath = Join-Path $PSScriptRoot 'windows\installer.iss'
    $exeBase = "starry-night-$Version-windows-x64-install"
    & $iscc "/DAppVersion=$Version" "/DPayloadDir=$stageDir" "/DOutputDir=$OutDir" "/DOutputBaseFilename=$exeBase" $issPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC.exe failed with exit code $LASTEXITCODE"
    }
    Write-Host "Packaged installer: $(Join-Path $OutDir "$exeBase.exe")"
} elseif ($RequireInstallers) {
    throw 'Inno Setup 6 (ISCC.exe) not found, and -RequireInstallers was specified.'
} else {
    Write-Warning 'Inno Setup 6 (ISCC.exe) not found; skipping graphical -install.exe.'
}

# 3. Microsoft Store-ready MSIX (.msix).
$makeappx = Find-MakeAppx
if ($makeappx) {
    $msixStage = Join-Path $releaseDir '_stage-windows-msix'
    Remove-Tree $msixStage
    New-Item -ItemType Directory -Force -Path (Join-Path $msixStage 'Assets') | Out-Null

    Copy-Item -LiteralPath $appSrc -Destination (Join-Path $msixStage 'starry-app.exe') -Force
    Copy-Item -Path (Join-Path $PSScriptRoot 'branding\msix\*.png') -Destination (Join-Path $msixStage 'Assets') -Force

    $manifest = (Get-Content -LiteralPath (Join-Path $PSScriptRoot 'windows\AppxManifest.xml.in') -Raw)
    $manifest = $manifest.Replace('@VERSION@', "$Version.0").Replace('@PUBLISHER@', 'CN=2bitoperations')
    Set-Content -LiteralPath (Join-Path $msixStage 'AppxManifest.xml') -Value $manifest -Encoding UTF8

    $msixPath = Join-Path $OutDir "starry-night-$Version-windows-x64.msix"
    & $makeappx pack /o /d $msixStage /p $msixPath
    if ($LASTEXITCODE -ne 0) {
        throw "makeappx.exe failed with exit code $LASTEXITCODE"
    }
    Write-Host "Packaged MSIX:      $msixPath"
} elseif ($RequireInstallers) {
    throw 'Windows SDK makeappx.exe not found, and -RequireInstallers was specified.'
} else {
    Write-Warning 'Windows SDK makeappx.exe not found; skipping .msix.'
}
