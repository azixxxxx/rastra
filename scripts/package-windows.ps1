[CmdletBinding()]
param(
    [string]$Version = "",
    [switch]$SkipBuild,
    [string]$OutDir = "dist\release"
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$exePath = Join-Path $repoRoot "dist\rastra.exe"
$licensePath = Join-Path $repoRoot "LICENSE"
$readmePath = Join-Path $repoRoot "README.md"
$buildScript = Join-Path $PSScriptRoot "build-windows.ps1"

if (-not $SkipBuild -or -not (Test-Path -LiteralPath $exePath)) {
    Write-Host "Building dist\rastra.exe..."
    Push-Location $repoRoot
    try {
        & $buildScript
        if ($LASTEXITCODE -ne 0) {
            throw "build-windows.ps1 failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
}

foreach ($required in @($exePath, $licensePath, $readmePath)) {
    if (-not (Test-Path -LiteralPath $required)) {
        throw "Required release artifact missing: $required"
    }
}

if ([string]::IsNullOrWhiteSpace($Version)) {
    $verOut = (& $exePath --version 2>&1 | Out-String).Trim()
    if ($LASTEXITCODE -ne 0) {
        throw "Failed to query rastra.exe --version (exit $LASTEXITCODE): $verOut"
    }
    if ($verOut -match '^rastra\s+([0-9]+\.[0-9]+\.[0-9]+(?:[.-][0-9A-Za-z.+-]+)?)\b') {
        $Version = $Matches[1]
    } else {
        throw "Unable to parse semver from rastra.exe --version: $verOut"
    }
}
if ($Version -notmatch '^[0-9]+\.[0-9]+\.[0-9]+([.-][0-9A-Za-z.+-]+)?$' -or $Version.Contains("..")) {
    throw "Invalid release version: $Version"
}

$releaseDir = if ([System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir
} else {
    Join-Path $repoRoot $OutDir
}
New-Item -ItemType Directory -Force -Path $releaseDir | Out-Null

$zipName = "rastra-$Version-windows-x64.zip"
$zipPath = Join-Path $releaseDir $zipName
$sumsPath = Join-Path $releaseDir "SHA256SUMS.txt"

$runId = [System.Guid]::NewGuid().ToString("N")
$stageDir = Join-Path ([System.IO.Path]::GetTempPath()) "rastra-stage-$runId"
$verifyDir = Join-Path ([System.IO.Path]::GetTempPath()) "rastra-verify-$runId"

try {
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
    Copy-Item -LiteralPath $exePath -Destination (Join-Path $stageDir "rastra.exe") -Force
    Copy-Item -LiteralPath $licensePath -Destination (Join-Path $stageDir "LICENSE") -Force
    Copy-Item -LiteralPath $readmePath -Destination (Join-Path $stageDir "README.md") -Force

    $catalog = Join-Path $repoRoot "catalog"
    $v2 = Join-Path $catalog "v2"
    $manifestPath = Join-Path $v2 "manifest.json"
    $manifest = Get-Content -LiteralPath $manifestPath -Raw | ConvertFrom-Json
    $assets = @("v1\index.json", "v2\manifest.json", "v2\index.lz4")
    $shards = @(Get-ChildItem -LiteralPath $v2 -Filter "details-*.lz4" -File)
    if (!$shards.Count -or $shards.Count -ne $manifest.details_shards.Count) { throw "Unexpected v2 shards" }
    foreach ($shard in $manifest.details_shards) {
        if ($shard.file -cnotmatch '^details-[0-9]+\.lz4$') { throw "Invalid shard name" }
        $assets += "v2\$($shard.file)"
    }
    foreach ($tier in @("v1","v2")) {
        New-Item -ItemType Directory -Path (Join-Path $stageDir "catalog\$tier") -Force | Out-Null
    }
    foreach ($file in $assets) {
        Copy-Item -LiteralPath (Join-Path $catalog $file) -Destination (Join-Path $stageDir "catalog\$file")
    }

    if (Test-Path -LiteralPath $zipPath) {
        Remove-Item -LiteralPath $zipPath -Force
    }
    Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath -Force

    $zipHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    $sumsLine = "$zipHash  $zipName`n"
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($sumsPath, $sumsLine, $utf8NoBom)

    # Verify SHA256SUMS.txt integrity (UTF-8 no BOM, LF, exact hash match).
    $rawBytes = [System.IO.File]::ReadAllBytes($sumsPath)
    if ($rawBytes.Length -ge 3 -and $rawBytes[0] -eq 0xEF -and $rawBytes[1] -eq 0xBB -and $rawBytes[2] -eq 0xBF) {
        throw "SHA256SUMS.txt unexpectedly contains a UTF-8 BOM"
    }
    $sumsText = [System.IO.File]::ReadAllText($sumsPath, $utf8NoBom)
    if ($sumsText.Contains("`r")) {
        throw "SHA256SUMS.txt unexpectedly contains CR line endings"
    }
    $trimmed = $sumsText.TrimEnd("`n")
    if ($trimmed -notmatch '^([a-f0-9]{64})  (.+)$') {
        throw "SHA256SUMS.txt line does not match '<sha256>  <filename>': $trimmed"
    }
    $recordedHash = $Matches[1]
    $recordedFile = $Matches[2]
    $recomputedHash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($recordedFile -ne $zipName -or $recordedHash -ne $recomputedHash) {
        throw "SHA256 mismatch: recorded=($recordedHash $recordedFile) recomputed=($recomputedHash $zipName)"
    }

    # Verify archive extraction and extracted executable smoke check.
    New-Item -ItemType Directory -Force -Path $verifyDir | Out-Null
    Expand-Archive -LiteralPath $zipPath -DestinationPath $verifyDir -Force
    foreach ($expected in @("rastra.exe", "LICENSE", "README.md")) {
        $extractedPath = Join-Path $verifyDir $expected
        if (-not (Test-Path -LiteralPath $extractedPath)) {
            throw "Extracted archive missing required file: $expected"
        }
    }

    $extractedExe = Join-Path $verifyDir "rastra.exe"
    if ((Get-FileHash $extractedExe).Hash -ne (Get-FileHash $exePath).Hash) { throw "Executable changed in archive" }
    if ((Get-Item $extractedExe).Length -gt 5.5MB) { throw "Binary exceeds target" }
    foreach ($file in $assets) {
        $copy = Join-Path $verifyDir "catalog\$file"
        if ((Get-Item -LiteralPath $copy).Length -le 0 -or
            (Get-FileHash -LiteralPath $copy).Hash -ne (Get-FileHash -LiteralPath (Join-Path $catalog $file)).Hash) {
            throw "Archive catalog mismatch: $file"
        }
    }
    foreach ($file in @("v1\index.json","v2\manifest.json")) {
        & $extractedExe catalog --verify (Join-Path $verifyDir "catalog\$file") | Out-Host
        if ($LASTEXITCODE -ne 0) { throw "Catalog verification failed: $file" }
    }
    $archiveV2 = Join-Path $verifyDir "catalog\v2"
    if ((Get-FileHash -LiteralPath (Join-Path $archiveV2 "index.lz4")).Hash -ne $manifest.index_lz4_sha256) {
        throw "Index checksum mismatch"
    }
    foreach ($shard in $manifest.details_shards) {
        if ((Get-FileHash -LiteralPath (Join-Path $archiveV2 $shard.file)).Hash -ne $shard.sha256) {
            throw "Shard checksum mismatch: $($shard.file)"
        }
    }
    $extractedVer = (& $extractedExe --version 2>&1 | Out-String).Trim()
    if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($extractedVer)) {
        throw "Extracted rastra.exe --version failed (exit $LASTEXITCODE): $extractedVer"
    }
    if ($extractedVer -notmatch ("^rastra\s+" + [regex]::Escape($Version) + "(?:\s|$)")) {
        throw "Extracted rastra.exe version mismatch: got '$extractedVer', expected 'rastra $Version ...'"
    }

    $zipInfo = Get-Item -LiteralPath $zipPath
    $exeInfo = Get-Item -LiteralPath $exePath
    Write-Host "Packaged: $zipPath"
    Write-Host ("  Binary size: {0} bytes ({1:N2} MiB)" -f $exeInfo.Length, ($exeInfo.Length / 1MB))
    Write-Host ("  Zip size:    {0} bytes ({1:N2} MiB)" -f $zipInfo.Length, ($zipInfo.Length / 1MB))
    Write-Host "  SHA-256:     $recomputedHash"
    Write-Host "  Checksums:   $sumsPath"
    Write-Host "  Verified:    $extractedVer"
} finally {
    if ([System.IO.Directory]::Exists($stageDir)) {
        [System.IO.Directory]::Delete($stageDir, $true)
    }
    if ([System.IO.Directory]::Exists($verifyDir)) {
        [System.IO.Directory]::Delete($verifyDir, $true)
    }
}
