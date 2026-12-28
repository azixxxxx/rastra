[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",

    [ValidateRange(640, 4096)]
    [int]$Width = 1920,

    [ValidateRange(420, 2160)]
    [int]$Height = 1080,

    [ValidateRange(1, 600)]
    [int]$Frames = 5,

    [switch]$SkipFxQa,

    [string]$JsonOut = ""
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not [IO.Path]::IsPathRooted($Binary)) {
    $Binary = Join-Path $repoRoot $Binary
}
$script:Binary = (Resolve-Path -LiteralPath $Binary).Path

if ([int64]$Width * [int64]$Height -gt 16777216) {
    throw "Width x Height exceeds smoke-render limit of 16777216 pixels"
}

if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
    $JsonOut = [IO.Path]::GetFullPath($JsonOut)
}

$script:PipeName = "\\.\pipe\rastra-benchmark-fx-$([Guid]::NewGuid().ToString('N'))"
$script:SpawnedPids = New-Object 'System.Collections.Generic.HashSet[int]'

function ConvertTo-NativeArgument([string]$Value) {
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

function Stop-RastraProcessTree {
    param(
        [Parameter(Mandatory = $true)]
        [Diagnostics.Process]$Process,

        [int]$WaitMs = 5000
    )

    try {
        if ($Process.HasExited) {
            return $true
        }
    } catch {
        return $true
    }

    $pidToKill = $Process.Id
    $prevEap = $ErrorActionPreference
    try {
        $ErrorActionPreference = 'Continue'
        & taskkill.exe /PID $pidToKill /T /F 2>$null | Out-Null
    } catch {
        # Fall back to Stop-Process below if taskkill is unavailable.
    } finally {
        $ErrorActionPreference = $prevEap
    }

    if (-not $Process.WaitForExit($WaitMs)) {
        try {
            if (-not $Process.HasExited) {
                Stop-Process -Id $pidToKill -Force -ErrorAction SilentlyContinue
            }
        } catch {
            # Final WaitForExit below determines whether termination succeeded.
        }
        return [bool]$Process.WaitForExit($WaitMs)
    }

    return $true
}

function Assert-NoSpawnedRastraAlive {
    $lingering = @()
    foreach ($trackedPid in @($script:SpawnedPids)) {
        $alive = Get-Process -Id $trackedPid -ErrorAction SilentlyContinue
        if ($null -ne $alive) {
            $prevEap = $ErrorActionPreference
            try {
                $ErrorActionPreference = 'Continue'
                & taskkill.exe /PID $trackedPid /T /F 2>$null | Out-Null
            } catch {
                Stop-Process -Id $trackedPid -Force -ErrorAction SilentlyContinue
            } finally {
                $ErrorActionPreference = $prevEap
            }
            Start-Sleep -Milliseconds 100
            $stillAlive = Get-Process -Id $trackedPid -ErrorAction SilentlyContinue
            if ($null -ne $stillAlive) {
                $lingering += $trackedPid
            }
        }
    }
    if ($lingering.Count -gt 0) {
        throw "Spawned rastra PID(s) still running after cleanup: $($lingering -join ', ')"
    }
}

function Invoke-RastraProcess {
    param(
        [Parameter(Mandatory = $true)]
        [string[]]$Arguments,

        [ValidateRange(1, 3600000)]
        [int]$TimeoutMs = 120000,

        [switch]$FailOnCompilerWarning
    )

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $script:Binary
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Arguments = (($Arguments | ForEach-Object {
        ConvertTo-NativeArgument $_
    }) -join ' ')

    $process = New-Object System.Diagnostics.Process
    $process.StartInfo = $psi

    if (-not $process.Start()) {
        $process.Dispose()
        throw "Failed to start $($script:Binary)"
    }

    [void]$script:SpawnedPids.Add($process.Id)
    $stopwatch = $null
    $peakWorkingSet = [int64]0
    $peakPrivate = [int64]0

    try {
        $stdoutTask = $process.StandardOutput.ReadToEndAsync()
        $stderrTask = $process.StandardError.ReadToEndAsync()
        $stopwatch = [Diagnostics.Stopwatch]::StartNew()

        while (-not $process.HasExited) {
            if ($process.WaitForExit(20)) {
                break
            }

            try {
                $process.Refresh()
                if ($process.WorkingSet64 -gt $peakWorkingSet) {
                    $peakWorkingSet = $process.WorkingSet64
                }
                if ($process.PrivateMemorySize64 -gt $peakPrivate) {
                    $peakPrivate = $process.PrivateMemorySize64
                }
            } catch {
                if ($process.HasExited) {
                    break
                }
                throw
            }

            if ($stopwatch.Elapsed.TotalMilliseconds -ge $TimeoutMs) {
                if (-not (Stop-RastraProcessTree -Process $process -WaitMs 5000)) {
                    throw "rastra PID $($process.Id) timed out after $TimeoutMs ms and did not exit"
                }
                throw "rastra timed out after $TimeoutMs ms: $($Arguments -join ' ')"
            }
        }

        $process.WaitForExit()
        $stdout = $stdoutTask.Result
        $stderr = $stderrTask.Result
        $exitCode = $process.ExitCode

        $warningMatches = [regex]::Matches(
            $stderr,
            '(?i)(\bwarning\b|\bX[0-9]{4}\b)'
        )

        return [pscustomobject]@{
            ExitCode = $exitCode
            Output = $stdout
            Error = $stderr
            ElapsedMs = [math]::Round($stopwatch.Elapsed.TotalMilliseconds, 3)
            PeakWorkingSetMiB = [math]::Round($peakWorkingSet / 1MB, 3)
            PeakPrivateMiB = [math]::Round($peakPrivate / 1MB, 3)
            WarningMatches = $warningMatches.Count
        }
    } finally {
        if ($null -ne $stopwatch) {
            $stopwatch.Stop()
        }
        try {
            if (-not $process.HasExited) {
                if (-not (Stop-RastraProcessTree -Process $process -WaitMs 5000)) {
                    Write-Warning "Failed to terminate rastra PID $($process.Id) during cleanup"
                }
            }
        } finally {
            $process.Dispose()
        }
    }
}

function Invoke-RastraChecked {
    param(
        [Parameter(Mandatory = $true)]
        [string[]]$Arguments,

        [ValidateRange(1, 3600000)]
        [int]$TimeoutMs = 120000,

        [switch]$FailOnCompilerWarning
    )

    $result = Invoke-RastraProcess `
        -Arguments $Arguments `
        -TimeoutMs $TimeoutMs `
        -FailOnCompilerWarning:$FailOnCompilerWarning

    if ($result.ExitCode -ne 0) {
        throw "rastra $($Arguments -join ' ') failed ($($result.ExitCode)): $($result.Error) $($result.Output)"
    }

    if ($FailOnCompilerWarning -and $result.WarningMatches -gt 0) {
        throw "Compiler warning detected: $($result.Error)"
    }

    return $result
}

function New-SyntheticPhoto {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,

        [Parameter(Mandatory = $true)]
        [int]$Width,

        [Parameter(Mandatory = $true)]
        [int]$Height
    )

    Add-Type -AssemblyName System.Drawing

    $bitmap = [System.Drawing.Bitmap]::new($Width, $Height)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)

    try {
        $rect = [System.Drawing.Rectangle]::new(0, 0, $Width, $Height)
        $brush = [System.Drawing.Drawing2D.LinearGradientBrush]::new(
            $rect,
            [System.Drawing.Color]::FromArgb(24, 34, 54),
            [System.Drawing.Color]::FromArgb(210, 122, 76),
            45.0
        )

        try {
            $graphics.FillRectangle($brush, $rect)
        } finally {
            $brush.Dispose()
        }

        $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias

        for ($i = 0; $i -lt 12; $i++) {
            $x = [int]($Width * ($i + 1) / 13)
            $pen = [System.Drawing.Pen]::new(
                [System.Drawing.Color]::FromArgb(90, 235, 226, 210),
                [math]::Max(1.0, $Width / 960.0)
            )

            try {
                $graphics.DrawLine($pen, $x, 0, $x, $Height - 1)
            } finally {
                $pen.Dispose()
            }
        }

        $circleSize = [int]([math]::Min($Width, $Height) * 0.42)
        $circleX = [int](($Width - $circleSize) / 2)
        $circleY = [int](($Height - $circleSize) / 2)

        $graphics.FillEllipse(
            [System.Drawing.Brushes]::AliceBlue,
            $circleX,
            $circleY,
            $circleSize,
            $circleSize
        )

        $graphics.FillRectangle(
            [System.Drawing.Brushes]::Black,
            [int]($Width * 0.08),
            [int]($Height * 0.72),
            [int]($Width * 0.84),
            [int]($Height * 0.08)
        )

        $bitmap.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
}

function Assert-PngSize {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,

        [Parameter(Mandatory = $true)]
        [int]$ExpectedWidth,

        [Parameter(Mandatory = $true)]
        [int]$ExpectedHeight
    )

    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        throw "PNG was not created: $Path"
    }

    if ((Get-Item -LiteralPath $Path).Length -le 0) {
        throw "PNG is empty: $Path"
    }

    Add-Type -AssemblyName System.Drawing
    $image = [System.Drawing.Image]::FromFile($Path)

    try {
        if ($image.Width -ne $ExpectedWidth -or $image.Height -ne $ExpectedHeight) {
            throw "PNG size mismatch for ${Path}: $($image.Width)x$($image.Height), expected ${ExpectedWidth}x${ExpectedHeight}"
        }
    } finally {
        $image.Dispose()
    }
}

function Get-Percentile {
    param(
        [double[]]$Values,
        [double]$Percentile
    )

    if ($Values.Count -eq 0) {
        throw "Cannot calculate percentile of an empty array"
    }

    $sorted = @($Values | Sort-Object)
    $index = [int][math]::Ceiling($Percentile * $sorted.Count) - 1
    $index = [math]::Max(0, [math]::Min($index, $sorted.Count - 1))
    return [math]::Round($sorted[$index], 3)
}

function Write-BenchmarkJson {
    param(
        [Parameter(Mandatory = $true)]
        [object]$Report,

        [string]$Path
    )

    if ([string]::IsNullOrWhiteSpace($Path)) {
        return
    }

    $parent = [IO.Path]::GetDirectoryName($Path)
    if (-not [string]::IsNullOrWhiteSpace($parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }

    $json = $Report | ConvertTo-Json -Depth 10
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText($Path, $json + "`n", $utf8NoBom)
}

$originalTemp = [IO.Path]::GetTempPath()
$runRoot = Join-Path $originalTemp ("rastra-fx-perf-" + [Guid]::NewGuid().ToString("N"))

$environmentNames = @(
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "HOME",
    "TEMP",
    "TMP",
    "TMPDIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "RASTRA_CATALOG_V2_DIR",
    "RASTRA_GRAPHICS_GRACE_MS",
    "RASTRA_KEEP_PREVIEW_PNG",
    "RASTRA_PERF_LOG",
    "RASTRA_KONACHAN_OPT_IN",
    "RASTRA_WALLHAVEN_API_KEY",
    "RASTRA_ALPHACODERS_API_KEY",
    "RASTRA_DEPTH_MODEL_URL",
    "RASTRA_DEPTH_MODEL_SHA256",
    "BP_FX_FORCE_WARP"
)

$originalEnvironment = @{}
foreach ($name in $environmentNames) {
    $originalEnvironment[$name] = [Environment]::GetEnvironmentVariable($name, "Process")
}

$report = $null
$failure = $null
$cleanupFailure = $null
$benchmarkRows = @()

try {
    if (-not [string]::IsNullOrWhiteSpace($JsonOut) -and
        $JsonOut.StartsWith(
            $runRoot,
            [StringComparison]::OrdinalIgnoreCase
        )) {
        throw "JsonOut must be outside the benchmark temporary directory"
    }

    New-Item -ItemType Directory -Force -Path $runRoot | Out-Null

    $isolatedAppData = Join-Path $runRoot "appdata\Roaming"
    $isolatedLocalAppData = Join-Path $runRoot "appdata\Local"
    $isolatedHome = Join-Path $runRoot "home"
    $isolatedTemp = Join-Path $runRoot "temp"

    foreach ($directory in @(
        $isolatedAppData,
        $isolatedLocalAppData,
        $isolatedHome,
        $isolatedTemp
    )) {
        New-Item -ItemType Directory -Force -Path $directory | Out-Null
    }

    $isolatedEnvironment = @{
        "APPDATA" = $isolatedAppData
        "LOCALAPPDATA" = $isolatedLocalAppData
        "USERPROFILE" = $isolatedHome
        "HOME" = $isolatedHome
        "TEMP" = $isolatedTemp
        "TMP" = $isolatedTemp
        "TMPDIR" = $isolatedTemp
        "XDG_CONFIG_HOME" = Join-Path $isolatedHome ".config"
        "XDG_CACHE_HOME" = Join-Path $isolatedHome ".cache"
        "XDG_DATA_HOME" = Join-Path $isolatedHome ".local\share"
        "RASTRA_CATALOG_V2_DIR" = "none"
        "RASTRA_GRAPHICS_GRACE_MS" = "2000"
        "RASTRA_KEEP_PREVIEW_PNG" = $null
        "RASTRA_PERF_LOG" = $null
        "RASTRA_KONACHAN_OPT_IN" = "0"
        "RASTRA_WALLHAVEN_API_KEY" = $null
        "RASTRA_ALPHACODERS_API_KEY" = $null
        "RASTRA_DEPTH_MODEL_URL" = $null
        "RASTRA_DEPTH_MODEL_SHA256" = $null
        "BP_FX_FORCE_WARP" = "0"
    }

    foreach ($name in $isolatedEnvironment.Keys) {
        [Environment]::SetEnvironmentVariable(
            $name,
            $isolatedEnvironment[$name],
            "Process"
        )
    }

    $versionResult = Invoke-RastraChecked -Arguments @("--version") -TimeoutMs 30000
    $versionText = ($versionResult.Output | Out-String).Trim()

    if ($versionText -notmatch '^rastra\s+([0-9]+\.[0-9]+\.[0-9]+)') {
        throw "Unable to parse rastra version: $versionText"
    }
    $version = $Matches[1]

    $qaPhoto = Join-Path $runRoot "qa-photo-640x360.png"
    New-SyntheticPhoto -Path $qaPhoto -Width 640 -Height 360

    $benchmarkPhoto = Join-Path $runRoot "benchmark-photo-${Width}x${Height}.png"
    New-SyntheticPhoto -Path $benchmarkPhoto -Width $Width -Height $Height

    $fxQaReport = $null

    if (-not $SkipFxQa) {
        $qaOutputDirectory = Join-Path $runRoot "fx-qa"
        New-Item -ItemType Directory -Force -Path $qaOutputDirectory | Out-Null

        $qaRun = Invoke-RastraChecked -Arguments @(
            "fx-qa",
            "--all",
            "--photo", $qaPhoto,
            "--out-dir", $qaOutputDirectory,
            "--json"
        ) -TimeoutMs 1800000 -FailOnCompilerWarning

        $qaJson = ($qaRun.Output | Out-String).Trim() | ConvertFrom-Json

        if ($qaJson.status -ne "PASS") {
            throw "fx-qa did not return PASS: $($qaRun.Output)"
        }

        if ([int]$qaJson.total -ne 98) {
            throw "fx-qa expected 98 active effects (29 legacy + 69 modular), got $($qaJson.total)"
        }

        $qaResults = @($qaJson.results)
        if ($qaResults.Count -ne 98) {
            throw "fx-qa expected 98 result rows, got $($qaResults.Count)"
        }

        $nanTotal = [int64]0
        $staticMaeTotal = [double]0.0

        foreach ($item in $qaResults) {
            $nanTotal += [int64]$item.nan_count

            if ([int64]$item.nan_count -ne 0) {
                throw "fx-qa NaN/Inf pixels for $($item.slug): $($item.nan_count)"
            }

            if ($item.static_invariant -eq $true) {
                $staticMaeTotal += [double]$item.mae_static
                if ([double]$item.mae_static -ne 0.0) {
                    throw "fx-qa static invariance failed for $($item.slug): $($item.mae_static)"
                }
            }
        }

        $qaPngCount = @(
            Get-ChildItem -LiteralPath $qaOutputDirectory -Filter "*.png" -File
        ).Count

        if ($qaPngCount -ne 392) {
            throw "fx-qa expected 392 PNGs (98 modes x 4 renders), got $qaPngCount"
        }

        $fxQaReport = [pscustomobject]@{
            Status = "PASS"
            Total = 98
            LegacyCount = [int]$qaJson.legacy_count
            ModularCount = [int]$qaJson.modular_count
            NanPixels = $nanTotal
            StaticMaeTotal = $staticMaeTotal
            MaxMslBytes = ($qaResults | Measure-Object -Property msl_bytes -Maximum).Maximum
            MaxHlslBytes = ($qaResults | Measure-Object -Property hlsl_bytes -Maximum).Maximum
            CompilerWarningMatches = $qaRun.WarningMatches
            PngCount = $qaPngCount
            ElapsedMs = $qaRun.ElapsedMs
            PeakWorkingSetMiB = $qaRun.PeakWorkingSetMiB
            PeakPrivateMiB = $qaRun.PeakPrivateMiB
            Results = $qaResults
            Note = "Windows path uses naga HLSL plus D3DCompile /O1 (98/98 active FX)."
        }
    }

    $cases = @(
        [pscustomobject]@{
            Name = "aurora_shader_clean"
            Target = "aurora"
            Fx = ""
        },
        [pscustomobject]@{
            Name = "aurora_shader_animated_ascii"
            Target = "aurora"
            Fx = "animated_ascii"
        },
        [pscustomobject]@{
            Name = "aurora_shader_flow_field"
            Target = "aurora"
            Fx = "flow_field"
        },
        [pscustomobject]@{
            Name = "photo_animated_ascii"
            Target = $benchmarkPhoto
            Fx = "animated_ascii"
        },
        [pscustomobject]@{
            Name = "photo_flow_field"
            Target = $benchmarkPhoto
            Fx = "flow_field"
        }
    )

    foreach ($case in $cases) {
        $timings = New-Object System.Collections.Generic.List[double]
        $peakWorkingSet = [double]0.0
        $peakPrivate = [double]0.0

        for ($run = 1; $run -le $Frames; $run++) {
            $outputPath = Join-Path $runRoot ("$($case.Name)-$run.png")
            $arguments = @(
                "smoke-render",
                $case.Target,
                $outputPath,
                "--width", [string]$Width,
                "--height", [string]$Height,
                "--time", "2.0"
            )

            if (-not [string]::IsNullOrWhiteSpace($case.Fx)) {
                $arguments += @("--fx", $case.Fx)
            }

            $result = Invoke-RastraChecked `
                -Arguments $arguments `
                -TimeoutMs 180000 `
                -FailOnCompilerWarning

            Assert-PngSize `
                -Path $outputPath `
                -ExpectedWidth $Width `
                -ExpectedHeight $Height

            $timings.Add([double]$result.ElapsedMs)

            if ($result.PeakWorkingSetMiB -gt $peakWorkingSet) {
                $peakWorkingSet = $result.PeakWorkingSetMiB
            }

            if ($result.PeakPrivateMiB -gt $peakPrivate) {
                $peakPrivate = $result.PeakPrivateMiB
            }
        }

        $timingArray = $timings.ToArray()
        $totalMs = ($timingArray | Measure-Object -Sum).Sum

        $benchmarkRows += [pscustomobject]@{
            Case = $case.Name
            Target = $case.Target
            Fx = $case.Fx
            Runs = $Frames
            LayoutFrames = $null
            Width = $Width
            Height = $Height
            TotalMs = [math]::Round($totalMs, 3)
            MeanMs = [math]::Round($totalMs / $Frames, 3)
            MedianMs = Get-Percentile -Values $timingArray -Percentile 0.50
            P95Ms = Get-Percentile -Values $timingArray -Percentile 0.95
            PeakWorkingSetMiB = $peakWorkingSet
            PeakPrivateMiB = $peakPrivate
        }
    }

    $guiOutput = Join-Path $runRoot "gui-studio.png"

    $guiRun = Invoke-RastraChecked -Arguments @(
        "gui",
        "--headless-render", $guiOutput,
        "--frames", [string]$Frames,
        "--view", "studio",
        "--theme", "twilight_slate",
        "--width", [string]$Width,
        "--height", [string]$Height,
        "--scale", "1",
        "--socket", $script:PipeName
    ) -TimeoutMs 900000 -FailOnCompilerWarning

    Assert-PngSize `
        -Path $guiOutput `
        -ExpectedWidth $Width `
        -ExpectedHeight $Height

    $guiRow = [pscustomobject]@{
        Case = "gui_headless_studio"
        Target = "studio"
        Fx = ""
        Runs = 1
        LayoutFrames = $Frames
        GpuPngCount = 1
        Width = $Width
        Height = $Height
        TotalMs = $guiRun.ElapsedMs
        MeanMs = [math]::Round($guiRun.ElapsedMs / $Frames, 3)
        MedianMs = $guiRun.ElapsedMs
        P95Ms = $guiRun.ElapsedMs
        PeakWorkingSetMiB = $guiRun.PeakWorkingSetMiB
        PeakPrivateMiB = $guiRun.PeakPrivateMiB
        Note = "MeanMs is process wall time divided by layout frames; only one GPU PNG is rendered."
    }

    $benchmarkRows += $guiRow

    $report = [pscustomobject]@{
        Benchmark = "windows-fx-perf"
        Version = $version
        Binary = $script:Binary
        BinarySha256 = (Get-FileHash -LiteralPath $script:Binary -Algorithm SHA256).Hash.ToLowerInvariant()
        Utc = [DateTime]::UtcNow.ToString("o")
        Width = $Width
        Height = $Height
        Frames = $Frames
        SkipFxQa = [bool]$SkipFxQa
        FxQa = $fxQaReport
        Benchmarks = @($benchmarkRows)
        Notes = @(
            "smoke-render has no --frames flag; each timing is one process invocation.",
            "Image smoke-render output dimensions come from the source image.",
            "gui --frames steps layout/motion and renders one final PNG.",
            "Windows fx-qa uses naga HLSL plus D3DCompile /O1.",
            "Timings include process startup, shader compilation, GPU work, readback and PNG encoding."
        )
    }
} catch {
    $failure = $_
} finally {
    try {
        Assert-NoSpawnedRastraAlive
    } catch {
        $cleanupFailure = $_
    }

    if ([IO.Directory]::Exists($runRoot)) {
        try {
            [IO.Directory]::Delete($runRoot, $true)
        } catch {
            if ($null -eq $cleanupFailure) {
                $cleanupFailure = $_
            } else {
                Write-Host "Temporary directory cleanup also failed: $($_.Exception.Message)"
            }
        }
    }

    foreach ($name in $environmentNames) {
        [Environment]::SetEnvironmentVariable(
            $name,
            $originalEnvironment[$name],
            "Process"
        )
    }
}

if ($null -ne $failure) {
    Write-Host "FAIL: $($failure.Exception.Message)"
    exit 1
}

if ($null -ne $cleanupFailure) {
    Write-Host "FAIL cleanup: $($cleanupFailure.Exception.Message)"
    exit 1
}

if ($null -ne $report.FxQa) {
    $report.FxQa | Select-Object `
        Status, Total, NanPixels, StaticMaeTotal, MaxMslBytes, MaxHlslBytes, `
        CompilerWarningMatches, PngCount, ElapsedMs, PeakWorkingSetMiB, PeakPrivateMiB |
        Format-List | Out-String -Width 240 | Write-Host
} else {
    Write-Host "fx-qa: SKIPPED"
}

$report.Benchmarks |
    Format-Table `
        Case, Runs, LayoutFrames, Width, Height, MeanMs, MedianMs, P95Ms, `
        PeakWorkingSetMiB, PeakPrivateMiB -AutoSize |
    Out-String -Width 300 | Write-Host

Write-BenchmarkJson -Report $report -Path $JsonOut

Write-Host "PASS: windows-fx-perf completed."
exit 0
