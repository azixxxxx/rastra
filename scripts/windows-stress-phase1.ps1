[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",

    [ValidateRange(0.5, 240.0)]
    [double]$DurationMinutes = 30.0,

    [ValidateRange(5, 300)]
    [int]$SampleIntervalSec = 30,

    [ValidateRange(5000, 60000)]
    [int]$ClientTimeoutMs = 20000,

    [string]$JsonOut = "",
    [string]$CsvOut = "",
    [switch]$KeepTemp
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
[Threading.Thread]::CurrentThread.CurrentCulture = [Globalization.CultureInfo]::InvariantCulture
[Threading.Thread]::CurrentThread.CurrentUICulture = [Globalization.CultureInfo]::InvariantCulture

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
if (-not [IO.Path]::IsPathRooted($Binary)) {
    $Binary = Join-Path $repoRoot $Binary
}
$script:Binary = (Resolve-Path -LiteralPath $Binary).Path

if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
    $JsonOut = [IO.Path]::GetFullPath($JsonOut)
}
if (-not [string]::IsNullOrWhiteSpace($CsvOut)) {
    $CsvOut = [IO.Path]::GetFullPath($CsvOut)
}

$script:TargetDurationSec = [double]($DurationMinutes * 60.0)
$script:DaemonDurationSec = if ($DurationMinutes -ge 30.0) {
    [Math]::Max(2400, [int][Math]::Ceiling($script:TargetDurationSec) + 600)
} else {
    [Math]::Max(240, [int][Math]::Ceiling($script:TargetDurationSec) + 120)
}

$runTag = "$([Diagnostics.Process]::GetCurrentProcess().Id)-$([Guid]::NewGuid().ToString('N').Substring(0, 8))"
$script:PipeShort = "rastra-stress-p1-$runTag"
$script:PipeFull = "\\.\pipe\$($script:PipeShort)"
$script:TempRoot = Join-Path ([IO.Path]::GetTempPath()) "rastra-stress-p1-$runTag"
$script:IsolatedAppData = Join-Path $script:TempRoot "appdata"
$script:IsolatedLocalAppData = Join-Path $script:TempRoot "localappdata"
$script:FixturesDir = Join-Path $script:TempRoot "fixtures"
$script:ConfigPath = Join-Path $script:IsolatedAppData "Rastra\config.json"

# Track ALL pre-existing rastra.exe processes (production AND any parallel worktree tests) so we NEVER touch them.
$script:PreExistingProd = @{}
$script:ForbiddenPids = @{}
$script:ActiveTrackedPids = @{}
$script:DaemonProcess = $null
$script:DaemonPid = 0
$script:DaemonStdoutTask = $null
$script:DaemonStderrTask = $null

$script:Samples = New-Object 'System.Collections.Generic.List[object]'
$script:SettledStaticChecks = New-Object 'System.Collections.Generic.List[object]'
$script:Failures = New-Object 'System.Collections.Generic.List[string]'

$script:SwitchesOk = [int64]0
$script:SwitchesErr = [int64]0
$script:FxSweepSwitches = [int64]0
$script:ParamV2Updates = [int64]0
$script:PingPongTransitions = [int64]0
$script:TransitionComboSwitches = [int64]0
$script:BurstCount = [int64]0
$script:BurstSwitches = [int64]0
$script:CyclesCompleted = [int64]0
$script:LastUptimeMs = [int64]-1
$script:UptimeMonotonicViolations = [int64]0
$script:MinFramesSeen = [int64]-1
$script:MaxFramesSeen = [int64]0
$script:CurrentModeBucket = "init"
$script:OrphanConfigTmpCount = 0

$script:CoveredFx = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:FxHitCounts = @{}
$script:TransitionKindsCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:ScaleModesCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:FpsValuesCovered = New-Object 'System.Collections.Generic.HashSet[int]'
$script:RenderScalesCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

# Canonical 98 active FX modes from crates/bp-core/src/effects.rs:
# 29 legacy/LIVE modes (1..=5, 7..=30; code 6 tombstoned -> halftone) + 69 modular modes (31..=99).
$script:Legacy29Fx = @(
    "ascii", "halftone", "bayer_dither", "retro_quantize", "braille_led",
    "blue_noise_dither", "pixel_art", "matrix_rain", "duotone", "posterize",
    "ink_sobel", "thermal", "gaussian_blur", "frosted_glass", "tilt_shift",
    "radial_blur", "bloom", "halation", "orton_glow", "liquid_refraction",
    "kaleidoscope", "vhs", "glitch", "living_scene", "water_flow",
    "sunbeams", "breeze", "particles", "twinkle"
)
$script:Modular69Fx = @(
    "lego", "disco", "animated_ascii", "shape_dots", "shape_cross",
    "shape_diagonal", "shape_diamond", "shape_lines", "shape_mixed", "hex_mosaic",
    "led_matrix", "cmyk_drops", "comic", "crosshatch", "cyanotype",
    "engraving", "mezzotint", "pointillize", "risograph", "sketch",
    "stippling", "warhol", "woodblock", "droste", "flow_field",
    "forms", "iso_extrude", "lattice", "low_poly", "neon_grid",
    "schematic", "specimen", "topography", "truchet", "fluted_glass",
    "glass_orb", "vitrine", "anaglyph_3d", "dreamdust", "edge_glow",
    "gradient_map", "light_wind", "prism", "warpbloom", "chrome",
    "crystallize", "emboss", "marble", "molten_metal", "oil_paint",
    "thin_film", "watercolor", "waves", "beacon", "datamosh",
    "digital_distortion", "forensics", "lofi", "pixel_sort", "scanline",
    "motion_blur", "pinch", "polar", "ripple", "shear",
    "smudge", "spherize", "twirl", "zigzag"
)
$script:All98Fx = @($script:Legacy29Fx + $script:Modular69Fx)
$script:ModularSet = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
foreach ($mfx in $script:Modular69Fx) { [void]$script:ModularSet.Add($mfx) }

if ($script:Legacy29Fx.Count -ne 29 -or $script:Modular69Fx.Count -ne 69 -or $script:All98Fx.Count -ne 98) {
    throw "FX catalog invariant broken: legacy=$($script:Legacy29Fx.Count), modular=$($script:Modular69Fx.Count), total=$($script:All98Fx.Count)"
}

$script:HwShaders = @(
    "aurora", "nebula", "cobalt_ripple", "terracotta_dunes",
    "kinetic_grid", "solar_corona", "borealis_ribbon", "bauhaus_kinetic_planes",
    "blueprint_flow", "limestone_silk", "monolith_shaft", "zen_ink"
)
$script:AnimatedFxPool = @(
    "animated_ascii", "warpbloom", "ripple", "living_scene",
    "matrix_rain", "water_flow", "disco", "neon_grid",
    "dreamdust", "datamosh", "molten_metal", "waves"
)
$script:TransitionKinds = @("none", "dew", "wipe", "bayer")
$script:ScaleModes = @("fill", "fit", "stretch")
$script:FpsOptions = @(30, 60)
$script:RenderScaleOptions = @(0.5, 0.75, 1.0)
$script:PaletteOptions = @("0", "1", "2", "3", "4")

$script:Rng = New-Object System.Random(20261228)

if (-not ("RastraStressPhase1.NativeHelper" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;

namespace RastraStressPhase1 {
    public static class NativeHelper {
        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

        public static string SendRawPipeFrame(string pipeShortName, byte[] payload, int timeoutMs) {
            using (var client = new NamedPipeClientStream(".", pipeShortName, PipeDirection.InOut, PipeOptions.Asynchronous)) {
                client.Connect(timeoutMs);
                int offset = 0;
                const int chunk = 32768;
                while (offset < payload.Length) {
                    int count = Math.Min(chunk, payload.Length - offset);
                    var writeTask = client.WriteAsync(payload, offset, count);
                    if (!writeTask.Wait(timeoutMs)) {
                        return "__WRITE_TIMEOUT__";
                    }
                    offset += count;
                }
                client.Flush();

                var ms = new MemoryStream();
                var buf = new byte[4096];
                var sw = System.Diagnostics.Stopwatch.StartNew();
                while (sw.ElapsedMilliseconds < timeoutMs) {
                    int remain = Math.Max(50, timeoutMs - (int)sw.ElapsedMilliseconds);
                    var readTask = client.ReadAsync(buf, 0, buf.Length);
                    if (!readTask.Wait(remain)) {
                        return "__READ_TIMEOUT__";
                    }
                    int got = readTask.Result;
                    if (got <= 0) {
                        break;
                    }
                    ms.Write(buf, 0, got);
                    bool hasNl = false;
                    for (int i = 0; i < got; i++) {
                        if (buf[i] == (byte)'\n') {
                            hasNl = true;
                            break;
                        }
                    }
                    if (hasNl || ms.Length > 65536) {
                        break;
                    }
                }
                return Encoding.UTF8.GetString(ms.ToArray()).Trim();
            }
        }
    }
}
"@
}

function Format-Inv([double]$Value, [string]$Spec = "F2") {
    return $Value.ToString($Spec, [Globalization.CultureInfo]::InvariantCulture)
}

function Get-RandFloat([double]$Min, [double]$Max) {
    return $Min + ($script:Rng.NextDouble() * ($Max - $Min))
}

function ConvertTo-NativeArgument([string]$Value) {
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

function New-IsolatedStartInfo {
    param(
        [Parameter(Mandatory = $true)]
        [string[]]$Arguments,
        [switch]$OffscreenHost
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $script:Binary
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.Arguments = (($Arguments | ForEach-Object { ConvertTo-NativeArgument $_ }) -join ' ')
    $psi.EnvironmentVariables["APPDATA"] = $script:IsolatedAppData
    $psi.EnvironmentVariables["LOCALAPPDATA"] = $script:IsolatedLocalAppData
    if ($OffscreenHost) {
        $psi.EnvironmentVariables["RASTRA_TEST_OFFSCREEN_HOST"] = "1"
    }
    return $psi
}

function Register-TrackedProcess {
    param([Parameter(Mandatory = $true)][Diagnostics.Process]$Process)
    try {
        $script:ActiveTrackedPids[[int]$Process.Id] = [int64]$Process.StartTime.Ticks
    } catch {
        # Process may have exited before StartTime was queried.
    }
}

function Unregister-TrackedProcess {
    param([int]$ProcessId)
    if ($script:ActiveTrackedPids.ContainsKey($ProcessId)) {
        $script:ActiveTrackedPids.Remove($ProcessId)
    }
}

function Stop-TrackedProcessTree {
    param(
        [Parameter(Mandatory = $true)]
        [int]$ProcessId,
        [int]$WaitMs = 5000
    )
    if ($script:ForbiddenPids.ContainsKey($ProcessId)) {
        throw "SAFETY VIOLATION: Refusing to stop pre-existing rastra PID $ProcessId!"
    }
    if (-not $script:ActiveTrackedPids.ContainsKey($ProcessId)) {
        throw "SAFETY VIOLATION: Refusing to stop untracked PID $ProcessId!"
    }
    $expectedTicks = [int64]$script:ActiveTrackedPids[$ProcessId]
    $proc = Get-Process -Id $ProcessId -ErrorAction SilentlyContinue
    if ($null -eq $proc) {
        Unregister-TrackedProcess -ProcessId $ProcessId
        return $true
    }
    try {
        if ($proc.HasExited) {
            Unregister-TrackedProcess -ProcessId $ProcessId
            return $true
        }
        $actualTicks = [int64]0
        try {
            $actualTicks = [int64]$proc.StartTime.Ticks
        } catch {
            # Access denied means OS reused this PID for a process we do not own.
            Unregister-TrackedProcess -ProcessId $ProcessId
            return $true
        }
        if ($proc.ProcessName -ne "rastra" -or $actualTicks -ne $expectedTicks) {
            Unregister-TrackedProcess -ProcessId $ProcessId
            return $true
        }
        $prevEap = $ErrorActionPreference
        try {
            $ErrorActionPreference = 'Continue'
            & taskkill.exe /PID $ProcessId /T /F 2>$null | Out-Null
        } catch {
            Stop-Process -Id $ProcessId -Force -ErrorAction SilentlyContinue
        } finally {
            $ErrorActionPreference = $prevEap
        }
        $done = [bool]$proc.WaitForExit($WaitMs)
        if ($done) { Unregister-TrackedProcess -ProcessId $ProcessId }
        return $done
    } finally {
        $proc.Dispose()
    }
}

function Invoke-RastraSync {
    param(
        [Parameter(Mandatory = $true)]
        [string[]]$Arguments,
        [int]$TimeoutMs = $script:ClientTimeoutMs,
        [switch]$OffscreenHost
    )
    $psi = New-IsolatedStartInfo -Arguments $Arguments -OffscreenHost:$OffscreenHost
    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    if (-not $proc.Start()) {
        $proc.Dispose()
        throw "Failed to start $($script:Binary)"
    }
    $procId = $proc.Id
    Register-TrackedProcess -Process $proc
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $exited = $proc.WaitForExit($TimeoutMs)
        if (-not $exited) {
            [void](Stop-TrackedProcessTree -ProcessId $procId -WaitMs 5000)
            return [pscustomobject]@{
                Pid = $procId
                ExitCode = -999
                TimedOut = $true
                Output = ""
                Error = "TIMEOUT after ${TimeoutMs}ms"
                ElapsedMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
            }
        }
        $proc.WaitForExit()
        $stdout = if ($outTask.Wait(2000)) { $outTask.Result } else { "" }
        $stderr = if ($errTask.Wait(2000)) { $errTask.Result } else { "" }
        return [pscustomobject]@{
            Pid = $procId
            ExitCode = $proc.ExitCode
            TimedOut = $false
            Output = $stdout
            Error = $stderr
            ElapsedMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
        }
    } finally {
        $sw.Stop()
        if (-not $proc.HasExited) {
            [void](Stop-TrackedProcessTree -ProcessId $procId -WaitMs 5000)
        }
        Unregister-TrackedProcess -ProcessId $procId
        $proc.Dispose()
    }
}

function Invoke-RawPipeJson {
    param(
        [Parameter(Mandatory = $true)]
        [string]$JsonLine,
        [int]$TimeoutMs = 8000
    )
    $bytes = [Text.Encoding]::UTF8.GetBytes($JsonLine.TrimEnd("`r", "`n") + "`n")
    return [RastraStressPhase1.NativeHelper]::SendRawPipeFrame($script:PipeShort, $bytes, $TimeoutMs)
}

function Assert-DaemonAlive {
    if ($null -eq $script:DaemonProcess) {
        throw "Test daemon process handle is null"
    }
    $script:DaemonProcess.Refresh()
    if ($script:DaemonProcess.HasExited) {
        $code = $script:DaemonProcess.ExitCode
        throw "CRITICAL: Isolated test daemon PID $($script:DaemonPid) crashed/exited prematurely with exit code $code!"
    }
}

function Get-TestDaemonStatus {
    $r = Invoke-RastraSync -Arguments @("status", "--socket", $script:PipeFull) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        throw "status IPC failed (exit=$($r.ExitCode), timedOut=$($r.TimedOut)): $($r.Error) $($r.Output)"
    }
    $st = ($r.Output | Out-String).Trim() | ConvertFrom-Json
    if ([int64]$st.pid -ne [int64]$script:DaemonPid) {
        throw "IPC PID mismatch: expected $($script:DaemonPid), got $($st.pid)"
    }
    $up = [int64]$st.uptime_ms
    if ($script:LastUptimeMs -ge 0 -and $up -lt $script:LastUptimeMs) {
        $script:UptimeMonotonicViolations++
        $script:Failures.Add("Non-monotonic uptime_ms: prev=$($script:LastUptimeMs), cur=$up")
    }
    $script:LastUptimeMs = $up
    return $st
}

function Get-TestDaemonMetrics {
    $r = Invoke-RastraSync -Arguments @("metrics", "--socket", $script:PipeFull) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        $script:SwitchesErr++
        $msg = "metrics IPC failed (exit=$($r.ExitCode), timedOut=$($r.TimedOut)): $($r.Error) $($r.Output)"
        $script:Failures.Add($msg)
        throw $msg
    }
    $m = ($r.Output | Out-String).Trim() | ConvertFrom-Json
    $frames = [int64]$m.frames
    if ($script:MinFramesSeen -lt 0) { $script:MinFramesSeen = $frames }
    if ($frames -gt $script:MaxFramesSeen) { $script:MaxFramesSeen = $frames }
    return $m
}

function Measure-TelemetrySample {
    param(
        [double]$ElapsedSec,
        [string]$ModeBucket,
        [string]$PhaseNote = ""
    )
    Assert-DaemonAlive
    $status = Get-TestDaemonStatus
    $metrics = Get-TestDaemonMetrics

    $proc = Get-Process -Id $script:DaemonPid -ErrorAction Stop
    try {
        $proc.Refresh()
        $wsPrivateMiB = -1.0
        try {
            $cim = @(Get-CimInstance -ClassName "Win32_PerfFormattedData_PerfProc_Process" -Filter "IDProcess=$($script:DaemonPid)" -ErrorAction Stop)
            if ($cim.Count -ge 1) {
                $wsPrivateMiB = [math]::Round([double]$cim[0].WorkingSetPrivate / 1MB, 3)
            }
        } catch {
            $wsPrivateMiB = -1.0
        }
        $gdi = [int][RastraStressPhase1.NativeHelper]::GetGuiResources($proc.Handle, 0)
        $usr = [int][RastraStressPhase1.NativeHelper]::GetGuiResources($proc.Handle, 1)
        $frameCount = if ($null -ne $metrics) { [int64]$metrics.frames } else { -1 }

        $sample = [pscustomobject]@{
            Utc = [DateTime]::UtcNow.ToString("o")
            ElapsedSec = [math]::Round($ElapsedSec, 1)
            PrivateBytesMiB = [math]::Round($proc.PrivateMemorySize64 / 1MB, 3)
            WorkingSetPrivateMiB = $wsPrivateMiB
            WorkingSetMiB = [math]::Round($proc.WorkingSet64 / 1MB, 3)
            HandleCount = [int]$proc.HandleCount
            GdiObjects = $gdi
            UserObjects = $usr
            ThreadCount = [int]$proc.Threads.Count
            CpuSec = [math]::Round($proc.TotalProcessorTime.TotalSeconds, 3)
            SwitchesOk = $script:SwitchesOk
            SwitchesErr = $script:SwitchesErr
            ModeBucket = $ModeBucket
            FrameCount = $frameCount
            UniqueFxCovered = $script:CoveredFx.Count
            Renderer = [string]$status.renderer
            UptimeMs = [int64]$status.uptime_ms
            Phase = $PhaseNote
        }
        $script:Samples.Add($sample)

        $inv = [Globalization.CultureInfo]::InvariantCulture
        $line = [string]::Format($inv,
            "[{0,6:F1}s] Priv={1,6:F2}MiB WSPriv={2,6:F2}MiB WS={3,6:F2}MiB Hnd={4,4} GDI={5,3} USR={6,3} Thr={7,2} CPU={8,6:F2}s SwOK={9} Err={10} FX={11}/98 Fr={12} [{13}]",
            $sample.ElapsedSec, $sample.PrivateBytesMiB, $sample.WorkingSetPrivateMiB, $sample.WorkingSetMiB,
            $sample.HandleCount, $sample.GdiObjects, $sample.UserObjects, $sample.ThreadCount, $sample.CpuSec,
            $sample.SwitchesOk, $sample.SwitchesErr, $sample.UniqueFxCovered, $sample.FrameCount, $sample.ModeBucket)
        Write-Host $line

        if (-not [string]::IsNullOrWhiteSpace($CsvOut)) {
            $csvDir = Split-Path -Parent $CsvOut
            if (-not [string]::IsNullOrWhiteSpace($csvDir)) {
                New-Item -ItemType Directory -Force -Path $csvDir | Out-Null
            }
            $sample | Export-Csv -Path $CsvOut -NoTypeInformation -Append:($script:Samples.Count -gt 1)
        }
        return $sample
    } finally {
        $proc.Dispose()
    }
}

function Maybe-SampleTelemetry {
    param(
        [Diagnostics.Stopwatch]$SoakSw,
        [ref]$NextSampleSec,
        [string]$PhaseNote
    )
    if ($SoakSw.Elapsed.TotalSeconds -ge $NextSampleSec.Value) {
        [void](Measure-TelemetrySample -ElapsedSec $SoakSw.Elapsed.TotalSeconds -ModeBucket $script:CurrentModeBucket -PhaseNote $PhaseNote)
        $NextSampleSec.Value = [Math]::Floor($SoakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
    }
}

function Initialize-HighResFixtures {
    New-Item -ItemType Directory -Force -Path $script:IsolatedAppData, $script:IsolatedLocalAppData, $script:FixturesDir | Out-Null

    $specs = @(
        @{ Name = "photo_aurora_1080p.png"; Shader = "aurora"; Time = "1.5" },
        @{ Name = "photo_nebula_1080p.png"; Shader = "nebula"; Time = "2.5" },
        @{ Name = "photo_dunes_1080p.png"; Shader = "terracotta_dunes"; Time = "3.5" },
        @{ Name = "photo_cobalt_1080p.png"; Shader = "cobalt_ripple"; Time = "4.5" }
    )
    $paths = New-Object 'System.Collections.Generic.List[string]'
    foreach ($sp in $specs) {
        $outPath = Join-Path $script:FixturesDir $sp.Name
        $r = Invoke-RastraSync -Arguments @(
            "smoke-render", $sp.Shader, $outPath,
            "--width", "1920", "--height", "1080", "--time", $sp.Time, "--cpu"
        ) -TimeoutMs 45000
        if ($r.TimedOut -or $r.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $outPath)) {
            throw "Failed to generate 1920x1080 fixture $($sp.Name): exit=$($r.ExitCode) err=$($r.Error) out=$($r.Output)"
        }
        $fi = Get-Item -LiteralPath $outPath
        if ($fi.Length -lt 10240) {
            throw "Generated 1920x1080 fixture $($sp.Name) unexpectedly tiny ($($fi.Length) bytes)"
        }
        $paths.Add($outPath)
    }
    return ,$paths.ToArray()
}

function Set-DaemonTransition {
    param(
        [string]$Kind,
        [int]$DurationMs = 150,
        [int]$FlywheelMs = 40
    )
    $json = "{`"v`":1,`"id`":101,`"cmd`":`"transition`",`"transition`":`"$Kind`",`"transition_ms`":$DurationMs,`"pause_flywheel_ms`":$FlywheelMs}"
    $reply = Invoke-RawPipeJson -JsonLine $json -TimeoutMs 8000
    if ($reply -notmatch '"ok"\s*:\s*true') {
        $script:SwitchesErr++
        $script:Failures.Add("transition=$Kind failed: $reply")
        return $false
    }
    [void]$script:TransitionKindsCovered.Add($Kind)
    return $true
}

function Invoke-ApplyFxStep {
    param(
        [Parameter(Mandatory = $true)][string]$FxSlug,
        [Parameter(Mandatory = $true)][string]$PhotoPath,
        [bool]$UseApplyCommand
    )
    $pal = $script:PaletteOptions[$script:Rng.Next(0, $script:PaletteOptions.Count)]
    $crt = Format-Inv (Get-RandFloat 0.0 0.75) "F2"
    $chroma = Format-Inv (Get-RandFloat 0.0 0.75) "F2"
    $grain = Format-Inv (Get-RandFloat 0.0 0.55) "F2"
    $density = [string]$script:Rng.Next(24, 113)
    $scale = Format-Inv (Get-RandFloat 0.35 1.65) "F2"
    $mix = Format-Inv (Get-RandFloat 0.40 1.0) "F2"
    $contrast = Format-Inv (Get-RandFloat 0.75 1.55) "F2"

    $argsList = if ($UseApplyCommand) {
        @(
            "apply", $PhotoPath,
            "--fx", $FxSlug,
            "--fx-palette", $pal,
            "--fx-crt", $crt,
            "--fx-chroma", $chroma,
            "--fx-grain", $grain,
            "--fx-density", $density,
            "--fx-scale", $scale,
            "--fx-mix", $mix,
            "--fx-contrast", $contrast,
            "--socket", $script:PipeFull
        )
    } else {
        @(
            "set",
            "--fx", $FxSlug,
            "--fx-palette", $pal,
            "--fx-crt", $crt,
            "--fx-chroma", $chroma,
            "--fx-grain", $grain,
            "--fx-density", $density,
            "--fx-scale", $scale,
            "--fx-mix", $mix,
            "--fx-contrast", $contrast,
            "--socket", $script:PipeFull
        )
    }

    $r = Invoke-RastraSync -Arguments $argsList -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        $script:SwitchesErr++
        $msg = "FX '$FxSlug' failed (exit=$($r.ExitCode), timedOut=$($r.TimedOut)): $($r.Error.Trim()) $($r.Output.Trim())"
        $script:Failures.Add($msg)
        throw $msg
    }
    $script:SwitchesOk++
    $script:FxSweepSwitches++
    [void]$script:CoveredFx.Add($FxSlug)
    if ($script:FxHitCounts.ContainsKey($FxSlug)) {
        $script:FxHitCounts[$FxSlug] = [int]$script:FxHitCounts[$FxSlug] + 1
    } else {
        $script:FxHitCounts[$FxSlug] = 1
    }

    # For modular FX (31..=99), also exercise live param_a / param_b / param_c update via IPC v2 JSON.
    if ($script:ModularSet.Contains($FxSlug)) {
        $pa = Format-Inv (Get-RandFloat 0.05 0.95) "F3"
        $pb = Format-Inv (Get-RandFloat 0.05 0.95) "F3"
        $pc = Format-Inv (Get-RandFloat 0.05 0.95) "F3"
        $pJson = "{`"v`":1,`"id`":202,`"cmd`":`"set_params`",`"fx`":{`"param_a`":$pa,`"param_b`":$pb,`"param_c`":$pc}}"
        $pReply = Invoke-RawPipeJson -JsonLine $pJson -TimeoutMs 8000
        if ($pReply -notmatch '"ok"\s*:\s*true') {
            $script:SwitchesErr++
            $msg = "Modular param_a/b/c update failed for FX '$FxSlug': $pReply"
            $script:Failures.Add($msg)
            throw $msg
        }
        $script:SwitchesOk++
        $script:ParamV2Updates++
    }
}

function Invoke-AxisA-All98FxChunk {
    param(
        [int]$CycleIndex,
        [ref]$FxCursor,
        [string[]]$Photos,
        [Diagnostics.Stopwatch]$SoakSw,
        [ref]$NextSampleSec,
        [int]$ChunkSize = 14
    )
    $script:CurrentModeBucket = "all98_fx_sweep"
    # Ensure daemon is currently displaying one of the 1920x1080 photos before running 'set' steps.
    $basePhoto = $Photos[$CycleIndex % $Photos.Count]
    $baseRes = Invoke-RastraSync -Arguments @(
        "play", $basePhoto, "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "0.75",
        "--fx", "none", "--socket", $script:PipeFull
    ) -TimeoutMs $script:ClientTimeoutMs
    if ($baseRes.TimedOut -or $baseRes.ExitCode -ne 0) {
        $script:SwitchesErr++
        throw "Axis A base photo apply failed: $($baseRes.Error) $($baseRes.Output)"
    }
    $script:SwitchesOk++

    for ($step = 0; $step -lt $ChunkSize; $step++) {
        if ($SoakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }
        $idx = $FxCursor.Value % $script:All98Fx.Count
        $FxCursor.Value++
        $fxSlug = $script:All98Fx[$idx]
        $photo = $Photos[($idx + $CycleIndex) % $Photos.Count]
        # Alternate between full `apply <photo> --fx` and live `set --fx` on the active photo.
        $useApply = (($step % 2) -eq 0)
        Invoke-ApplyFxStep -FxSlug $fxSlug -PhotoPath $photo -UseApplyCommand $useApply
        Assert-DaemonAlive
        Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisA-$fxSlug"
    }
}

function Invoke-AxisB-WarpVsHwPingPong {
    param(
        [int]$CycleIndex,
        [string[]]$Photos,
        [Diagnostics.Stopwatch]$SoakSw,
        [ref]$NextSampleSec
    )
    $script:CurrentModeBucket = "warp_hw_pingpong"
    $tr = $script:TransitionKinds[$CycleIndex % $script:TransitionKinds.Count]
    [void](Set-DaemonTransition -Kind $tr -DurationMs 140 -FlywheelMs 30)

    # 3 full pairs (6 switches) per cycle: Static CLEAN Photo <-> HW Animated Shader <-> Static Photo <-> Animated FX Photo
    for ($pair = 0; $pair -lt 3; $pair++) {
        if ($SoakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }
        $photo = $Photos[($CycleIndex + $pair) % $Photos.Count]
        $shader = $script:HwShaders[($CycleIndex * 3 + $pair) % $script:HwShaders.Count]
        $animFx = $script:AnimatedFxPool[($CycleIndex * 3 + $pair) % $script:AnimatedFxPool.Count]

        # 1) Static WARP / CLEAN photo (fx=none)
        $rStatic = Invoke-RastraSync -Arguments @(
            "apply", $photo, "--fx", "none", "--socket", $script:PipeFull
        ) -TimeoutMs $script:ClientTimeoutMs
        if ($rStatic.TimedOut -or $rStatic.ExitCode -ne 0) {
            $script:SwitchesErr++
            throw "Axis B static CLEAN photo failed ($photo): $($rStatic.Error)"
        }
        $script:SwitchesOk++
        $script:PingPongTransitions++
        Start-Sleep -Milliseconds 220

        # 2) Animated HW D3D11 shader (or animated FX on photo on odd pairs)
        if (($pair % 2) -eq 0) {
            $rHw = Invoke-RastraSync -Arguments @(
                "play", $shader, "--daemon",
                "--no-pause-fullscreen", "--no-pause-battery",
                "--fps", "60", "--scale", "fill", "--render-scale", "0.75",
                "--fx", "none", "--socket", $script:PipeFull
            ) -TimeoutMs $script:ClientTimeoutMs
            if ($rHw.TimedOut -or $rHw.ExitCode -ne 0) {
                $script:SwitchesErr++
                throw "Axis B HW shader failed ($shader): $($rHw.Error)"
            }
            $script:SwitchesOk++
            $script:PingPongTransitions++
            Start-Sleep -Milliseconds 180
        } else {
            $rAnimFx = Invoke-RastraSync -Arguments @(
                "apply", $photo, "--fx", $animFx, "--fx-grain", "0.15", "--socket", $script:PipeFull
            ) -TimeoutMs $script:ClientTimeoutMs
            if ($rAnimFx.TimedOut -or $rAnimFx.ExitCode -ne 0) {
                $script:SwitchesErr++
                throw "Axis B animated FX failed ($animFx): $($rAnimFx.Error)"
            }
            $script:SwitchesOk++
            $script:PingPongTransitions++
            [void]$script:CoveredFx.Add($animFx)
            Start-Sleep -Milliseconds 180
        }

        Assert-DaemonAlive
        Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisB-pingpong"
    }
}

function Invoke-AxisC-TransitionsFitFpsScale {
    param(
        [int]$CycleIndex,
        [string[]]$Photos,
        [Diagnostics.Stopwatch]$SoakSw,
        [ref]$NextSampleSec
    )
    $script:CurrentModeBucket = "transitions_fit_fps_scale"
    # Sweep all 4 transition kinds paired with rotating scale (fill/fit/stretch), fps (30/60), render_scale (0.5/0.75/1.0).
    for ($t = 0; $t -lt $script:TransitionKinds.Count; $t++) {
        if ($SoakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }
        $kind = $script:TransitionKinds[$t]
        $scale = $script:ScaleModes[($CycleIndex + $t) % $script:ScaleModes.Count]
        $fps = $script:FpsOptions[($CycleIndex + $t) % $script:FpsOptions.Count]
        $rsIdx = ([int][Math]::Floor($CycleIndex / $script:ScaleModes.Count) + $t) % $script:RenderScaleOptions.Count
        $rs = $script:RenderScaleOptions[$rsIdx]
        $rsStr = Format-Inv $rs "F2"
        $durMs = @(0, 180, 240, 350)[$t]

        $okTr = Set-DaemonTransition -Kind $kind -DurationMs $durMs -FlywheelMs 40
        if (-not $okTr) { throw "Axis C transition policy '$kind' failed" }

        # Switch target so the transition shader actually renders on GPU.
        $target = if (($t % 2) -eq 0) {
            $Photos[($CycleIndex + $t) % $Photos.Count]
        } else {
            $script:HwShaders[($CycleIndex + $t) % $script:HwShaders.Count]
        }
        $rPlay = Invoke-RastraSync -Arguments @(
            "play", $target, "--daemon",
            "--no-pause-fullscreen", "--no-pause-battery",
            "--fps", "$fps", "--scale", $scale, "--render-scale", $rsStr,
            "--fx", "none", "--socket", $script:PipeFull
        ) -TimeoutMs $script:ClientTimeoutMs
        if ($rPlay.TimedOut -or $rPlay.ExitCode -ne 0) {
            $script:SwitchesErr++
            throw "Axis C combo failed (tr=$kind scale=$scale fps=$fps rs=$rsStr target=$target): $($rPlay.Error)"
        }
        $script:SwitchesOk++
        $script:TransitionComboSwitches++
        [void]$script:ScaleModesCovered.Add($scale)
        [void]$script:FpsValuesCovered.Add($fps)
        [void]$script:RenderScalesCovered.Add($rsStr)

        Start-Sleep -Milliseconds 160
        Assert-DaemonAlive
        Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisC-$kind-$scale"
    }
}

function Invoke-AxisD-RapidBurst15 {
    param(
        [int]$CycleIndex,
        [string[]]$Photos,
        [Diagnostics.Stopwatch]$SoakSw,
        [ref]$NextSampleSec
    )
    $script:CurrentModeBucket = "rapid_burst_15x"
    $script:BurstCount++
    $photo = $Photos[$CycleIndex % $Photos.Count]
    [void](Set-DaemonTransition -Kind "dew" -DurationMs 200 -FlywheelMs 20)
    $initImg = Invoke-RastraSync -Arguments @("apply", $photo, "--fx", "none", "--socket", $script:PipeFull) -TimeoutMs $script:ClientTimeoutMs
    if ($initImg.TimedOut -or $initImg.ExitCode -ne 0) {
        $script:SwitchesErr++
        throw "Axis D burst seed photo failed: $($initImg.Error)"
    }
    $script:SwitchesOk++

    for ($b = 0; $b -lt 15; $b++) {
        if ($SoakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }
        $stepSw = [Diagnostics.Stopwatch]::StartNew()
        $fxIdx = ($CycleIndex * 15 + $b * 7) % $script:All98Fx.Count
        $fxSlug = $script:All98Fx[$fxIdx]
        $pal = $script:PaletteOptions[$b % $script:PaletteOptions.Count]
        $r = Invoke-RastraSync -Arguments @(
            "set", "--fx", $fxSlug, "--fx-palette", $pal, "--socket", $script:PipeFull
        ) -TimeoutMs $script:ClientTimeoutMs
        $stepSw.Stop()
        if ($r.TimedOut -or $r.ExitCode -ne 0) {
            $script:SwitchesErr++
            throw "Axis D rapid burst #$($script:BurstCount) step $b ($fxSlug) failed: $($r.Error)"
        }
        $script:SwitchesOk++
        $script:BurstSwitches++
        [void]$script:CoveredFx.Add($fxSlug)
        $remainMs = [int](150 - $stepSw.ElapsedMilliseconds)
        if ($remainMs -gt 0) {
            Start-Sleep -Milliseconds $remainMs
        }
        Assert-DaemonAlive
    }
    Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisD-burst-$($script:BurstCount)"
}

function Invoke-AxisE-SettledStaticRamCheck {
    param(
        [string]$CheckpointLabel,
        [string]$PhotoPath,
        [Diagnostics.Stopwatch]$SoakSw
    )
    $script:CurrentModeBucket = "settled_static_check"
    [void](Set-DaemonTransition -Kind "none" -DurationMs 0 -FlywheelMs 0)
    $r = Invoke-RastraSync -Arguments @(
        "play", $PhotoPath, "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "1.0",
        "--fx", "none", "--socket", $script:PipeFull
    ) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        $script:SwitchesErr++
        throw "Axis E settled-static switch failed ($CheckpointLabel): $($r.Error)"
    }
    $script:SwitchesOk++

    # Wait 5 full seconds so RASTRA_GRAPHICS_GRACE_MS (2000ms) expires the HW device and working set trims.
    Start-Sleep -Seconds 5
    $sample = Measure-TelemetrySample -ElapsedSec $SoakSw.Elapsed.TotalSeconds -ModeBucket "settled_static_check" -PhaseNote $CheckpointLabel
    if ($sample.Renderer -ne "image") {
        throw "Axis E settled-static expected renderer=image, got '$($sample.Renderer)'"
    }
    $entry = [pscustomobject]@{
        Checkpoint = $CheckpointLabel
        ElapsedSec = $sample.ElapsedSec
        PrivateBytesMiB = $sample.PrivateBytesMiB
        WorkingSetPrivateMiB = $sample.WorkingSetPrivateMiB
        WorkingSetMiB = $sample.WorkingSetMiB
        HandleCount = $sample.HandleCount
        GdiObjects = $sample.GdiObjects
        UserObjects = $sample.UserObjects
        ThreadCount = $sample.ThreadCount
        FrameCount = $sample.FrameCount
    }
    $script:SettledStaticChecks.Add($entry)
    Write-Host ("  >>> SETTLED STATIC [{0}] @ {1}s: Priv={2} MiB, WSPriv={3} MiB, WS={4} MiB, Hnd={5}, GDI={6}, USR={7}, Thr={8}" -f `
        $entry.Checkpoint, $entry.ElapsedSec, $entry.PrivateBytesMiB, $entry.WorkingSetPrivateMiB,
        $entry.WorkingSetMiB, $entry.HandleCount, $entry.GdiObjects, $entry.UserObjects, $entry.ThreadCount)
}

# ==============================================================================
# MAIN EXECUTION
# ==============================================================================
Write-Host "=== Rastra Windows 11 Aggressive Stress Test Phase 1 ==="
Write-Host "Binary         : $($script:Binary)"
Write-Host "Duration       : $DurationMinutes min ($($script:TargetDurationSec) s), SampleInterval=${SampleIntervalSec}s"
Write-Host "Isolated Pipe  : $($script:PipeFull)"
Write-Host "Isolated Root  : $($script:TempRoot)"
Write-Host "FX Catalog     : $($script:All98Fx.Count) active FX (29 legacy/LIVE + 69 modular)"
Write-Host "Host Mode      : RASTRA_TEST_OFFSCREEN_HOST=1 (live Progman, production daemon & sibling worktrees untouched)"

foreach ($wp in @(Get-CimInstance Win32_Process -Filter "Name='rastra.exe'" -ErrorAction SilentlyContinue)) {
    $pidInt = [int]$wp.ProcessId
    $cmdLine = [string]$wp.CommandLine
    $pObj = Get-Process -Id $pidInt -ErrorAction SilentlyContinue
    if ($null -ne $pObj) {
        try {
            $ticks = $pObj.StartTime.Ticks
            $script:ForbiddenPids[$pidInt] = $ticks
            $isProd = ($cmdLine -match '\bdaemon\b') -and ($cmdLine -notmatch '--duration|rastra-stress-|rastra-benchmark-|worktrees')
            if ($isProd) {
                $script:PreExistingProd[$pidInt] = $ticks
                Write-Host "Pre-existing production rastra daemon PID $pidInt recorded (will NOT be disturbed)."
            } else {
                Write-Host "Pre-existing external rastra process PID $pidInt recorded in ForbiddenPids (will NOT be disturbed)."
            }
        } catch {
            $script:ForbiddenPids[$pidInt] = [int64]0
        } finally {
            $pObj.Dispose()
        }
    }
}

$soakSw = $null
$nextSampleSec = 0.0
$fatalError = $null
$midStaticDone = $false
$midCheckpointSec = [Math]::Max(20.0, [Math]::Round($script:TargetDurationSec * 0.5, 1))
$nextBurstSec = [Math]::Min(180.0, [Math]::Max(15.0, [Math]::Round($script:TargetDurationSec * 0.25, 1)))
$burstCadenceSec = if ($DurationMinutes -ge 10.0) { 180.0 } else { [Math]::Max(20.0, $script:TargetDurationSec * 0.35) }

try {
    Write-Host "Generating 4 high-res 1920x1080 PNG fixtures in $($script:FixturesDir)..."
    $photos = Initialize-HighResFixtures
    Write-Host "Generated $($photos.Count) 1920x1080 PNG fixtures."

    # Start isolated test daemon with --duration fallback safety net
    $daemonPsi = New-IsolatedStartInfo -Arguments @(
        "daemon", "--foreground", "--no-restore",
        "--socket", $script:PipeFull,
        "--duration", "$($script:DaemonDurationSec)"
    ) -OffscreenHost

    $script:DaemonProcess = New-Object System.Diagnostics.Process
    $script:DaemonProcess.StartInfo = $daemonPsi
    if (-not $script:DaemonProcess.Start()) {
        throw "Failed to launch isolated test daemon"
    }
    $script:DaemonPid = $script:DaemonProcess.Id
    Register-TrackedProcess -Process $script:DaemonProcess
    $script:DaemonStdoutTask = $script:DaemonProcess.StandardOutput.ReadToEndAsync()
    $script:DaemonStderrTask = $script:DaemonProcess.StandardError.ReadToEndAsync()
    Write-Host "Isolated test daemon started: PID=$($script:DaemonPid) (fallback --duration $($script:DaemonDurationSec)s)"

    # Wait for IPC readiness
    $ready = $false
    $readyDeadline = [DateTime]::UtcNow.AddSeconds(20)
    while ([DateTime]::UtcNow -lt $readyDeadline) {
        Assert-DaemonAlive
        try {
            $st = Get-TestDaemonStatus
            if ([int64]$st.pid -eq [int64]$script:DaemonPid) {
                $ready = $true
                break
            }
        } catch {
            Start-Sleep -Milliseconds 100
        }
    }
    if (-not $ready) {
        throw "Isolated test daemon PID $($script:DaemonPid) did not respond on $($script:PipeFull) within 20s"
    }

    # Disable test daemon tray icon so user's taskbar stays clean
    $trayReply = Invoke-RawPipeJson -JsonLine '{"v":1,"id":1,"cmd":"tray","tray":false}' -TimeoutMs 5000
    if ($trayReply -notmatch '"ok"\s*:\s*true') {
        Write-Warning "Failed to disable test daemon tray icon: $trayReply"
    }

    # Apply initial wallpaper
    $initPlay = Invoke-RastraSync -Arguments @(
        "play", $photos[0], "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "1.0",
        "--fx", "none", "--socket", $script:PipeFull
    ) -TimeoutMs $script:ClientTimeoutMs
    if ($initPlay.TimedOut -or $initPlay.ExitCode -ne 0) {
        throw "Initial wallpaper apply failed: $($initPlay.Error) $($initPlay.Output)"
    }
    $script:SwitchesOk++

    $soakSw = [Diagnostics.Stopwatch]::StartNew()
    [void](Measure-TelemetrySample -ElapsedSec 0.0 -ModeBucket "start" -PhaseNote "start")
    $nextSampleSec = [double]$SampleIntervalSec

    $cycle = 0
    $fxCursor = 0
    while ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec) {
        # Axis A: Sweep chunk of the 98 FX modes (14 per cycle -> 7 cycles cover all 98 FX)
        Invoke-AxisA-All98FxChunk -CycleIndex $cycle -FxCursor ([ref]$fxCursor) -Photos $photos -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec) -ChunkSize 14
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        # Axis B: Static WARP <-> Animated HW D3D11 Ping-Pong
        Invoke-AxisB-WarpVsHwPingPong -CycleIndex $cycle -Photos $photos -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec)
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        # Axis C: All Transition Kinds (none/dew/wipe/bayer) + Scale (fill/fit/stretch) + FPS (30/60) + RenderScale (0.5/0.75/1.0)
        Invoke-AxisC-TransitionsFitFpsScale -CycleIndex $cycle -Photos $photos -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec)
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        # Axis D: Periodic 15x rapid FX burst (~every 3 minutes)
        if ($soakSw.Elapsed.TotalSeconds -ge $nextBurstSec) {
            Invoke-AxisD-RapidBurst15 -CycleIndex $cycle -Photos $photos -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec)
            $nextBurstSec = $soakSw.Elapsed.TotalSeconds + $burstCadenceSec
        }
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        # Axis E (Midpoint ~15m): Settled-Static RAM check
        if (-not $midStaticDone -and $soakSw.Elapsed.TotalSeconds -ge $midCheckpointSec) {
            Invoke-AxisE-SettledStaticRamCheck -CheckpointLabel "mid_soak" -PhotoPath $photos[0] -SoakSw $soakSw
            $midStaticDone = $true
            $nextSampleSec = [Math]::Floor($soakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
        }

        $script:CyclesCompleted++
        $cycle++
    }

    # Ensure 100% of all 98 FX were covered if target duration ended mid-first-sweep on very short runs
    if ($DurationMinutes -ge 10.0 -and $script:CoveredFx.Count -lt 98) {
        $script:CurrentModeBucket = "all98_fx_finish"
        foreach ($fxSlug in $script:All98Fx) {
            if (-not $script:CoveredFx.Contains($fxSlug)) {
                Invoke-ApplyFxStep -FxSlug $fxSlug -PhotoPath $photos[0] -UseApplyCommand $true
                Assert-DaemonAlive
            }
        }
    }

    # Axis E (End ~30m): Final Settled-Static RAM Check (5s settle)
    Invoke-AxisE-SettledStaticRamCheck -CheckpointLabel "end_soak" -PhotoPath $photos[1] -SoakSw $soakSw
} catch {
    $fatalError = $_
    Write-Error "FATAL STRESS FAILURE: $($_.Exception.Message)"
} finally {
    if ($null -ne $soakSw) { $soakSw.Stop() }

    # Graceful daemon shutdown
    if ($script:DaemonPid -gt 0 -and $null -ne $script:DaemonProcess) {
        try {
            if (-not $script:DaemonProcess.HasExited) {
                [void](Invoke-RastraSync -Arguments @("stop", "--socket", $script:PipeFull) -TimeoutMs 10000)
                if (-not $script:DaemonProcess.WaitForExit(10000)) {
                    Write-Warning "Graceful stop timed out; force-killing tracked test daemon PID $($script:DaemonPid)"
                    [void](Stop-TrackedProcessTree -ProcessId $script:DaemonPid -WaitMs 5000)
                }
            }
        } catch {
            [void](Stop-TrackedProcessTree -ProcessId $script:DaemonPid -WaitMs 5000)
        }
    }

    # Capture daemon stderr before disposing
    $daemonStderr = ""
    if ($null -ne $script:DaemonStderrTask) {
        try { if ($script:DaemonStderrTask.Wait(2000)) { $daemonStderr = $script:DaemonStderrTask.Result } } catch {}
    }
    if ($null -ne $script:DaemonProcess) {
        try {
            if ($script:DaemonProcess.HasExited) {
                Unregister-TrackedProcess -ProcessId $script:DaemonPid
            }
        } catch {}
        try { $script:DaemonProcess.Dispose() } catch {}
    }

    # Ensure ZERO active tracked test PIDs remain alive (PID + StartTime guarded)
    $lingering = @()
    foreach ($tpid in @($script:ActiveTrackedPids.Keys)) {
        if (-not (Stop-TrackedProcessTree -ProcessId ([int]$tpid) -WaitMs 3000)) {
            $lingering += [int]$tpid
        }
    }

    # Verify every pre-existing production rastra daemon is still alive & untouched
    $prodUntouched = $true
    foreach ($kv in $script:PreExistingProd.GetEnumerator()) {
        $p = Get-Process -Id ([int]$kv.Key) -ErrorAction SilentlyContinue
        try {
            if ($null -eq $p -or $p.StartTime.Ticks -ne [int64]$kv.Value) {
                $prodUntouched = $false
                Write-Warning "Pre-existing production rastra PID $($kv.Key) state changed!"
            }
        } finally {
            if ($null -ne $p) { $p.Dispose() }
        }
    }

    # Inspect for orphaned config temp files before cleanup
    $cfgDir = Split-Path -Parent $script:ConfigPath
    if (Test-Path -LiteralPath $cfgDir) {
        $orphans = @(Get-ChildItem -LiteralPath $cfgDir -Filter "*.tmp" -File -ErrorAction SilentlyContinue)
        $script:OrphanConfigTmpCount = $orphans.Count
    }

    # Clean up temp root
    if (-not $KeepTemp -and (Test-Path -LiteralPath $script:TempRoot)) {
        $lastRmErr = ""
        for ($rm = 0; $rm -lt 5; $rm++) {
            try {
                Remove-Item -LiteralPath $script:TempRoot -Recurse -Force -ErrorAction Stop
                break
            } catch {
                $lastRmErr = $_.Exception.Message
                Start-Sleep -Milliseconds 200
            }
        }
        if (Test-Path -LiteralPath $script:TempRoot) {
            $rmMsg = "Failed to remove isolated TempRoot '$($script:TempRoot)' after 5 attempts: $lastRmErr"
            Write-Warning $rmMsg
            $script:Failures.Add($rmMsg)
        }
    }

    # Summarize results
    $elapsedFinal = if ($null -ne $soakSw) { [math]::Round([double]$soakSw.Elapsed.TotalSeconds, 2) } else { 0.0 }
    $elapsedMin = [math]::Round([double]($elapsedFinal / 60.0), 2)
    $first = if ($script:Samples.Count -gt 0) { $script:Samples[0] } else { $null }
    $last = if ($script:Samples.Count -gt 0) { $script:Samples[$script:Samples.Count - 1] } else { $null }
    $privVals = @($script:Samples | ForEach-Object { [double]$_.PrivateBytesMiB })
    $wsPrivVals = @($script:Samples | Where-Object { [double]$_.WorkingSetPrivateMiB -ge 0.0 } | ForEach-Object { [double]$_.WorkingSetPrivateMiB })
    $privStats = if ($privVals.Count -gt 0) { $privVals | Measure-Object -Minimum -Maximum -Average } else { $null }
    $wsPrivStats = if ($wsPrivVals.Count -gt 0) { $wsPrivVals | Measure-Object -Minimum -Maximum -Average } else { $null }

    $deltaHandles = if ($null -ne $first -and $null -ne $last) { [int]$last.HandleCount - [int]$first.HandleCount } else { 0 }
    $deltaGdi = if ($null -ne $first -and $null -ne $last) { [int]$last.GdiObjects - [int]$first.GdiObjects } else { 0 }
    $deltaUser = if ($null -ne $first -and $null -ne $last) { [int]$last.UserObjects - [int]$first.UserObjects } else { 0 }
    $deltaThreads = if ($null -ne $first -and $null -ne $last) { [int]$last.ThreadCount - [int]$first.ThreadCount } else { 0 }

    $privMin = if ($null -ne $privStats) { [math]::Round([double]$privStats.Minimum, 3) } else { 0.0 }
    $privAvg = if ($null -ne $privStats) { [math]::Round([double]$privStats.Average, 3) } else { 0.0 }
    $privMax = if ($null -ne $privStats) { [math]::Round([double]$privStats.Maximum, 3) } else { 0.0 }
    $privEnd = if ($null -ne $last) { [double]$last.PrivateBytesMiB } else { 0.0 }

    $wsPrivMin = if ($null -ne $wsPrivStats) { [math]::Round([double]$wsPrivStats.Minimum, 3) } else { 0.0 }
    $wsPrivAvg = if ($null -ne $wsPrivStats) { [math]::Round([double]$wsPrivStats.Average, 3) } else { 0.0 }
    $wsPrivMax = if ($null -ne $wsPrivStats) { [math]::Round([double]$wsPrivStats.Maximum, 3) } else { 0.0 }
    $wsPrivEnd = if ($null -ne $last) { [double]$last.WorkingSetPrivateMiB } else { 0.0 }

    $stderrTail = if ($null -ne $daemonStderr -and $daemonStderr.Length -gt 2500) {
        $daemonStderr.Substring($daemonStderr.Length - 2500)
    } else {
        [string]$daemonStderr
    }

    $missingFx = @()
    foreach ($fxSlug in $script:All98Fx) {
        if (-not $script:CoveredFx.Contains($fxSlug)) { $missingFx += $fxSlug }
    }

    $failureArr = @()
    if ($script:Failures.Count -gt 0) {
        $takeFail = [Math]::Min(50, $script:Failures.Count)
        for ($fi = 0; $fi -lt $takeFail; $fi++) { $failureArr += $script:Failures[$fi] }
    }

    $summaryMap = [ordered]@{
        CompletedUtc = [DateTime]::UtcNow.ToString("o")
        HostMode = "RASTRA_TEST_OFFSCREEN_HOST=1"
        ElapsedSec = $elapsedFinal
        ElapsedMin = $elapsedMin
        TargetDurationSec = $script:TargetDurationSec
        DaemonPid = $script:DaemonPid
        ProductionDaemonsUntouched = $prodUntouched
        LingeringTestPids = $lingering.Count
        OrphanConfigTmpCount = $script:OrphanConfigTmpCount
        CyclesCompleted = $script:CyclesCompleted
        SwitchesOk = $script:SwitchesOk
        SwitchesErr = $script:SwitchesErr
        FxSweepSwitches = $script:FxSweepSwitches
        ParamV2Updates = $script:ParamV2Updates
        PingPongTransitions = $script:PingPongTransitions
        TransitionComboSwitches = $script:TransitionComboSwitches
        BurstCount = $script:BurstCount
        BurstSwitches = $script:BurstSwitches
        UniqueFxCovered = $script:CoveredFx.Count
        TotalFxCatalog = $script:All98Fx.Count
        MissingFx = $missingFx
        FxHitCounts = $script:FxHitCounts
        TransitionKindsCovered = @($script:TransitionKindsCovered)
        ScaleModesCovered = @($script:ScaleModesCovered)
        FpsValuesCovered = @($script:FpsValuesCovered)
        RenderScalesCovered = @($script:RenderScalesCovered)
        UptimeMonotonicViolations = $script:UptimeMonotonicViolations
        MinFrames = $script:MinFramesSeen
        MaxFrames = $script:MaxFramesSeen
        StartSample = $first
        EndSample = $last
        SettledStaticChecks = @($script:SettledStaticChecks.ToArray())
        DeltaHandles = $deltaHandles
        DeltaGdiObjects = $deltaGdi
        DeltaUserObjects = $deltaUser
        DeltaThreads = $deltaThreads
        PrivateBytesMinMiB = $privMin
        PrivateBytesAvgMiB = $privAvg
        PrivateBytesMaxMiB = $privMax
        PrivateBytesEndMiB = $privEnd
        WorkingSetPrivateMinMiB = $wsPrivMin
        WorkingSetPrivateAvgMiB = $wsPrivAvg
        WorkingSetPrivateMaxMiB = $wsPrivMax
        WorkingSetPrivateEndMiB = $wsPrivEnd
        FailureCount = $script:Failures.Count
        Failures = $failureArr
        DaemonStderrTail = $stderrTail
        Samples = @($script:Samples.ToArray())
    }
    $summary = New-Object PSObject -Property $summaryMap

    if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
        $jsonDir = Split-Path -Parent $JsonOut
        if (-not [string]::IsNullOrWhiteSpace($jsonDir)) {
            New-Item -ItemType Directory -Force -Path $jsonDir | Out-Null
        }
        $summary | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $JsonOut -Encoding UTF8
    }

    $inv = [Globalization.CultureInfo]::InvariantCulture
    Write-Host "=== Phase 1 Stress Summary ==="
    Write-Host ([string]::Format($inv,
        "Elapsed={0}s ({1}m) | Cycles={2} | SwitchesOK={3} Err={4} | UniqueFX={5}/{6} | ParamV2={7} | PingPong={8} | TrCombos={9} | Bursts={10} ({11} sw)",
        [object[]]@($summary.ElapsedSec, $summary.ElapsedMin, $summary.CyclesCompleted, $summary.SwitchesOk, $summary.SwitchesErr,
        $summary.UniqueFxCovered, $summary.TotalFxCatalog, $summary.ParamV2Updates, $summary.PingPongTransitions,
        $summary.TransitionComboSwitches, $summary.BurstCount, $summary.BurstSwitches)))
    Write-Host ([string]::Format($inv,
        "Delta: Handles={0}, GDI={1}, USER={2}, Threads={3} | PrivMiB min/avg/max/end={4}/{5}/{6}/{7} | WSPrivMiB min/avg/max/end={8}/{9}/{10}/{11} | Frames={12}->{13}",
        [object[]]@($summary.DeltaHandles, $summary.DeltaGdiObjects, $summary.DeltaUserObjects, $summary.DeltaThreads,
        $summary.PrivateBytesMinMiB, $summary.PrivateBytesAvgMiB, $summary.PrivateBytesMaxMiB, $summary.PrivateBytesEndMiB,
        $summary.WorkingSetPrivateMinMiB, $summary.WorkingSetPrivateAvgMiB, $summary.WorkingSetPrivateMaxMiB, $summary.WorkingSetPrivateEndMiB,
        $summary.MinFrames, $summary.MaxFrames)))
    Write-Host ([string]::Format($inv,
        "Failures={0} | LingeringTestPids={1} | OrphanTmp={2} | ProductionDaemonsUntouched={3}",
        [object[]]@($summary.FailureCount, $summary.LingeringTestPids, $summary.OrphanConfigTmpCount, $summary.ProductionDaemonsUntouched)))

    if ($null -ne $fatalError) {
        throw $fatalError
    }
    if ($summary.LingeringTestPids -gt 0 -or -not $summary.ProductionDaemonsUntouched -or $summary.OrphanConfigTmpCount -gt 0) {
        throw "Hygiene violation: lingering=$($summary.LingeringTestPids), prodUntouched=$($summary.ProductionDaemonsUntouched), orphanTmp=$($summary.OrphanConfigTmpCount)"
    }
    if ($DurationMinutes -ge 10.0 -and $summary.UniqueFxCovered -lt 98) {
        throw "Incomplete FX coverage: $($summary.UniqueFxCovered)/98 (missing: $($missingFx -join ', '))"
    }
    if ($summary.FailureCount -gt 0 -or $summary.SwitchesErr -gt 0 -or $summary.UptimeMonotonicViolations -gt 0) {
        throw "Stress test detected errors: failures=$($summary.FailureCount), switchErr=$($summary.SwitchesErr), uptimeViolations=$($summary.UptimeMonotonicViolations)"
    }
}
