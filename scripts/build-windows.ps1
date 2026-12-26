# Builds Rastra release binary on Windows 11 x86-64 via Cargo.
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $repoRoot
try {
    New-Item -ItemType Directory -Force -Path dist | Out-Null
    cargo build --release --locked -p bp-app
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    $bytes = (Get-Item -LiteralPath "target\release\rastra.exe").Length
    Write-Host "rastra.exe: $bytes bytes"
    if ($bytes -gt 10MB) { throw "Exceeded 10 MiB ceiling" }
    if ($bytes -gt 5.5MB) { throw "Exceeded 5.5 MiB target" }
    Copy-Item -LiteralPath "target\release\rastra.exe" -Destination "dist\rastra.exe" -Force
    Write-Host "Built dist\rastra.exe"
} finally {
    Pop-Location
}
