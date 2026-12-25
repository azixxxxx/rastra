# Builds Bloodpaper v1.0.0 GA release binary on Windows 11 x86-64 via Cargo.
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $repoRoot
try {
    New-Item -ItemType Directory -Force -Path dist | Out-Null
    cargo build --release -p bp-app
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Copy-Item -LiteralPath "target\release\bloodpaper.exe" -Destination "dist\bloodpaper.exe" -Force
    Write-Host "Built dist\bloodpaper.exe"
} finally {
    Pop-Location
}
