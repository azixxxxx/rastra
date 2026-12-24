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

$cpuPng = Join-Path $outDir "aurora-cpu.png"
& $exe smoke-render aurora $cpuPng --width 320 --height 180 --time 2.0 --cpu
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Assert-Png $cpuPng

$gpuPng = Join-Path $outDir "aurora-warp.png"
$gpuOutput = & $exe smoke-render aurora $gpuPng --width 320 --height 180 --time 2.0 2>&1
$gpuExit = $LASTEXITCODE
if ($gpuExit -eq 0) {
    Assert-Png $gpuPng
    Write-Host "D3D11 offscreen WARP path passed"
} else {
    $stub = $false
    foreach ($file in Get-ChildItem -Path (Join-Path $PSScriptRoot "..\host\native\windows") -Filter *.c) {
        $text = Get-Content -LiteralPath $file.FullName -Raw
        $body = [regex]::Match($text, 'bp_host_render_shader_png\s*\([\s\S]*?\n\}').Value
        if ($body -and $body.Contains("return BP_ERR_UNSUPPORTED;")) { $stub = $true }
    }
    if (!$stub -or !($gpuOutput -match "BP_ERR_UNSUPPORTED")) {
        $gpuOutput
        throw "Offscreen GPU smoke failed with exit $gpuExit and no known pre-L2-1B stub"
    }
    Write-Host "Pre-L2-1B offscreen GPU stub detected; CPU smoke remains mandatory"
}

$guiPng = Join-Path $outDir "gui.png"
& $exe gui --headless-render $guiPng --frames 15
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Assert-Png $guiPng
