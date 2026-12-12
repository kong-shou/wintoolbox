# Stage the cdylib plugins (audio-lan / speech-lan) where the host loads them.
#
# Why this exists: dynamic plugins are `crate-type = ["cdylib"]`. `cargo build`
# drops `<name>.dll` in `target\<profile>\`, but the host only scans
# `target\<profile>\plugins\`. Without this step a normal build silently loses
# those plugins from the plugin list (dynplug logs a warning, but the plugin
# simply is not there). Run it after every build, or let build.ps1 call it.
#
# ASCII only on purpose: Windows PowerShell 5.1 reads BOM-less UTF-8 .ps1 as
# ANSI, and non-ASCII bytes eat the following code.
#
# Usage:
#   .\scripts\stage-plugins.ps1                 # build + stage, release
#   .\scripts\stage-plugins.ps1 -Profile debug
#   .\scripts\stage-plugins.ps1 -SkipBuild      # only copy what already exists

param(
    [ValidateSet('debug', 'release', 'fast')]
    [string]$Profile = 'release',
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root

$targetDir = Join-Path $root "target\$Profile"
$pluginDir = Join-Path $targetDir "plugins"

# Discover every plugin crate that builds as a cdylib.
$cdylibs = @()
foreach ($toml in Get-ChildItem "crates\plugins\*\Cargo.toml") {
    $text = Get-Content $toml.FullName -Raw
    if ($text -notmatch 'crate-type\s*=\s*\[[^\]]*"cdylib"') { continue }
    $m = [regex]::Match($text, '(?m)^\s*name\s*=\s*"([^"]+)"')
    if (-not $m.Success) { continue }
    $pkg = $m.Groups[1].Value
    $cdylibs += [pscustomobject]@{
        Package = $pkg
        Dll     = ($pkg -replace '-', '_') + ".dll"
        Toml    = $toml.FullName
    }
}

if ($cdylibs.Count -eq 0) {
    Write-Host "no cdylib plugin found - nothing to stage" -ForegroundColor DarkGray
    exit 0
}

if (-not $SkipBuild) {
    $profileArgs = @()
    if ($Profile -eq 'release') { $profileArgs += '--release' } else { $profileArgs += @('--profile', $Profile) }
    $cargoArgs = @('build') + $profileArgs
    foreach ($p in $cdylibs) { $cargoArgs += @('-p', $p.Package) }
    Write-Host ("==> cargo " + ($cargoArgs -join ' ')) -ForegroundColor DarkGray
    # build.ps1 stages plugins after a successful build; that is exactly what we
    # are doing here, so suppress it to avoid the double run (and recursion).
    $env:WINTOOLBOX_SKIP_STAGE = "1"
    try {
        & (Join-Path $PSScriptRoot "build.ps1") @cargoArgs
    } finally {
        Remove-Item Env:\WINTOOLBOX_SKIP_STAGE -ErrorAction SilentlyContinue
    }
    if ($LASTEXITCODE -ne 0) { throw "cdylib build failed (exit $LASTEXITCODE)" }
}

New-Item -ItemType Directory -Force -Path $pluginDir | Out-Null

$staged = 0
$missing = @()
foreach ($p in $cdylibs) {
    $src = Join-Path $targetDir $p.Dll
    if (-not (Test-Path $src)) { $missing += $p.Dll; continue }
    $dst = Join-Path $pluginDir $p.Dll
    Copy-Item $src $dst -Force
    $kb = [math]::Round((Get-Item $dst).Length / 1KB, 1)
    Write-Host ("    staged {0} -> plugins\{1} ({2} KB)" -f $p.Dll, $p.Dll, $kb) -ForegroundColor Green
    $staged++
}

if ($missing.Count -gt 0) {
    throw ("cdylib output missing in target\{0}: {1} (run without -SkipBuild)" -f $Profile, ($missing -join ', '))
}

Write-Host ("OK  {0} dynamic plugin(s) staged into {1}" -f $staged, $pluginDir) -ForegroundColor Green
Write-Host "    note: .loaded\ is pruned at load time (newest few copies per plugin)" -ForegroundColor DarkGray
