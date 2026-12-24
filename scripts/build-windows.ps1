# Builds Bloodpaper on Windows 11 x86-64 (experimental Blood target).
# Requires: blood.exe on PATH, Clang 16+, lld-link.exe, MSVC Build Tools, Windows 10/11 SDK.
$ErrorActionPreference = "Stop"

New-Item -ItemType Directory -Force -Path dist | Out-Null
# bp_win_d3d11.c includes bp_win_fx.c and bp_win_image_backend.c so the locked
# host/package.blood source list remains unchanged for parallel ABI branches.
$fxSource = Join-Path $PSScriptRoot "..\host\native\windows\bp_win_fx.c"
if (-not (Test-Path $fxSource)) { throw "Missing Windows FX translation unit: $fxSource" }
$blood = Join-Path $PSScriptRoot "blood.cmd"
& $blood build bloodpaper.app.main -o dist\bloodpaper.exe
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Built dist\bloodpaper.exe"
