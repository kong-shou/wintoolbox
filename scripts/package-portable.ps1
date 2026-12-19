# Package a portable WinToolbox folder + zip from the release build.
#
# ASCII only on purpose: Windows PowerShell 5.1 reads BOM-less UTF-8 .ps1 as ANSI
# and Chinese comments eat the following code (see docs/handover section 10.2).
#
# Usage:
#   .\scripts\package-portable.ps1
#   .\scripts\package-portable.ps1 -SkipBuild
#
# What it does:
#   1. cargo build --release (toolbox-app + toolbox-cli)
#   2. copy the two exes + docs/portable-notes.txt into a versioned folder
#   3. zip it under target\release\ and print size + sha256

param(
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$version = (Select-String -Path "toolbox\toolbox-app\Cargo.toml" -Pattern 'version\.workspace').Count
if ($version -lt 1) { throw "unexpected Cargo.toml layout" }
# workspace version is the single source of truth
$workspaceVersion = (Get-Content "Cargo.toml" -Raw) -match 'version = "([0-9]+\.[0-9]+\.[0-9]+)"'
$version = $Matches[1]
Write-Host "WinToolbox $version" -ForegroundColor Cyan

if (-not $SkipBuild) {
    Write-Host "==> cargo build --release" -ForegroundColor DarkGray
    & (Join-Path $PSScriptRoot "build.ps1") build --release
    if ($LASTEXITCODE -ne 0) { throw "release build failed" }
}

$app = "target\release\toolbox-app.exe"
$cli = "target\release\toolbox.exe"
foreach ($exe in @($app, $cli)) {
    if (-not (Test-Path $exe)) { throw "missing $exe (run without -SkipBuild)" }
}

$name = "WinToolbox-$version-portable"
$outDir = "target\release\$name"
if (Test-Path $outDir) { Remove-Item $outDir -Recurse -Force }
New-Item -ItemType Directory -Path $outDir | Out-Null

Copy-Item $app $outDir
Copy-Item $cli $outDir
# ASCII file name on purpose: PS 5.1's Compress-Archive does not always set the
# zip UTF-8 name flag, and a Chinese entry name shows up as mojibake in Explorer.
Copy-Item "docs\portable-notes.txt" (Join-Path $outDir "README.txt")

# Dynamic cdylib plugins live in target\release\plugins\ and are loaded from
# <exe dir>\plugins\. Stage them first, then ship the directory (empty is OK).
Write-Host "==> staging dynamic plugins" -ForegroundColor DarkGray
& (Join-Path $PSScriptRoot "stage-plugins.ps1") -Profile release -SkipBuild
if ($LASTEXITCODE -ne 0) { throw "dynamic plugin staging failed (build release first)" }

$pluginSrc = "target\release\plugins"
$pluginOut = Join-Path $outDir "plugins"
New-Item -ItemType Directory -Force -Path $pluginOut | Out-Null
$pluginDlls = @()
if (Test-Path $pluginSrc) {
    $pluginDlls = @(Get-ChildItem $pluginSrc -Filter *.dll)
}
if ($pluginDlls.Count -gt 0) {
    $pluginDlls | Copy-Item -Destination $pluginOut -Force
    Write-Host ("    plugins: " + (($pluginDlls | ForEach-Object { $_.Name }) -join ", ")) -ForegroundColor Green
} else {
    Write-Host "    plugins: (none - drop *.dll here)" -ForegroundColor DarkGray
}

$zip = "target\release\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $outDir "*") -DestinationPath $zip -CompressionLevel Optimal

$sizeMb = [math]::Round((Get-Item $zip).Length / 1MB, 1)
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash
Write-Host ""
Write-Host "OK  $zip" -ForegroundColor Green
Write-Host "    size   : $sizeMb MB"
Write-Host "    sha256 : $hash"
Write-Host "    folder : $outDir"
