# Build and package the Windows screensaver zip (StarryNight-windows-x86_64.zip).
#
# Usage (from anywhere):
#   powershell -NoProfile -ExecutionPolicy Bypass -File .\starry-rs\packaging\build-windows.ps1
#   pwsh -File starry-rs/packaging/build-windows.ps1 -SkipBuild -OutDir StarryNight-windows-x86_64 -ZipPath StarryNight-windows-x86_64.zip
param(
    [switch]$SkipBuild,
    [switch]$Locked,
    [string]$OutDir,
    [string]$ZipPath
)

$ErrorActionPreference = 'Stop'

$starryRsDir = Split-Path -Parent $PSScriptRoot
$releaseDir = Join-Path $starryRsDir 'target\release'
$callerCwd = (Get-Location).Path

if (-not $OutDir) {
    $OutDir = Join-Path $releaseDir 'StarryNight-windows-x86_64'
} elseif (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = [System.IO.Path]::GetFullPath((Join-Path $callerCwd $OutDir))
}

if (-not $ZipPath) {
    $ZipPath = "$OutDir.zip"
} elseif (-not [System.IO.Path]::IsPathRooted($ZipPath)) {
    $ZipPath = [System.IO.Path]::GetFullPath((Join-Path $callerCwd $ZipPath))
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

if (Test-Path -LiteralPath $OutDir) {
    Remove-Item -LiteralPath $OutDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

Copy-Item -LiteralPath $scrSrc -Destination (Join-Path $OutDir 'StarryNight.scr') -Force
Copy-Item -LiteralPath $appSrc -Destination (Join-Path $OutDir 'starry-app.exe') -Force
Copy-Item -Path (Join-Path $PSScriptRoot 'windows\*') -Destination $OutDir -Force

$zipParent = Split-Path -Parent $ZipPath
if ($zipParent -and -not (Test-Path -LiteralPath $zipParent)) {
    New-Item -ItemType Directory -Force -Path $zipParent | Out-Null
}
if (Test-Path -LiteralPath $ZipPath) {
    Remove-Item -LiteralPath $ZipPath -Force
}
Compress-Archive -Path (Join-Path $OutDir '*') -DestinationPath $ZipPath -Force

Write-Host "Packaged folder: $OutDir"
Write-Host "Packaged zip:    $ZipPath"
