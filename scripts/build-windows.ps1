# Builds Bloodpaper on Windows 11 x86-64 (experimental Blood target).
# Requires: blood.exe on PATH, Clang 16+, lld-link.exe, MSVC Build Tools, Windows 10/11 SDK.
$ErrorActionPreference = "Stop"

New-Item -ItemType Directory -Force -Path dist | Out-Null
$blood = Join-Path $PSScriptRoot "blood.cmd"
& $blood build bloodpaper.app.main -o dist\bloodpaper.exe
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Built dist\bloodpaper.exe"
