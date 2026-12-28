[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",
    [ValidateRange(0, 1000)]
    [int]$SoakCycles = 0,
    [string]$ImagePath = "",
    [string]$JsonOut = "",

    [switch]$Strict,

    [ValidateRange(0.1, 1024.0)]
    [double]$MaxStaticWorkingSetMiB = 2.0,

    [ValidateRange(1.0, 4096.0)]
    [double]$MaxStaticPrivateMiB = 32.0,

    [ValidateRange(1, 1000)]
    [int]$MaxModules = 45,

    [ValidateRange(0.1, 1000.0)]
    [double]$MaxWarmSwitchMs = 35.0,

    [ValidateRange(0, 1000)]
    [int]$MaxHandleGrowth = 2,

    [ValidateRange(0.0, 1024.0)]
    [double]$MaxSoakPrivateGrowthMiB = 4.0,

    [ValidateRange(0.0, 1024.0)]
    [double]$MaxSoakWsPrivateGrowthMiB = 2.0
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not [IO.Path]::IsPathRooted($Binary)) {
    $Binary = Join-Path $repoRoot $Binary
}
$script:Binary = (Resolve-Path -LiteralPath $Binary).Path

if (-not [string]::IsNullOrWhiteSpace($ImagePath)) {
    $script:ImagePath = (Resolve-Path -LiteralPath $ImagePath).Path
} else {
    $script:ImagePath = ""
}

if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
    $JsonOut = [IO.Path]::GetFullPath($JsonOut)
}

$script:PipeName = "\\.\pipe\rastra-benchmark-memory-$([Guid]::NewGuid().ToString('N'))"
$script:DaemonPid = 0
$script:DaemonProcess = $null
$script:DaemonStdoutTask = $null
$script:DaemonStderrTask = $null
$script:DaemonDurationSec = [Math]::Max(90, 45 + ($SoakCycles * 35))
$script:Gates = @()
$script:SpawnedPids = New-Object 'System.Collections.Generic.HashSet[int]'

# Source-verified delay-loaded GPU/media/UI DLLs plus common vendor UMD names.
$script:ForbiddenModules = @(
    "d3d11.dll",
    "dxgi.dll",
    "dcomp.dll",
    "mfplat.dll",
    "mf.dll",
    "mfreadwrite.dll",
    "evr.dll",
    "dwrite.dll",
    "d3dcompiler_47.dll",
    "igc64.dll",
    "nvwgf2umx.dll",
    "aticfx64.dll",
    "amdxc64.dll"
)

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

function Get-RastraStatus {
    $result = Invoke-RastraChecked -Arguments @(
        "status",
        "--socket", $script:PipeName
    ) -TimeoutMs 30000

    $status = ($result.Output | Out-String).Trim() | ConvertFrom-Json

    if ([int64]$status.pid -ne [int64]$script:DaemonPid) {
        throw "IPC PID mismatch: expected $($script:DaemonPid), got $($status.pid)"
    }

    return $status
}

function Wait-RastraState {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Renderer,

        [string]$Target = "",
        [int]$TimeoutSec = 15
    )

    $deadline = [DateTime]::UtcNow.AddSeconds($TimeoutSec)
    $lastError = ""

    while ([DateTime]::UtcNow -lt $deadline) {
        try {
            $status = Get-RastraStatus

            if ($status.renderer -ne $Renderer) {
                $lastError = "renderer=$($status.renderer), expected=$Renderer"
            } elseif (-not [string]::IsNullOrWhiteSpace($Target)) {
                $actualTarget = (([string]$status.target) -replace '^\\\\\?\\', '')
                $expectedTarget = (([string]$Target) -replace '^\\\\\?\\', '')

                if (-not [string]::Equals(
                    $actualTarget,
                    $expectedTarget,
                    [StringComparison]::OrdinalIgnoreCase
                )) {
                    $lastError = "target=$actualTarget, expected=$expectedTarget"
                } else {
                    return $status
                }
            } else {
                return $status
            }
        } catch {
            $lastError = $_.Exception.Message
        }

        Start-Sleep -Milliseconds 100
    }

    throw "Daemon did not reach renderer '$Renderer' within ${TimeoutSec}s: $lastError"
}

function Get-RastraMetrics {
    $result = Invoke-RastraChecked -Arguments @(
        "metrics",
        "--socket", $script:PipeName
    ) -TimeoutMs 30000

    return ($result.Output | Out-String).Trim() | ConvertFrom-Json
}

function Get-GuiResourceCount([int]$Flags) {
    if (-not ("RastraBenchmark.NativeMethods" -as [type])) {
        Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

namespace RastraBenchmark {
    public static class NativeMethods {
        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
    }
}
"@
    }

    $proc = [Diagnostics.Process]::GetProcessById($script:DaemonPid)
    try {
        return [int][RastraBenchmark.NativeMethods]::GetGuiResources($proc.Handle, [uint32]$Flags)
    } finally {
        $proc.Dispose()
    }
}

function Get-MemorySample([string]$Label) {
    $process = Get-Process -Id $script:DaemonPid -ErrorAction Stop
    try {
        $process.Refresh()

        $cimRows = @(Get-CimInstance `
            -ClassName "Win32_PerfFormattedData_PerfProc_Process" `
            -Filter "IDProcess=$($script:DaemonPid)" `
            -ErrorAction Stop)

        if ($cimRows.Count -ne 1) {
            throw "Expected one PerfProc row for PID $($script:DaemonPid), got $($cimRows.Count)"
        }

        $moduleNames = @(
            $process.Modules | ForEach-Object {
                [IO.Path]::GetFileName($_.FileName).ToLowerInvariant()
            }
        )

        $forbidden = @(
            $moduleNames | Where-Object {
                $script:ForbiddenModules -contains $_
            } | Sort-Object -Unique
        )

        return [pscustomobject]@{
            Label = $Label
            Utc = [DateTime]::UtcNow.ToString("o")
            CommitMiB = [math]::Round($process.PrivateMemorySize64 / 1MB, 3)
            WsPrivateMiB = [math]::Round([double]$cimRows[0].WorkingSetPrivate / 1MB, 3)
            WorkingSetMiB = [math]::Round($process.WorkingSet64 / 1MB, 3)
            PeakWorkingSetMiB = [math]::Round($process.PeakWorkingSet64 / 1MB, 3)
            Modules = $moduleNames.Count
            ForbiddenCount = $forbidden.Count
            Forbidden = [string]::Join(",", @($forbidden))
            GdiHandles = (Get-GuiResourceCount -Flags 0)
            UserHandles = (Get-GuiResourceCount -Flags 1)
        }
    } finally {
        $process.Dispose()
    }
}

function Add-Gate([string]$Name, [bool]$Passed, [string]$Detail) {
    $script:Gates += [pscustomobject]@{
        Name = $Name
        Passed = $Passed
        Detail = $Detail
    }
}

function New-SyntheticPhoto {
    param(
        [Parameter(Mandatory = $true)]
        [string]$Path,

        [int]$Width = 1920,
        [int]$Height = 1080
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

function Start-TestDaemon {
    $arguments = @(
        "daemon",
        "--foreground",
        "--no-restore",
        "--socket", $script:PipeName,
        "--duration", [string]$script:DaemonDurationSec
    )

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $script:Binary
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Arguments = (($arguments | ForEach-Object {
        ConvertTo-NativeArgument $_
    }) -join ' ')

    $process = New-Object System.Diagnostics.Process
    $process.StartInfo = $psi

    if (-not $process.Start()) {
        $process.Dispose()
        throw "Failed to start benchmark daemon"
    }

    [void]$script:SpawnedPids.Add($process.Id)
    $script:DaemonProcess = $process
    $script:DaemonPid = $process.Id
    $script:DaemonStdoutTask = $process.StandardOutput.ReadToEndAsync()
    $script:DaemonStderrTask = $process.StandardError.ReadToEndAsync()
}

function Stop-SpawnedDaemon {
    if ($null -eq $script:DaemonProcess) {
        return
    }

    $process = $script:DaemonProcess
    $process.Refresh()

    if ($process.HasExited) {
        return
    }

    $cleanStopError = ""

    try {
        $status = Get-RastraStatus
        if ([int64]$status.pid -ne [int64]$process.Id) {
            throw "Refusing clean stop: status PID does not match spawned PID"
        }

        Invoke-RastraChecked -Arguments @(
            "stop",
            "--socket", $script:PipeName
        ) -TimeoutMs 10000 | Out-Null
    } catch {
        $cleanStopError = $_.Exception.Message
    }

    if (-not $process.WaitForExit(5000)) {
        if (-not [string]::IsNullOrWhiteSpace($cleanStopError)) {
            Write-Host "Clean stop failed: $cleanStopError"
        }

        if (-not $process.HasExited) {
            if (-not (Stop-RastraProcessTree -Process $process -WaitMs 5000)) {
                throw "Benchmark daemon PID $($process.Id) did not exit after forced termination"
            }
        }
    }

    if (-not $process.HasExited) {
        throw "Benchmark daemon PID $($process.Id) did not exit"
    }

    if ($process.ExitCode -ne 0) {
        throw "Benchmark daemon exited with code $($process.ExitCode)"
    }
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
$runRoot = Join-Path $originalTemp ("rastra-memory-" + [Guid]::NewGuid().ToString("N"))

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
$samples = @()
$soakRows = @()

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

    $monitorResult = Invoke-RastraChecked -Arguments @("monitors") -TimeoutMs 30000
    $monitorText = $monitorResult.Output | Out-String
    $displayMatch = [regex]::Match($monitorText, '(?m)\bid=([^\r\n]+?)\s*$')

    if (-not $displayMatch.Success) {
        throw "No display ID found in rastra monitors output: $monitorText"
    }

    $displayId = $displayMatch.Groups[1].Value.Trim()

    $configDirectory = Join-Path $isolatedAppData "Rastra"
    New-Item -ItemType Directory -Force -Path $configDirectory | Out-Null

    $seedConfig = @{
        active_id = ""
        monitor_index = -1
        display_id = $displayId
        pause_on_fullscreen = $false
        pause_on_battery = $false
    }

    $seedJson = $seedConfig | ConvertTo-Json -Depth 4
    $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText(
        (Join-Path $configDirectory "config.json"),
        $seedJson + "`n",
        $utf8NoBom
    )

    if ([string]::IsNullOrWhiteSpace($script:ImagePath)) {
        $script:ImagePath = Join-Path $runRoot "synthetic-1920x1080.png"
        New-SyntheticPhoto -Path $script:ImagePath -Width 1920 -Height 1080
    }

    if (-not (Test-Path -LiteralPath $script:ImagePath -PathType Leaf)) {
        throw "ImagePath is not a file: $($script:ImagePath)"
    }

    Start-TestDaemon
    $null = Wait-RastraState -Renderer "idle" -TimeoutSec 20

    $baseline = Get-MemorySample -Label "BASELINE_IDLE"
    $samples += $baseline

    Invoke-RastraChecked -Arguments @(
        "apply",
        $script:ImagePath,
        "--socket", $script:PipeName
    ) -TimeoutMs 60000 -FailOnCompilerWarning | Out-Null

    $null = Wait-RastraState `
        -Renderer "image" `
        -Target $script:ImagePath `
        -TimeoutSec 30

    Start-Sleep -Seconds 3
    $initialStatic = Get-MemorySample -Label "INITIAL_STATIC_DIB"
    $samples += $initialStatic

    # Warm the shader path, then return to DIB inside the 2 s graphics grace window.
    Invoke-RastraChecked -Arguments @(
        "apply",
        "aurora",
        "--socket", $script:PipeName
    ) -TimeoutMs 60000 -FailOnCompilerWarning | Out-Null

    $null = Wait-RastraState -Renderer "shader" -TimeoutSec 30
    Start-Sleep -Milliseconds 750

    Invoke-RastraChecked -Arguments @(
        "apply",
        $script:ImagePath,
        "--socket", $script:PipeName
    ) -TimeoutMs 60000 -FailOnCompilerWarning | Out-Null

    $null = Wait-RastraState `
        -Renderer "image" `
        -Target $script:ImagePath `
        -TimeoutSec 30

    Start-Sleep -Milliseconds 250

    $warmApply = Invoke-RastraChecked -Arguments @(
        "apply",
        "aurora",
        "--socket", $script:PipeName
    ) -TimeoutMs 60000 -FailOnCompilerWarning

    $null = Wait-RastraState -Renderer "shader" -TimeoutSec 30
    $warmMetrics = Get-RastraMetrics

    # Return to STATIC_DIB and wait past the 2 s grace window to confirm GPU teardown.
    Invoke-RastraChecked -Arguments @(
        "apply",
        $script:ImagePath,
        "--socket", $script:PipeName
    ) -TimeoutMs 60000 -FailOnCompilerWarning | Out-Null

    $null = Wait-RastraState `
        -Renderer "image" `
        -Target $script:ImagePath `
        -TimeoutSec 30

    Start-Sleep -Seconds 3
    $returnedStatic = Get-MemorySample -Label "RETURNED_STATIC_DIB"
    $samples += $returnedStatic

    $soakStart = $null
    $soakEnd = $null

    if ($SoakCycles -gt 0) {
        $soakStart = Get-MemorySample -Label "SOAK_BEFORE"
        $samples += $soakStart

        for ($cycle = 1; $cycle -le $SoakCycles; $cycle++) {
            for ($pair = 1; $pair -le 6; $pair++) {
                Invoke-RastraChecked -Arguments @(
                    "apply",
                    "aurora",
                    "--socket", $script:PipeName
                ) -TimeoutMs 60000 -FailOnCompilerWarning | Out-Null

                $null = Wait-RastraState -Renderer "shader" -TimeoutSec 30
                Start-Sleep -Milliseconds 750

                Invoke-RastraChecked -Arguments @(
                    "apply",
                    $script:ImagePath,
                    "--socket", $script:PipeName
                ) -TimeoutMs 60000 -FailOnCompilerWarning | Out-Null

                $null = Wait-RastraState `
                    -Renderer "image" `
                    -Target $script:ImagePath `
                    -TimeoutSec 30

                Start-Sleep -Milliseconds 750
            }

            Start-Sleep -Seconds 3
            $sample = Get-MemorySample -Label "SOAK_CYCLE_$cycle"
            $samples += $sample

            $soakRows += [pscustomobject]@{
                Cycle = $cycle
                Switches = 12
                CommitMiB = $sample.CommitMiB
                WsPrivateMiB = $sample.WsPrivateMiB
                WorkingSetMiB = $sample.WorkingSetMiB
                Modules = $sample.Modules
                GdiHandles = $sample.GdiHandles
                UserHandles = $sample.UserHandles
                ForbiddenCount = $sample.ForbiddenCount
            }
        }

        $soakEnd = Get-MemorySample -Label "SOAK_AFTER"
        $samples += $soakEnd
    }

    if ($script:DaemonProcess.HasExited) {
        throw "Benchmark daemon exited before measurements completed"
    }

    Add-Gate `
        -Name "BASELINE_NO_FORBIDDEN_DLL" `
        -Passed ($baseline.ForbiddenCount -eq 0) `
        -Detail "forbidden=$($baseline.Forbidden)"

    Add-Gate `
        -Name "INITIAL_STATIC_NO_FORBIDDEN_DLL" `
        -Passed ($initialStatic.ForbiddenCount -eq 0) `
        -Detail "forbidden=$($initialStatic.Forbidden)"

    Add-Gate `
        -Name "INITIAL_STATIC_WORKING_SET_LE_$($MaxStaticWorkingSetMiB)_MIB" `
        -Passed ($initialStatic.WorkingSetMiB -le $MaxStaticWorkingSetMiB) `
        -Detail "actual=$($initialStatic.WorkingSetMiB) MiB (WSPriv=$($initialStatic.WsPrivateMiB) MiB)"

    Add-Gate `
        -Name "INITIAL_STATIC_PRIVATE_LE_$($MaxStaticPrivateMiB)_MIB" `
        -Passed ($initialStatic.CommitMiB -le $MaxStaticPrivateMiB) `
        -Detail "actual=$($initialStatic.CommitMiB) MiB"

    Add-Gate `
        -Name "INITIAL_STATIC_MODULES_LE_$MaxModules" `
        -Passed ($initialStatic.Modules -le $MaxModules) `
        -Detail "actual=$($initialStatic.Modules)"

    Add-Gate `
        -Name "RETURNED_STATIC_NO_FORBIDDEN_DLL" `
        -Passed ($returnedStatic.ForbiddenCount -eq 0) `
        -Detail "forbidden=$($returnedStatic.Forbidden)"

    Add-Gate `
        -Name "RETURNED_STATIC_WORKING_SET_LE_$($MaxStaticWorkingSetMiB)_MIB" `
        -Passed ($returnedStatic.WorkingSetMiB -le $MaxStaticWorkingSetMiB) `
        -Detail "actual=$($returnedStatic.WorkingSetMiB) MiB (WSPriv=$($returnedStatic.WsPrivateMiB) MiB)"

    Add-Gate `
        -Name "RETURNED_STATIC_PRIVATE_LE_$($MaxStaticPrivateMiB)_MIB" `
        -Passed ($returnedStatic.CommitMiB -le $MaxStaticPrivateMiB) `
        -Detail "actual=$($returnedStatic.CommitMiB) MiB"

    Add-Gate `
        -Name "WARM_NATIVE_SWITCH_LT_$($MaxWarmSwitchMs)_MS" `
        -Passed ([double]$warmMetrics.last_switch_ms -lt $MaxWarmSwitchMs) `
        -Detail "native=$($warmMetrics.last_switch_ms) ms; cli=$($warmApply.ElapsedMs) ms"

    if ($SoakCycles -gt 0) {
        $gdiGrowth = $soakEnd.GdiHandles - $soakStart.GdiHandles
        $userGrowth = $soakEnd.UserHandles - $soakStart.UserHandles
        $privateGrowth = $soakEnd.CommitMiB - $soakStart.CommitMiB
        $wsPrivateGrowth = $soakEnd.WsPrivateMiB - $soakStart.WsPrivateMiB

        Add-Gate `
            -Name "SOAK_GDI_GROWTH_LE_$MaxHandleGrowth" `
            -Passed ($gdiGrowth -le $MaxHandleGrowth) `
            -Detail "growth=$gdiGrowth ($($soakStart.GdiHandles)->$($soakEnd.GdiHandles))"

        Add-Gate `
            -Name "SOAK_USER_GROWTH_LE_$MaxHandleGrowth" `
            -Passed ($userGrowth -le $MaxHandleGrowth) `
            -Detail "growth=$userGrowth ($($soakStart.UserHandles)->$($soakEnd.UserHandles))"

        Add-Gate `
            -Name "SOAK_PRIVATE_GROWTH_LE_$($MaxSoakPrivateGrowthMiB)_MIB" `
            -Passed ($privateGrowth -le $MaxSoakPrivateGrowthMiB) `
            -Detail "growth=$privateGrowth MiB"

        Add-Gate `
            -Name "SOAK_WS_PRIVATE_GROWTH_LE_$($MaxSoakWsPrivateGrowthMiB)_MIB" `
            -Passed ($wsPrivateGrowth -le $MaxSoakWsPrivateGrowthMiB) `
            -Detail "growth=$wsPrivateGrowth MiB"

        Add-Gate `
            -Name "SOAK_NO_FORBIDDEN_DLL" `
            -Passed ($soakEnd.ForbiddenCount -eq 0) `
            -Detail "forbidden=$($soakEnd.Forbidden)"
    }

    $strictFailures = @($script:Gates | Where-Object { -not $_.Passed })
    $strictPassed = ($strictFailures.Count -eq 0)

    $report = [pscustomobject]@{
        Benchmark = "windows-memory"
        Version = $version
        Binary = $script:Binary
        BinarySha256 = (Get-FileHash -LiteralPath $script:Binary -Algorithm SHA256).Hash.ToLowerInvariant()
        Utc = [DateTime]::UtcNow.ToString("o")
        Pipe = $script:PipeName
        DisplayId = $displayId
        ImagePath = $script:ImagePath
        SoakCycles = $SoakCycles
        SoakSwitches = ($SoakCycles * 12)
        DaemonDurationSec = $script:DaemonDurationSec
        WarmCliMs = $warmApply.ElapsedMs
        WarmNativeSwitchMs = [int]$warmMetrics.last_switch_ms
        Samples = @($samples)
        Soak = @($soakRows)
        Gates = @($script:Gates)
        Strict = [bool]$Strict
        StrictPassed = $strictPassed
        Notes = @(
            "CommitMiB uses Process.PrivateMemorySize64.",
            "WsPrivateMiB uses Win32_PerfFormattedData_PerfProc_Process.WorkingSetPrivate.",
            "WarmNativeSwitchMs comes from IPC metrics.last_switch_ms.",
            "WarmCliMs includes CLI startup, naga compilation and IPC.",
            "Forbidden DLL list includes source-verified delay-loaded DLLs and common vendor UMD names.",
            "Soak cycle equals 12 switches: 6 aurora/static pairs."
        )
    }
} catch {
    $failure = $_
} finally {
    if ($null -ne $script:DaemonProcess) {
        try {
            Stop-SpawnedDaemon
        } catch {
            $cleanupFailure = $_
        } finally {
            $script:DaemonProcess.Dispose()
        }
    }

    try {
        Assert-NoSpawnedRastraAlive
    } catch {
        if ($null -eq $cleanupFailure) {
            $cleanupFailure = $_
        } else {
            Write-Host "Process cleanup verification also failed: $($_.Exception.Message)"
        }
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

$report.Samples | Format-Table -AutoSize | Out-String -Width 260 | Write-Host

if ($report.Soak.Count -gt 0) {
    $report.Soak | Format-Table -AutoSize | Out-String -Width 260 | Write-Host
}

$report.Gates | Format-Table Name, Passed, Detail -AutoSize |
    Out-String -Width 260 | Write-Host

Write-BenchmarkJson -Report $report -Path $JsonOut

if ($Strict -and -not $report.StrictPassed) {
    Write-Host "STRICT FAIL: one or more regression gates failed."
    exit 1
}

Write-Host "PASS: windows-memory completed."
exit 0
