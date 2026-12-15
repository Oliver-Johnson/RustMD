<#
.SYNOPSIS
  Builds an optimised rustmd.exe into .\dist.
.PARAMETER Backend
  Graphics backend: glow (OpenGL, the default: smaller and lighter) or wgpu (Direct3D 12,
  for machines without a working OpenGL driver).
#>
param(
    [ValidateSet('glow', 'wgpu')]
    [string]$Backend = 'glow'
)
# No $ErrorActionPreference = 'Stop' here: Windows PowerShell 5.1 would treat cargo's
# progress output on stderr as an error. Failures are checked by exit code instead.
Set-Location $PSScriptRoot

# Rust's GNU toolchain calls dlltool, which needs the GNU assembler (as.exe). Rustup doesn't
# ship one, so borrow WinLibs' MinGW-w64 (winget install BrechtSanders.WinLibs.POSIX.UCRT).
if (-not (Get-Command as.exe -ErrorAction SilentlyContinue)) {
    $winlibs = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Directory -Filter 'BrechtSanders.WinLibs*' -ErrorAction SilentlyContinue |
        ForEach-Object { Join-Path $_.FullName 'mingw64\bin' } |
        Where-Object { Test-Path (Join-Path $_ 'as.exe') } |
        Select-Object -First 1
    if (-not $winlibs) {
        throw 'No GNU assembler found. Install MinGW-w64 with: winget install BrechtSanders.WinLibs.POSIX.UCRT'
    }
    $env:PATH = "$winlibs;$env:PATH"
}

# In a deeply nested folder, build-script paths go past Windows' 260-character limit,
# so build somewhere shorter.
if (-not $env:CARGO_TARGET_DIR -and $PSScriptRoot.Length -gt 100) {
    $env:CARGO_TARGET_DIR = Join-Path $env:TEMP 'rustmd-target'
}
$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot 'target' }

$features = if ($Backend -eq 'wgpu') { @('--no-default-features', '--features', 'wgpu') } else { @() }
cargo build --release @features
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force dist | Out-Null
$out = if ($Backend -eq 'glow') { 'dist\rustmd.exe' } else { "dist\rustmd-$Backend.exe" }
try {
    Copy-Item (Join-Path $targetDir 'release\rustmd.exe') $out -Force -ErrorAction Stop
} catch {
    Write-Error "Built, but couldn't replace $out (is RustMD running from there? Close it and run this again): $_"
    exit 1
}
'Built {0} ({1:n1} MB)' -f $out, ((Get-Item $out).Length / 1MB)
