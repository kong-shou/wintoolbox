<#
.SYNOPSIS
    cargo wrapper that injects the MSVC / Windows SDK environment.

.DESCRIPTION
    A plain shell does not define LIB / INCLUDE, so link.exe fails with
        LNK1181: cannot open input file 'kernel32.lib'
    This script locates the newest MSVC toolset and Windows SDK, sets the
    variables, then forwards every argument to cargo.

    Note: never run cargo from Git Bash here. Git Bash ships /usr/bin/link
    (a Unix hardlink tool) which rustc picks up as the MSVC linker and then
    fails with "link: extra operand".

.EXAMPLE
    .\scripts\build.ps1 check --workspace
    .\scripts\build.ps1 test --workspace
    .\scripts\build.ps1 run -p toolbox-cli -- doctor

.NOTES
    PowerShell parses single-dash words such as `-p` as parameter names, so
    passing them inline fails ("parameter PipelineVariable was specified more
    than once"). Either build the whole workspace, or splat an array:
        .\scripts\build.ps1 build --workspace
        $ca = @('build','--release','-p','toolbox-app')
        .\scripts\build.ps1 @ca
#>
param([Parameter(ValueFromRemainingArguments = $true)][string[]]$CargoArgs)

$ErrorActionPreference = "Stop"

# Locate the VC toolset. vswhere covers every VS/BuildTools install layout
# (local machine, CI runner, other people's machines); the hard-coded path is
# only a fallback for boxes where vswhere is missing.
$vsRoot = ""
$vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $found = & $vswhere -latest -products * `
        -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -property installationPath 2>$null
    if ($found) { $vsRoot = ($found | Select-Object -First 1).Trim() }
}
if (-not $vsRoot -or -not (Test-Path (Join-Path $vsRoot "VC\Tools\MSVC"))) {
    $vsRoot = "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools"
}

$msvc = Get-ChildItem "$vsRoot\VC\Tools\MSVC" -Directory -ErrorAction SilentlyContinue |
    Sort-Object Name -Descending | Select-Object -First 1
if (-not $msvc) {
    throw "MSVC toolset not found under '$vsRoot'. Install Visual Studio (or Build Tools) with the C++ workload."
}

$sdkRoot = "C:\Program Files (x86)\Windows Kits\10"
$sdkVer = Get-ChildItem "$sdkRoot\Lib" -Directory -ErrorAction SilentlyContinue |
    Sort-Object Name -Descending | Select-Object -First 1
if (-not $sdkVer) { throw "Windows SDK not found." }

$v = $sdkVer.Name
$env:LIB = @(
    "$($msvc.FullName)\lib\x64",
    "$sdkRoot\Lib\$v\ucrt\x64",
    "$sdkRoot\Lib\$v\um\x64"
) -join ";"

$env:INCLUDE = @(
    "$($msvc.FullName)\include",
    "$sdkRoot\Include\$v\ucrt",
    "$sdkRoot\Include\$v\um",
    "$sdkRoot\Include\$v\shared",
    "$sdkRoot\Include\$v\winrt",
    "$sdkRoot\Include\$v\cppwinrt"
) -join ";"

$env:PATH = "$($msvc.FullName)\bin\Hostx64\x64;$env:PATH"
$env:VSLANG = "1033"

# Always run from the workspace root so the script works from any cwd
Set-Location (Split-Path $PSScriptRoot -Parent)

$cargo = Join-Path $env:USERPROFILE ".cargo\bin\cargo.exe"
if (-not (Test-Path $cargo)) { throw "cargo not found at $cargo" }

Write-Host "MSVC $($msvc.Name) | SDK $v" -ForegroundColor DarkGray

# cargo writes progress to stderr; with ErrorActionPreference=Stop that aborts.
# Switch to Continue and merge both streams so output passes through verbatim.
$ErrorActionPreference = "Continue"
& $cargo @CargoArgs 2>&1 | ForEach-Object { $_ }
$code = $LASTEXITCODE

# `cargo build` never puts cdylib plugins into target\<profile>\plugins\ — the
# host only scans that directory, so without this step audio-lan / speech-lan
# silently disappear from the plugin list after a normal build.
#   WINTOOLBOX_SKIP_STAGE breaks the recursion: stage-plugins.ps1 builds the
#   cdylib crates through this same script.
if ($code -eq 0 -and -not $env:WINTOOLBOX_SKIP_STAGE -and $CargoArgs.Count -gt 0 -and $CargoArgs[0] -eq 'build') {
    $profile = "debug"
    for ($i = 1; $i -lt $CargoArgs.Count; $i++) {
        if ($CargoArgs[$i] -eq "--release") { $profile = "release"; break }
        if ($CargoArgs[$i] -eq "--profile" -and ($i + 1) -lt $CargoArgs.Count) { $profile = $CargoArgs[$i + 1]; break }
    }
    $env:WINTOOLBOX_SKIP_STAGE = "1"
    try {
        & (Join-Path $PSScriptRoot "stage-plugins.ps1") -Profile $profile -SkipBuild
        if ($LASTEXITCODE -ne 0) { $code = 1 }
    } catch {
        Write-Host "stage-plugins failed: $_" -ForegroundColor Red
        $code = 1
    } finally {
        Remove-Item Env:\WINTOOLBOX_SKIP_STAGE -ErrorAction SilentlyContinue
    }
}

exit $code
