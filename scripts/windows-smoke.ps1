# Runs on windows-2025 without a GPU. The non-CPU offscreen path must use
# D3D11 WARP once L2-1B lands; before that merge the known native stub is
# reported explicitly and the mandatory CPU/headless checks still run.
$ErrorActionPreference = "Stop"
$exe = Join-Path $PSScriptRoot "..\dist\bloodpaper.exe"
$outDir = Join-Path $env:RUNNER_TEMP "bloodpaper-smoke"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

function Assert-Png([string]$Path) {
    if (!(Test-Path -LiteralPath $Path) -or (Get-Item -LiteralPath $Path).Length -le 0) {
        throw "Missing or empty PNG: $Path"
    }
    Write-Host "PNG verified: $Path ($((Get-Item -LiteralPath $Path).Length) bytes)"
}

function Test-KnownOffscreenStub {
    foreach ($file in Get-ChildItem -Path (Join-Path $PSScriptRoot "..\host\native\windows") -Filter *.c) {
        $text = Get-Content -LiteralPath $file.FullName -Raw
        $body = [regex]::Match($text, '(?m)^[ \t]*(?:BpErr|int32_t)\s+bp_host_render_shader_png\s*\([\s\S]*?\n\}').Value
        if ($body) {
            $returns = [regex]::Matches($body, 'return\s+[^;]+;')
            if ($returns.Count -eq 1 -and $returns[0].Value -match 'BP_ERR_UNSUPPORTED') { return $true }
        }
    }
    return $false
}

$cpuPng = Join-Path $outDir "aurora-cpu.png"
& $exe smoke-render aurora $cpuPng --width 320 --height 180 --time 2.0 --cpu
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Assert-Png $cpuPng

$gpuPng = Join-Path $outDir "aurora-warp.png"
$gpuOutput = (& $exe smoke-render aurora $gpuPng --width 320 --height 180 --time 2.0 2>&1 | Out-String)
$gpuExit = $LASTEXITCODE
$knownStub = Test-KnownOffscreenStub
if ($gpuExit -eq 0 -and $gpuOutput -match "via GPU") {
    Assert-Png $gpuPng
    Write-Host "D3D11 offscreen WARP path passed (aurora)"
    $ditherPng = Join-Path $outDir "dithering-warp.png"
    $ditherOutput = (& $exe smoke-render dithering $ditherPng --width 320 --height 180 --time 2.0 2>&1 | Out-String)
    if ($LASTEXITCODE -ne 0 -or $ditherOutput -notmatch "via GPU") {
        $ditherOutput
        throw "Offscreen GPU smoke failed for dithering (exit $LASTEXITCODE)"
    }
    Assert-Png $ditherPng
    Write-Host "D3D11 offscreen WARP path passed (dithering)"
} elseif ($knownStub -and $gpuOutput -match "via pure-Blood CPU") {
    if ($gpuExit -ne 0) { throw "CPU fallback exited with $gpuExit" }
    Assert-Png $gpuPng
    Write-Host "Pre-L2-1B offscreen GPU stub detected; CPU smoke remains mandatory"
} elseif ($knownStub -and $gpuExit -ne 0 -and ($gpuOutput -match "BP_ERR_UNSUPPORTED" -or $gpuOutput -match "GPU offscreen render failed \(code -2\)")) {
    Write-Host "Pre-L2-1B offscreen GPU stub detected; CPU smoke remains mandatory"
} else {
    $gpuOutput
    throw "Offscreen GPU smoke did not exercise the GPU path (exit $gpuExit)"
}

$guiPng = Join-Path $outDir "gui.png"
& $exe gui --headless-render $guiPng --frames 15
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Assert-Png $guiPng
