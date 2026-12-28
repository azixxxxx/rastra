[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",

    [ValidateRange(20, 14400)]
    [double]$DurationSeconds = 1800.0,

    [ValidateRange(5, 300)]
    [int]$SampleIntervalSec = 30,

    [ValidateRange(4, 60)]
    [int]$HoldSeconds = 22,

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

$script:TargetDurationSec = [double]$DurationSeconds
# Hard upper bound (--duration 2200 for standard 1800s soak; scales up for longer runs).
$script:DaemonDurationSec = [Math]::Max(2200, [int][Math]::Ceiling($script:TargetDurationSec) + 400)

# Adapt hold window and sample cadence cleanly for short smoke runs (< 180s) unless explicitly overridden.
$script:EffectiveHoldSec = if ($DurationSeconds -lt 180.0 -and -not $PSBoundParameters.ContainsKey("HoldSeconds")) {
    4
} else {
    $HoldSeconds
}
$script:EffectiveSampleSec = if ($DurationSeconds -lt 120.0 -and -not $PSBoundParameters.ContainsKey("SampleIntervalSec")) {
    10
} else {
    $SampleIntervalSec
}
$script:SweepIntervalSec = if ($script:EffectiveHoldSec -le 6) { 1.0 } else { 2.0 }

$runGuid = [Guid]::NewGuid().ToString("N")
$script:PipeShort = "rastra-stress-p4-$runGuid"
$script:PipeFull = "\\.\pipe\$($script:PipeShort)"
$script:TempRoot = Join-Path ([IO.Path]::GetTempPath()) "rastra-stress-p4-$runGuid"
$script:IsolatedAppData = Join-Path $script:TempRoot "appdata"
$script:IsolatedLocalAppData = Join-Path $script:TempRoot "localappdata"
$script:FixturesDir = Join-Path $script:TempRoot "fixtures"
$script:ConfigPath = Join-Path $script:IsolatedAppData "Rastra\config.json"

# Track ALL pre-existing rastra.exe processes so we NEVER touch production or sibling worktrees.
$script:PreExistingProd = @{}
$script:ForbiddenPids = @{}
$script:ActiveTrackedPids = @{}
$script:InitialRunKey = $null
$script:DaemonProcess = $null
$script:DaemonPid = 0
$script:DaemonStdoutTask = $null
$script:DaemonStderrTask = $null

$script:Samples = New-Object 'System.Collections.Generic.List[object]'
$script:SettledCheckpoints = New-Object 'System.Collections.Generic.List[object]'
$script:HoldRecords = New-Object 'System.Collections.Generic.List[object]'
$script:Failures = New-Object 'System.Collections.Generic.List[string]'

$script:CommandsOk = [int64]0
$script:CommandsErr = [int64]0
$script:IpcTimeouts = [int64]0
$script:LiveParamSweeps = [int64]0
$script:HoldsCompleted = [int64]0
$script:FrozenHolds = [int64]0
$script:AxisAHolds = [int64]0
$script:AxisBHolds = [int64]0
$script:CyclesCompleted = [int64]0
$script:LastUptimeMs = [int64]-1
$script:UptimeMonotonicViolations = [int64]0
$script:MinFramesSeen = [int64]-1
$script:MaxFramesSeen = [int64]0
$script:CurrentModeBucket = "init"
$script:CurrentPresetLabel = "init"
$script:OrphanConfigTmpCount = 0
$script:IpcReqSeq = [int64]100

$script:CoveredAxisAFx = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:CoveredAxisBShaders = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

# Axis A: 18 heaviest upgraded Modular SOTA FX + 14 upgraded Legacy & ALL 6 LIVE FX = 32 presets.
$script:ModularHeavy18 = @(
    "animated_ascii", "warpbloom", "ripple", "molten_metal", "vitrine", "glass_orb",
    "prism", "watercolor", "pixel_sort", "scanline", "topography", "smudge",
    "fluted_glass", "datamosh", "anaglyph_3d", "waves", "crystallize", "oil_paint"
)
$script:LegacyLive14 = @(
    "living_scene", "water_flow", "sunbeams", "breeze", "particles", "twinkle",
    "kaleidoscope", "halation", "bloom", "liquid_refraction", "gaussian_blur",
    "vhs", "glitch", "matrix_rain"
)
$script:AllAxisAPresets = @($script:ModularHeavy18 + $script:LegacyLive14)

if ($script:ModularHeavy18.Count -ne 18 -or $script:LegacyLive14.Count -ne 14 -or $script:AllAxisAPresets.Count -ne 32) {
    throw "Axis A preset catalog invariant broken: modular=$($script:ModularHeavy18.Count), legacy=$($script:LegacyLive14.Count)"
}

# Axis B: Canonical v2.4.0 built-in live shaders + SOTA FX composition at 2880x1800.
# Note: 'aurora' and 'nebula' exist verbatim in crates/bp-core/src/shader_catalog.rs;
# legacy names 'plasma' and 'wave' map to curated catalog equivalents 'solar_corona' and 'cyanotype_waves'
# plus additional high-cost shaders ('cobalt_ripple', 'borealis_ribbon', 'kinetic_grid', 'terracotta_dunes').
$script:AxisBCombos = @(
    @{ Shader = "aurora";           Fx = "warpbloom";      Label = "aurora+warpbloom" },
    @{ Shader = "solar_corona";     Fx = "prism";          Label = "solar_corona+prism" },
    @{ Shader = "nebula";           Fx = "animated_ascii"; Label = "nebula+animated_ascii" },
    @{ Shader = "cyanotype_waves";  Fx = "ripple";         Label = "cyanotype_waves+ripple" },
    @{ Shader = "cobalt_ripple";    Fx = "molten_metal";   Label = "cobalt_ripple+molten_metal" },
    @{ Shader = "borealis_ribbon";  Fx = "glass_orb";      Label = "borealis_ribbon+glass_orb" },
    @{ Shader = "kinetic_grid";     Fx = "fluted_glass";   Label = "kinetic_grid+fluted_glass" },
    @{ Shader = "terracotta_dunes"; Fx = "living_scene";   Label = "terracotta_dunes+living_scene" }
)

# Build deterministic interleaved 40-item playlist (4 Axis A items -> 1 Axis B item) so
# every 10-minute segment exercises Modular Heavyweights, Legacy/LIVE FX, AND Live Shader+FX composition.
$script:Playlist = New-Object 'System.Collections.Generic.List[object]'
$modIdx = 0
$legIdx = 0
$bIdx = 0
for ($slot = 0; $slot -lt 8; $slot++) {
    # 2 or 3 modular heavyweights per block
    $modTake = if ($slot -lt 2) { 3 } else { 2 }
    for ($m = 0; $m -lt $modTake -and $modIdx -lt $script:ModularHeavy18.Count; $m++) {
        $script:Playlist.Add([pscustomobject]@{
            Axis = "AxisA_Modular"
            SourceType = "photo"
            PhotoIndex = ($modIdx % 2)
            Shader = ""
            Fx = $script:ModularHeavy18[$modIdx]
            Label = "mod:$($script:ModularHeavy18[$modIdx])"
        })
        $modIdx++
    }
    # 1 or 2 legacy/LIVE FX per block
    $legTake = if ($slot -lt 2) { 1 } else { 2 }
    for ($l = 0; $l -lt $legTake -and $legIdx -lt $script:LegacyLive14.Count; $l++) {
        $script:Playlist.Add([pscustomobject]@{
            Axis = "AxisA_LegacyLive"
            SourceType = "photo"
            PhotoIndex = (($legIdx + 1) % 2)
            Shader = ""
            Fx = $script:LegacyLive14[$legIdx]
            Label = "leg:$($script:LegacyLive14[$legIdx])"
        })
        $legIdx++
    }
    # 1 Axis B live shader + SOTA FX composition per block
    if ($bIdx -lt $script:AxisBCombos.Count) {
        $bc = $script:AxisBCombos[$bIdx]
        $script:Playlist.Add([pscustomobject]@{
            Axis = "AxisB_ShaderFx"
            SourceType = "shader"
            PhotoIndex = 0
            Shader = $bc.Shader
            Fx = $bc.Fx
            Label = "shd:$($bc.Label)"
        })
        $bIdx++
    }
}
if ($script:Playlist.Count -ne 40) {
    throw "Playlist invariant broken: expected 40 items, got $($script:Playlist.Count)"
}

if (-not ("RastraStressPhase4.NativeHelper" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;

namespace RastraStressPhase4 {
    public static class NativeHelper {
        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

        public static string SendRawPipeFrame(string pipeShortName, byte[] payload, int timeoutMs) {
            using (var client = new NamedPipeClientStream(".", pipeShortName, PipeDirection.InOut, PipeOptions.Asynchronous)) {
                try {
                    client.Connect(timeoutMs);
                } catch (TimeoutException) {
                    return "__CONNECT_TIMEOUT__";
                }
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

function Format-Inv([double]$Value, [string]$Spec = "F3") {
    return $Value.ToString($Spec, [Globalization.CultureInfo]::InvariantCulture)
}

function ConvertTo-NativeArgument([string]$Value) {
    $escaped = [regex]::Replace($Value, '(\\*)"', '$1$1\"')
    $escaped = [regex]::Replace($escaped, '(\\+)$', '$1$1')
    return '"' + $escaped + '"'
}

function Get-RastraRunKeyValue {
    try {
        $props = Get-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Rastra' -ErrorAction SilentlyContinue
        if ($null -ne $props) {
            return [string]$props.Rastra
        }
    } catch {
        return ""
    }
    return ""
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
            $script:IpcTimeouts++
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
    $reply = [RastraStressPhase4.NativeHelper]::SendRawPipeFrame($script:PipeShort, $bytes, $TimeoutMs)
    if ($reply -eq "__CONNECT_TIMEOUT__" -or $reply -eq "__WRITE_TIMEOUT__" -or $reply -eq "__READ_TIMEOUT__") {
        $script:IpcTimeouts++
    }
    return $reply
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
    param([switch]$SilentRetry)
    $r = Invoke-RastraSync -Arguments @("status", "--socket", $script:PipeFull) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        if (-not $SilentRetry) { $script:CommandsErr++ }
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
    Assert-DaemonAlive
    $r = Invoke-RastraSync -Arguments @("metrics", "--socket", $script:PipeFull) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        $script:CommandsErr++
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
        $gdi = [int][RastraStressPhase4.NativeHelper]::GetGuiResources($proc.Handle, 0)
        $usr = [int][RastraStressPhase4.NativeHelper]::GetGuiResources($proc.Handle, 1)
        $frameCount = [int64]$metrics.frames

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
            CommandsOk = $script:CommandsOk
            CommandsErr = $script:CommandsErr
            LiveParamSweeps = $script:LiveParamSweeps
            HoldsCompleted = $script:HoldsCompleted
            FrozenHolds = $script:FrozenHolds
            ModeBucket = $ModeBucket
            Preset = $script:CurrentPresetLabel
            FrameCount = $frameCount
            Renderer = [string]$status.renderer
            FpsLimit = [int]$status.fps
            RenderScale = [math]::Round([double]$status.render_scale, 3)
            UptimeMs = [int64]$status.uptime_ms
            Phase = $PhaseNote
        }
        $script:Samples.Add($sample)

        $inv = [Globalization.CultureInfo]::InvariantCulture
        $line = [string]::Format($inv,
            "[{0,6:F1}s] Priv={1,6:F2}MiB WSPriv={2,6:F2}MiB WS={3,6:F2}MiB Hnd={4,4} GDI={5,3} USR={6,3} Thr={7,2} CPU={8,6:F2}s CmdOK={9} Swp={10} Hld={11} Frz={12} Fr={13} [{14}:{15}]",
            $sample.ElapsedSec, $sample.PrivateBytesMiB, $sample.WorkingSetPrivateMiB, $sample.WorkingSetMiB,
            $sample.HandleCount, $sample.GdiObjects, $sample.UserObjects, $sample.ThreadCount, $sample.CpuSec,
            $sample.CommandsOk, $sample.LiveParamSweeps, $sample.HoldsCompleted, $sample.FrozenHolds,
            $sample.FrameCount, $sample.ModeBucket, $sample.Preset)
        Write-Host $line

        if (-not [string]::IsNullOrWhiteSpace($CsvOut)) {
            $csvDir = Split-Path -Parent $CsvOut
            if (-not [string]::IsNullOrWhiteSpace($csvDir)) {
                New-Item -ItemType Directory -Force -Path $csvDir | Out-Null
            }
            $sample | Export-Csv -LiteralPath $CsvOut -NoTypeInformation -Append:($script:Samples.Count -gt 1)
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
        $NextSampleSec.Value = [Math]::Floor($SoakSw.Elapsed.TotalSeconds / $script:EffectiveSampleSec) * $script:EffectiveSampleSec + $script:EffectiveSampleSec
    }
}

function Compute-OlsLinearRegression {
    param([object[]]$Points)
    $n = $Points.Count
    if ($n -lt 2) {
        return [pscustomobject]@{
            Count = $n
            SlopeMiBPerMin = 0.0
            InterceptMiB = if ($n -eq 1) { [double]$Points[0].Y } else { 0.0 }
            RSquared = 0.0
            MeanMiB = if ($n -eq 1) { [double]$Points[0].Y } else { 0.0 }
            StdDevMiB = 0.0
        }
    }
    $sumX = 0.0
    $sumY = 0.0
    foreach ($pt in $Points) {
        $sumX += [double]$pt.X
        $sumY += [double]$pt.Y
    }
    $meanX = $sumX / $n
    $meanY = $sumY / $n
    $sxx = 0.0
    $syy = 0.0
    $sxy = 0.0
    foreach ($pt in $Points) {
        $dx = [double]$pt.X - $meanX
        $dy = [double]$pt.Y - $meanY
        $sxx += ($dx * $dx)
        $syy += ($dy * $dy)
        $sxy += ($dx * $dy)
    }
    $slope = if ($sxx -gt 0.0) { $sxy / $sxx } else { 0.0 }
    $intercept = $meanY - ($slope * $meanX)
    $r2 = if ($sxx -gt 0.0 -and $syy -gt 0.0) { ($sxy * $sxy) / ($sxx * $syy) } else { 0.0 }
    $sd = [math]::Sqrt($syy / $n)
    return [pscustomobject]@{
        Count = $n
        SlopeMiBPerMin = [math]::Round($slope, 4)
        InterceptMiB = [math]::Round($intercept, 3)
        RSquared = [math]::Round($r2, 4)
        MeanMiB = [math]::Round($meanY, 3)
        StdDevMiB = [math]::Round($sd, 3)
    }
}

function Initialize-FullRes2880Fixtures {
    New-Item -ItemType Directory -Force -Path $script:IsolatedAppData, $script:IsolatedLocalAppData, $script:FixturesDir | Out-Null

    $specs = @(
        @{ Name = "aurora_2880x1800.png"; Shader = "aurora"; Time = "2.5" },
        @{ Name = "nebula_2880x1800.png"; Shader = "nebula"; Time = "4.0" }
    )
    $paths = New-Object 'System.Collections.Generic.List[string]'
    foreach ($sp in $specs) {
        $outPath = Join-Path $script:FixturesDir $sp.Name
        $r = Invoke-RastraSync -Arguments @(
            "smoke-render", $sp.Shader, $outPath,
            "--width", "2880", "--height", "1800", "--time", $sp.Time
        ) -TimeoutMs 60000
        if ($r.TimedOut -or $r.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $outPath)) {
            throw "Failed to generate 2880x1800 fixture $($sp.Name): exit=$($r.ExitCode) err=$($r.Error) out=$($r.Output)"
        }
        $fi = Get-Item -LiteralPath $outPath
        if ($fi.Length -lt 51200) {
            throw "Generated 2880x1800 fixture $($sp.Name) unexpectedly small ($($fi.Length) bytes)"
        }
        Write-Host ("  Fixture ready: {0} ({1:F2} MiB, {2} ms)" -f $sp.Name, ($fi.Length / 1MB), $r.ElapsedMs)
        $paths.Add($outPath)
    }
    return ,$paths.ToArray()
}

function Invoke-SustainedHold {
    param(
        [Parameter(Mandatory = $true)][pscustomobject]$Item,
        [Parameter(Mandatory = $true)][string[]]$Photos,
        [Parameter(Mandatory = $true)][Diagnostics.Stopwatch]$SoakSw,
        [Parameter(Mandatory = $true)][ref]$NextSampleSec,
        [double]$MaxHoldSec
    )
    $script:CurrentModeBucket = $Item.Axis
    $script:CurrentPresetLabel = $Item.Label
    $target = if ($Item.SourceType -eq "photo") { $Photos[$Item.PhotoIndex] } else { $Item.Shader }

    # Apply target at native 2880x1800 (render_scale=1.0, fps=60) with animated FX parameters enabled.
    $playRes = Invoke-RastraSync -Arguments @(
        "play", $target, "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "1.0",
        "--fx", $Item.Fx,
        "--fx-chroma", "0.22",
        "--fx-grain", "0.14",
        "--fx-crt", "0.18",
        "--socket", $script:PipeFull
    ) -TimeoutMs $script:ClientTimeoutMs
    if ($playRes.TimedOut -or $playRes.ExitCode -ne 0) {
        $script:CommandsErr++
        $msg = "Hold apply failed for $($Item.Label) (target=$target, fx=$($Item.Fx)): exit=$($playRes.ExitCode) err=$($playRes.Error) out=$($playRes.Output)"
        $script:Failures.Add($msg)
        throw $msg
    }
    $script:CommandsOk++

    # Kick initial live v2 parameters (motion >= 0.65 + param_a/b/c + chroma/grain/crt) so every preset animates at 60 FPS.
    $script:IpcReqSeq++
    $initFxJson = "{`"v`":1,`"id`":$($script:IpcReqSeq),`"cmd`":`"set_params`",`"fps`":60,`"render_scale`":1.0,`"fx`":{`"motion`":0.68,`"param_a`":0.42,`"param_b`":0.58,`"param_c`":0.50,`"chroma_amount`":0.22,`"grain_amount`":0.14,`"crt_amount`":0.18}}"
    $initReply = Invoke-RawPipeJson -JsonLine $initFxJson -TimeoutMs 8000
    if ($initReply -notmatch '"ok"\s*:\s*true') {
        $script:CommandsErr++
        $msg = "Initial set_params failed for $($Item.Label): $initReply"
        $script:Failures.Add($msg)
        throw $msg
    }
    $script:CommandsOk++
    $script:LiveParamSweeps++

    # Allow 300ms settle before capturing hold baseline frame counter & verifying 60 FPS / render_scale=1.0.
    Start-Sleep -Milliseconds 300
    $stStart = Get-TestDaemonStatus
    if ([int]$stStart.fps -ne 60 -or [math]::Abs([double]$stStart.render_scale - 1.0) -gt 0.01) {
        $msg = "Hold config drift for $($Item.Label): expected fps=60 render_scale=1.0, got fps=$($stStart.fps) render_scale=$($stStart.render_scale)"
        $script:Failures.Add($msg)
        throw $msg
    }
    $mStart = Get-TestDaemonMetrics
    $startFrames = [int64]$mStart.frames
    $holdSw = [Diagnostics.Stopwatch]::StartNew()
    $sweepsInHold = 1
    $step = 0

    while ($holdSw.Elapsed.TotalSeconds -lt $MaxHoldSec) {
        $remainingHold = $MaxHoldSec - $holdSw.Elapsed.TotalSeconds
        $remainingSoak = $script:TargetDurationSec - $SoakSw.Elapsed.TotalSeconds
        if ($remainingSoak -le 0.0) { break }

        $sleepSec = [Math]::Min($script:SweepIntervalSec, [Math]::Min($remainingHold, $remainingSoak))
        if ($sleepSec -gt 0.05) {
            Start-Sleep -Milliseconds ([int][Math]::Round($sleepSec * 1000.0))
        }
        Assert-DaemonAlive

        if ($holdSw.Elapsed.TotalSeconds -lt ($MaxHoldSec - 0.15) -and $SoakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec) {
            $step++
            $phase = ($step * 0.75) + ($script:HoldsCompleted * 0.31)
            $pa = Format-Inv (0.50 + 0.40 * [Math]::Sin($phase)) "F3"
            $pb = Format-Inv (0.50 + 0.40 * [Math]::Cos($phase * 1.17)) "F3"
            $pc = Format-Inv (0.50 + 0.38 * [Math]::Sin($phase * 0.83 + 1.1)) "F3"
            $mot = Format-Inv (0.72 + 0.18 * [Math]::Cos($phase * 0.65)) "F3"
            $chr = Format-Inv (0.34 + 0.24 * [Math]::Sin($phase * 1.31)) "F3"
            $grn = Format-Inv (0.24 + 0.16 * [Math]::Cos($phase * 0.91)) "F3"
            $crt = Format-Inv (0.28 + 0.22 * [Math]::Sin($phase * 1.07 + 0.5)) "F3"

            $script:IpcReqSeq++
            $swJson = "{`"v`":1,`"id`":$($script:IpcReqSeq),`"cmd`":`"set_params`",`"fx`":{`"motion`":$mot,`"param_a`":$pa,`"param_b`":$pb,`"param_c`":$pc,`"chroma_amount`":$chr,`"grain_amount`":$grn,`"crt_amount`":$crt}}"
            $swReply = Invoke-RawPipeJson -JsonLine $swJson -TimeoutMs 8000
            if ($swReply -notmatch '"ok"\s*:\s*true') {
                $script:CommandsErr++
                $msg = "Live param sweep #$step failed for $($Item.Label): $swReply"
                $script:Failures.Add($msg)
                throw $msg
            }
            $script:CommandsOk++
            $script:LiveParamSweeps++
            $sweepsInHold++
        }

        Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "$($Item.Axis):$($Item.Label)"
    }

    $holdSw.Stop()
    $holdElapsed = [math]::Max(0.05, $holdSw.Elapsed.TotalSeconds)
    $mEnd = Get-TestDaemonMetrics
    $endFrames = [int64]$mEnd.frames
    $deltaFrames = $endFrames - $startFrames
    $effFps = [math]::Round($deltaFrames / $holdElapsed, 2)

    $script:HoldsCompleted++
    if ($Item.SourceType -eq "photo") {
        $script:AxisAHolds++
        [void]$script:CoveredAxisAFx.Add($Item.Fx)
    } else {
        $script:AxisBHolds++
        [void]$script:CoveredAxisBShaders.Add($Item.Shader)
    }

    if ($deltaFrames -le 0) {
        $script:FrozenHolds++
        $fMsg = "FROZEN HOLD: $($Item.Label) had deltaFrames=$deltaFrames over $(Format-Inv $holdElapsed 'F2')s (start=$startFrames, end=$endFrames)"
        $script:Failures.Add($fMsg)
        Write-Warning $fMsg
    }

    $script:HoldRecords.Add([pscustomobject]@{
        Index = $script:HoldsCompleted
        Axis = $Item.Axis
        Label = $Item.Label
        Fx = $Item.Fx
        Shader = $Item.Shader
        HoldSec = [math]::Round($holdElapsed, 2)
        StartFrames = $startFrames
        EndFrames = $endFrames
        DeltaFrames = $deltaFrames
        EffectiveFps = $effFps
        ParamSweeps = $sweepsInHold
        Frozen = ($deltaFrames -le 0)
    })
}

function Invoke-AxisC-SettledStaticCheckpoint {
    param(
        [Parameter(Mandatory = $true)][string]$CheckpointLabel,
        [Parameter(Mandatory = $true)][string]$PhotoPath,
        [Diagnostics.Stopwatch]$SoakSw = $null,
        [int]$SettleWaitSec = 6
    )
    $script:CurrentModeBucket = "settled_static_checkpoint"
    $script:CurrentPresetLabel = $CheckpointLabel

    $script:IpcReqSeq++
    $trReply = Invoke-RawPipeJson -JsonLine "{`"v`":1,`"id`":$($script:IpcReqSeq),`"cmd`":`"transition`",`"transition`":`"none`",`"transition_ms`":0,`"pause_flywheel_ms`":0}" -TimeoutMs 8000
    if ($trReply -notmatch '"ok"\s*:\s*true') {
        $script:CommandsErr++
        $msg = "Axis C transition=none failed ($CheckpointLabel): $trReply"
        $script:Failures.Add($msg)
        throw $msg
    }
    $script:CommandsOk++

    $r = Invoke-RastraSync -Arguments @(
        "play", $PhotoPath, "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "1.0",
        "--fx", "none", "--socket", $script:PipeFull
    ) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        $script:CommandsErr++
        $msg = "Axis C static switch failed ($CheckpointLabel): exit=$($r.ExitCode) err=$($r.Error)"
        $script:Failures.Add($msg)
        throw $msg
    }
    $script:CommandsOk++

    # Wait >= 5s past 2000ms D3D11 shared-device grace period + WARP static DComp settle & working-set trim.
    Start-Sleep -Seconds $SettleWaitSec
    $sampleSec = if ($null -ne $SoakSw) { $SoakSw.Elapsed.TotalSeconds } else { 0.0 }
    $sample = Measure-TelemetrySample -ElapsedSec $sampleSec -ModeBucket "settled_static_checkpoint" -PhaseNote $CheckpointLabel
    if ($sample.Renderer -ne "image") {
        $msg = "Axis C settled-static ($CheckpointLabel) expected renderer='image', got '$($sample.Renderer)'"
        $script:Failures.Add($msg)
        throw $msg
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
    $script:SettledCheckpoints.Add($entry)
    Write-Host ("  >>> AXIS C SETTLED STATIC [{0}] @ {1}s: Priv={2} MiB, WSPriv={3} MiB, WS={4} MiB, Hnd={5}, GDI={6}, USR={7}, Thr={8}" -f `
        $entry.Checkpoint, $entry.ElapsedSec, $entry.PrivateBytesMiB, $entry.WorkingSetPrivateMiB,
        $entry.WorkingSetMiB, $entry.HandleCount, $entry.GdiObjects, $entry.UserObjects, $entry.ThreadCount)
    return $entry
}

# ==============================================================================
# MAIN EXECUTION
# ==============================================================================
Write-Host "=== Rastra Windows 11 Aggressive Stress Test Phase 4 (2880x1800 Heavy SOTA FX Soak) ==="
Write-Host "Binary         : $($script:Binary)"
Write-Host "Target Duration: $($script:TargetDurationSec) s ($([math]::Round($script:TargetDurationSec / 60.0, 2)) min) | Hold=$($script:EffectiveHoldSec)s | Sample=$($script:EffectiveSampleSec)s | Sweep=$($script:SweepIntervalSec)s"
Write-Host "Isolated Pipe  : $($script:PipeFull)"
Write-Host "Isolated Root  : $($script:TempRoot)"
Write-Host "Playlist       : $($script:Playlist.Count) items (18 modular heavyweights + 14 legacy/LIVE FX + 8 live shader+FX compositions)"
Write-Host "Host Mode      : RASTRA_TEST_OFFSCREEN_HOST=1 (production daemon, Progman & Run key strictly untouched)"

$script:InitialRunKey = Get-RastraRunKeyValue
Write-Host "HKCU Run Key   : $($script:InitialRunKey)"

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
$fatalError = $null
$baselineSettled = $null
$tempRootRemoved = $false
$runKeyUntouched = $true
$prodUntouched = $true

# Periodic Axis C checkpoints: trigger just past 10m (602s) and 20m (1202s) so the
# 600s and 1200s active telemetry samples fire first, guaranteeing >= 60 active samples at 30s cadence.
$checkpointTimes = if ($script:TargetDurationSec -ge 600.0) {
    @(
        @{ Label = "settled_10m"; TargetSec = [math]::Round(($script:TargetDurationSec / 3.0) + 2.0, 1); Done = $false; PhotoIdx = 0 },
        @{ Label = "settled_20m"; TargetSec = [math]::Round((($script:TargetDurationSec * 2.0) / 3.0) + 2.0, 1); Done = $false; PhotoIdx = 1 }
    )
} else {
    @()
}

try {
    Write-Host "Pre-generating two 2880x1800 PNG wallpapers in $($script:FixturesDir)..."
    $photos = Initialize-FullRes2880Fixtures

    # Launch isolated test daemon with hard --duration upper bound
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
    Write-Host "Isolated test daemon started: PID=$($script:DaemonPid) (--duration $($script:DaemonDurationSec))"

    # Wait for IPC readiness
    $ready = $false
    $readyDeadline = [DateTime]::UtcNow.AddSeconds(20)
    while ([DateTime]::UtcNow -lt $readyDeadline) {
        Assert-DaemonAlive
        try {
            $st = Get-TestDaemonStatus -SilentRetry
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

    # Disable test daemon tray icon immediately so user's taskbar stays clean
    $trayReply = Invoke-RawPipeJson -JsonLine '{"v":1,"id":1,"cmd":"tray","tray":false}' -TimeoutMs 5000
    if ($trayReply -notmatch '"ok"\s*:\s*true') {
        Write-Warning "Failed to disable test daemon tray icon: $trayReply"
    }

    # Capture t=0s baseline settled static 2880x1800 telemetry BEFORE starting soak clock
    Write-Host "Capturing t=0s baseline settled static 2880x1800 telemetry (6s settle)..."
    $baselineSettled = Invoke-AxisC-SettledStaticCheckpoint -CheckpointLabel "baseline_t0" -PhotoPath $photos[0] -SoakSw $null -SettleWaitSec 6

    $soakSw = [Diagnostics.Stopwatch]::StartNew()
    $nextSampleSec = [double]$script:EffectiveSampleSec
    $cursor = 0

    while ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec) {
        # Check periodic Axis C settled-static checkpoints (t ≈ 10m, 20m)
        foreach ($cp in $checkpointTimes) {
            if (-not $cp.Done -and $soakSw.Elapsed.TotalSeconds -ge $cp.TargetSec) {
                Maybe-SampleTelemetry -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec) -PhaseNote "pre-$($cp.Label)"
                [void](Invoke-AxisC-SettledStaticCheckpoint -CheckpointLabel $cp.Label -PhotoPath $photos[$cp.PhotoIdx] -SoakSw $soakSw -SettleWaitSec 6)
                $cp.Done = $true
            }
        }
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        $item = $script:Playlist[$cursor % $script:Playlist.Count]
        $cursor++
        if (($cursor % $script:Playlist.Count) -eq 0) {
            $script:CyclesCompleted++
        }

        $remain = $script:TargetDurationSec - $soakSw.Elapsed.TotalSeconds
        $thisHold = [Math]::Min([double]$script:EffectiveHoldSec, [Math]::Max(3.0, $remain))
        Invoke-SustainedHold -Item $item -Photos $photos -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec) -MaxHoldSec $thisHold
    }

    # Capture final active sample if due before transitioning to final Axis C settled checkpoint
    Maybe-SampleTelemetry -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec) -PhaseNote "end-active"

    # Final Axis C settled-static checkpoint at t ≈ 30m (end of soak)
    [void](Invoke-AxisC-SettledStaticCheckpoint -CheckpointLabel "settled_30m_end" -PhotoPath $photos[0] -SoakSw $soakSw -SettleWaitSec 6)
} catch {
    $fatalError = $_
    Write-Error "FATAL STRESS FAILURE: $($_.Exception.Message)"
} finally {
    if ($null -ne $soakSw) { $soakSw.Stop() }

    # Graceful daemon shutdown via `rastra.exe stop --socket ...`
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

    $daemonStdout = ""
    if ($null -ne $script:DaemonStdoutTask) {
        try { if ($script:DaemonStdoutTask.Wait(2000)) { $daemonStdout = $script:DaemonStdoutTask.Result } } catch {}
    }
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

    # Guarantee 0 lingering active tracked test PIDs (PID + ProcessName + StartTime.Ticks verified)
    $lingering = @()
    foreach ($tpid in @($script:ActiveTrackedPids.Keys)) {
        if (-not (Stop-TrackedProcessTree -ProcessId ([int]$tpid) -WaitMs 3000)) {
            $lingering += [int]$tpid
        }
    }

    # Verify every pre-existing production rastra daemon is still alive & untouched
    foreach ($kv in $script:PreExistingProd.GetEnumerator()) {
        $p = Get-Process -Id ([int]$kv.Key) -ErrorAction SilentlyContinue
        try {
            $aliveAndSame = $false
            if ($null -ne $p) {
                try {
                    if ($p.ProcessName -eq "rastra" -and $p.StartTime.Ticks -eq [int64]$kv.Value) {
                        $aliveAndSame = $true
                    }
                } catch {
                    $aliveAndSame = $false
                }
            }
            if (-not $aliveAndSame) {
                $prodUntouched = $false
                Write-Warning "Pre-existing production rastra PID $($kv.Key) state changed or exited!"
            }
        } finally {
            if ($null -ne $p) { $p.Dispose() }
        }
    }

    # Verify HKCU Run key is untouched
    $finalRunKey = Get-RastraRunKeyValue
    if ($finalRunKey -ne $script:InitialRunKey) {
        $runKeyUntouched = $false
        Write-Warning "HKCU Run key changed: initial='$($script:InitialRunKey)' final='$finalRunKey'"
    }

    # Check orphan config .tmp files before removing temp root
    $cfgDir = Split-Path -Parent $script:ConfigPath
    if (Test-Path -LiteralPath $cfgDir) {
        $orphans = @(Get-ChildItem -LiteralPath $cfgDir -Filter "*.tmp" -File -ErrorAction SilentlyContinue)
        $script:OrphanConfigTmpCount = $orphans.Count
    }

    # Remove temp root unless -KeepTemp
    if (-not $KeepTemp -and (Test-Path -LiteralPath $script:TempRoot)) {
        $lastRmErr = ""
        for ($rm = 0; $rm -lt 5; $rm++) {
            try {
                Remove-Item -LiteralPath $script:TempRoot -Recurse -Force -ErrorAction Stop
                break
            } catch {
                $lastRmErr = $_.Exception.Message
                Start-Sleep -Milliseconds 250
            }
        }
        $tempRootRemoved = -not (Test-Path -LiteralPath $script:TempRoot)
        if (-not $tempRootRemoved) {
            $rmMsg = "Failed to remove isolated TempRoot '$($script:TempRoot)' after 5 attempts: $lastRmErr"
            Write-Warning $rmMsg
            $script:Failures.Add($rmMsg)
        }
    } elseif ($KeepTemp) {
        $tempRootRemoved = $false
    } else {
        $tempRootRemoved = $true
    }

    # Compute OLS linear regression on active samples (ModeBucket -like "Axis*")
    $activeSamples = @($script:Samples | Where-Object { $_.ModeBucket -like "Axis*" })
    $olsPoints = @($activeSamples | ForEach-Object {
        [pscustomobject]@{ X = ([double]$_.ElapsedSec / 60.0); Y = [double]$_.PrivateBytesMiB }
    })
    $ols = Compute-OlsLinearRegression -Points $olsPoints

    $elapsedFinal = if ($null -ne $soakSw) { [math]::Round([double]$soakSw.Elapsed.TotalSeconds, 2) } else { 0.0 }
    $elapsedMin = [math]::Round($elapsedFinal / 60.0, 2)

    $allPriv = @($script:Samples | ForEach-Object { [double]$_.PrivateBytesMiB })
    $actPriv = @($activeSamples | ForEach-Object { [double]$_.PrivateBytesMiB })
    $actWsPriv = @($activeSamples | Where-Object { [double]$_.WorkingSetPrivateMiB -ge 0.0 } | ForEach-Object { [double]$_.WorkingSetPrivateMiB })
    $allHnd = @($script:Samples | ForEach-Object { [int]$_.HandleCount })
    $allGdi = @($script:Samples | ForEach-Object { [int]$_.GdiObjects })
    $allUsr = @($script:Samples | ForEach-Object { [int]$_.UserObjects })
    $allThr = @($script:Samples | ForEach-Object { [int]$_.ThreadCount })

    $actPrivStats = if ($actPriv.Count -gt 0) { $actPriv | Measure-Object -Minimum -Maximum -Average } else { $null }
    $actWsPrivStats = if ($actWsPriv.Count -gt 0) { $actWsPriv | Measure-Object -Minimum -Maximum -Average } else { $null }
    $hndStats = if ($allHnd.Count -gt 0) { $allHnd | Measure-Object -Minimum -Maximum -Average } else { $null }
    $fpsVals = @($script:HoldRecords | ForEach-Object { [double]$_.EffectiveFps })
    $fpsStats = if ($fpsVals.Count -gt 0) { $fpsVals | Measure-Object -Minimum -Maximum -Average } else { $null }

    # Compare final settled checkpoint against t=0 baseline settled checkpoint
    $endSettled = if ($script:SettledCheckpoints.Count -ge 2) {
        $script:SettledCheckpoints[$script:SettledCheckpoints.Count - 1]
    } else {
        $null
    }
    $deltaHandles = if ($null -ne $baselineSettled -and $null -ne $endSettled) { [int]$endSettled.HandleCount - [int]$baselineSettled.HandleCount } else { 0 }
    $deltaGdi = if ($null -ne $baselineSettled -and $null -ne $endSettled) { [int]$endSettled.GdiObjects - [int]$baselineSettled.GdiObjects } else { 0 }
    $deltaUser = if ($null -ne $baselineSettled -and $null -ne $endSettled) { [int]$endSettled.UserObjects - [int]$baselineSettled.UserObjects } else { 0 }
    $deltaThreads = if ($null -ne $baselineSettled -and $null -ne $endSettled) { [int]$endSettled.ThreadCount - [int]$baselineSettled.ThreadCount } else { 0 }

    $maxSettledWsPriv = -1.0
    $postSoakSettledCount = 0
    $settledWsPrivMissingCount = 0
    foreach ($sc in $script:SettledCheckpoints) {
        if ($sc.Checkpoint -ne "baseline_t0") {
            $postSoakSettledCount++
            $wsVal = [double]$sc.WorkingSetPrivateMiB
            if ($wsVal -lt 0.0) {
                $settledWsPrivMissingCount++
            } elseif ($wsVal -gt $maxSettledWsPriv) {
                $maxSettledWsPriv = $wsVal
            }
        }
    }

    $stderrTail = if ($null -ne $daemonStderr -and $daemonStderr.Length -gt 2500) {
        $daemonStderr.Substring($daemonStderr.Length - 2500)
    } else {
        [string]$daemonStderr
    }
    $unexpectedStderrLines = @()
    if (-not [string]::IsNullOrWhiteSpace($daemonStderr)) {
        foreach ($sline in ($daemonStderr -split "`r?`n")) {
            $trimmed = $sline.Trim()
            if (-not [string]::IsNullOrWhiteSpace($trimmed) -and $trimmed -notmatch 'skipping transition capture across device generations') {
                $unexpectedStderrLines += $trimmed
            }
        }
    }

    $missingAxisA = @()
    foreach ($fx in $script:AllAxisAPresets) {
        if (-not $script:CoveredAxisAFx.Contains($fx)) { $missingAxisA += $fx }
    }
    $missingAxisB = @()
    foreach ($bc in $script:AxisBCombos) {
        if (-not $script:CoveredAxisBShaders.Contains($bc.Shader)) { $missingAxisB += $bc.Shader }
    }

    $summaryMap = [ordered]@{
        CompletedUtc = [DateTime]::UtcNow.ToString("o")
        HostMode = "RASTRA_TEST_OFFSCREEN_HOST=1"
        Resolution = "2880x1800"
        RenderScale = 1.0
        FpsTarget = 60
        ElapsedSec = $elapsedFinal
        ElapsedMin = $elapsedMin
        TargetDurationSec = $script:TargetDurationSec
        HoldSeconds = $script:EffectiveHoldSec
        SampleIntervalSec = $script:EffectiveSampleSec
        DaemonPid = $script:DaemonPid
        DaemonDurationArg = $script:DaemonDurationSec
        ProductionDaemonsUntouched = $prodUntouched
        RunKeyUntouched = $runKeyUntouched
        LingeringTestPids = $lingering.Count
        TempRootRemoved = $tempRootRemoved
        OrphanConfigTmpCount = $script:OrphanConfigTmpCount
        CyclesCompleted = $script:CyclesCompleted
        HoldsCompleted = $script:HoldsCompleted
        AxisAHolds = $script:AxisAHolds
        AxisBHolds = $script:AxisBHolds
        FrozenHolds = $script:FrozenHolds
        CommandsOk = $script:CommandsOk
        CommandsErr = $script:CommandsErr
        IpcTimeouts = $script:IpcTimeouts
        LiveParamSweeps = $script:LiveParamSweeps
        UniqueAxisAFxCovered = $script:CoveredAxisAFx.Count
        TotalAxisACatalog = $script:AllAxisAPresets.Count
        MissingAxisAFx = $missingAxisA
        UniqueAxisBShadersCovered = $script:CoveredAxisBShaders.Count
        TotalAxisBCatalog = $script:AxisBCombos.Count
        MissingAxisBShaders = $missingAxisB
        UptimeMonotonicViolations = $script:UptimeMonotonicViolations
        MinFrames = $script:MinFramesSeen
        MaxFrames = $script:MaxFramesSeen
        TotalSampleCount = $script:Samples.Count
        ActiveSampleCount = $activeSamples.Count
        OlsActivePrivateBytes = $ols
        ActivePrivateBytesMinMiB = if ($null -ne $actPrivStats) { [math]::Round([double]$actPrivStats.Minimum, 3) } else { 0.0 }
        ActivePrivateBytesAvgMiB = if ($null -ne $actPrivStats) { [math]::Round([double]$actPrivStats.Average, 3) } else { 0.0 }
        ActivePrivateBytesMaxMiB = if ($null -ne $actPrivStats) { [math]::Round([double]$actPrivStats.Maximum, 3) } else { 0.0 }
        ActiveWsPrivateMinMiB = if ($null -ne $actWsPrivStats) { [math]::Round([double]$actWsPrivStats.Minimum, 3) } else { 0.0 }
        ActiveWsPrivateAvgMiB = if ($null -ne $actWsPrivStats) { [math]::Round([double]$actWsPrivStats.Average, 3) } else { 0.0 }
        ActiveWsPrivateMaxMiB = if ($null -ne $actWsPrivStats) { [math]::Round([double]$actWsPrivStats.Maximum, 3) } else { 0.0 }
        EffectiveFpsMin = if ($null -ne $fpsStats) { [math]::Round([double]$fpsStats.Minimum, 2) } else { 0.0 }
        EffectiveFpsAvg = if ($null -ne $fpsStats) { [math]::Round([double]$fpsStats.Average, 2) } else { 0.0 }
        EffectiveFpsMax = if ($null -ne $fpsStats) { [math]::Round([double]$fpsStats.Maximum, 2) } else { 0.0 }
        HandleCountMin = if ($null -ne $hndStats) { [int]$hndStats.Minimum } else { 0 }
        HandleCountMax = if ($null -ne $hndStats) { [int]$hndStats.Maximum } else { 0 }
        GdiObjectsRange = if ($allGdi.Count -gt 0) { "$(($allGdi | Measure-Object -Minimum).Minimum)..$(($allGdi | Measure-Object -Maximum).Maximum)" } else { "0..0" }
        UserObjectsRange = if ($allUsr.Count -gt 0) { "$(($allUsr | Measure-Object -Minimum).Minimum)..$(($allUsr | Measure-Object -Maximum).Maximum)" } else { "0..0" }
        ThreadCountRange = if ($allThr.Count -gt 0) { "$(($allThr | Measure-Object -Minimum).Minimum)..$(($allThr | Measure-Object -Maximum).Maximum)" } else { "0..0" }
        MaxPostSoakSettledWsPrivateMiB = $maxSettledWsPriv
        PostSoakSettledCount = $postSoakSettledCount
        SettledWsPrivMissingCount = $settledWsPrivMissingCount
        UnexpectedDaemonStderrCount = $unexpectedStderrLines.Count
        DeltaSettledHandles = $deltaHandles
        DeltaSettledGdiObjects = $deltaGdi
        DeltaSettledUserObjects = $deltaUser
        DeltaSettledThreads = $deltaThreads
        BaselineSettled = $baselineSettled
        SettledCheckpoints = @($script:SettledCheckpoints.ToArray())
        HoldRecords = @($script:HoldRecords.ToArray())
        FailureCount = $script:Failures.Count
        Failures = @($script:Failures.ToArray())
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
    Write-Host "=== Phase 4 Stress Summary (2880x1800 Heavy SOTA FX Soak) ==="
    Write-Host ([string]::Format($inv,
        "Elapsed={0}s ({1}m) | Holds={2} (AxisA={3}, AxisB={4}, Frozen={5}) | CmdOK={6} Err={7} Timeouts={8} | LiveSweeps={9}",
        [object[]]@($summary.ElapsedSec, $summary.ElapsedMin, $summary.HoldsCompleted, $summary.AxisAHolds, $summary.AxisBHolds,
        $summary.FrozenHolds, $summary.CommandsOk, $summary.CommandsErr, $summary.IpcTimeouts, $summary.LiveParamSweeps)))
    Write-Host ([string]::Format($inv,
        "Coverage: AxisA={0}/{1} FX, AxisB={2}/{3} Shaders | EffFPS min/avg/max={4}/{5}/{6} | Frames={7}->{8}",
        [object[]]@($summary.UniqueAxisAFxCovered, $summary.TotalAxisACatalog, $summary.UniqueAxisBShadersCovered,
        $summary.TotalAxisBCatalog, $summary.EffectiveFpsMin, $summary.EffectiveFpsAvg, $summary.EffectiveFpsMax,
        $summary.MinFrames, $summary.MaxFrames)))
    Write-Host ([string]::Format($inv,
        "Active PrivMiB min/avg/max={0}/{1}/{2} | OLS Slope={3} MiB/min (R2={4}, n={5}) | MaxSettledWSPriv={6} MiB",
        [object[]]@($summary.ActivePrivateBytesMinMiB, $summary.ActivePrivateBytesAvgMiB, $summary.ActivePrivateBytesMaxMiB,
        $ols.SlopeMiBPerMin, $ols.RSquared, $ols.Count, $summary.MaxPostSoakSettledWsPrivateMiB)))
    Write-Host ([string]::Format($inv,
        "Settled Delta (End-t0): Hnd={0}, GDI={1}, USR={2}, Thr={3} | Ranges: Hnd={4}..{5}, GDI={6}, USR={7}, Thr={8}",
        [object[]]@($summary.DeltaSettledHandles, $summary.DeltaSettledGdiObjects, $summary.DeltaSettledUserObjects,
        $summary.DeltaSettledThreads, $summary.HandleCountMin, $summary.HandleCountMax, $summary.GdiObjectsRange,
        $summary.UserObjectsRange, $summary.ThreadCountRange)))
    Write-Host ([string]::Format($inv,
        "Hygiene: Failures={0} | LingeringTestPids={1} | TempRemoved={2} | OrphanTmp={3} | ProdUntouched={4} | RunKeyUntouched={5}",
        [object[]]@($summary.FailureCount, $summary.LingeringTestPids, $summary.TempRootRemoved,
        $summary.OrphanConfigTmpCount, $summary.ProductionDaemonsUntouched, $summary.RunKeyUntouched)))

    if ($null -ne $fatalError) {
        throw $fatalError
    }
    if ($summary.LingeringTestPids -gt 0 -or -not $summary.ProductionDaemonsUntouched -or -not $summary.RunKeyUntouched -or $summary.OrphanConfigTmpCount -gt 0 -or (-not $KeepTemp -and -not $summary.TempRootRemoved)) {
        throw "Hygiene violation: lingering=$($summary.LingeringTestPids), prodUntouched=$($summary.ProductionDaemonsUntouched), runKeyUntouched=$($summary.RunKeyUntouched), orphanTmp=$($summary.OrphanConfigTmpCount), tempRemoved=$($summary.TempRootRemoved)"
    }
    if ($summary.FailureCount -gt 0 -or $summary.CommandsErr -gt 0 -or $summary.IpcTimeouts -gt 0 -or $summary.FrozenHolds -gt 0 -or $summary.UptimeMonotonicViolations -gt 0) {
        throw "Stress test detected errors: failures=$($summary.FailureCount), cmdErr=$($summary.CommandsErr), timeouts=$($summary.IpcTimeouts), frozenHolds=$($summary.FrozenHolds), uptimeViolations=$($summary.UptimeMonotonicViolations)"
    }
    if ($summary.PostSoakSettledCount -eq 0 -or $summary.SettledWsPrivMissingCount -gt 0 -or $summary.MaxPostSoakSettledWsPrivateMiB -lt 0.0) {
        throw "Settled static WorkingSetPrivate measurement missing or failed: count=$($summary.PostSoakSettledCount), missing=$($summary.SettledWsPrivMissingCount)"
    }
    if ($summary.MaxPostSoakSettledWsPrivateMiB -gt 15.0) {
        throw "Settled static WorkingSetPrivate exceeded 15 MiB budget: $($summary.MaxPostSoakSettledWsPrivateMiB) MiB"
    }
    if ($summary.UnexpectedDaemonStderrCount -gt 0) {
        throw "Unexpected daemon stderr lines detected ($($summary.UnexpectedDaemonStderrCount)): $($summary.DaemonStderrTail)"
    }
    if ([Math]::Abs($summary.DeltaSettledHandles) -gt 64 -or [Math]::Abs($summary.DeltaSettledGdiObjects) -gt 4 -or [Math]::Abs($summary.DeltaSettledUserObjects) -gt 4 -or [Math]::Abs($summary.DeltaSettledThreads) -gt 4) {
        throw "Settled resource delta exceeded budget: Hnd=$($summary.DeltaSettledHandles) (max 64), GDI=$($summary.DeltaSettledGdiObjects), USER=$($summary.DeltaSettledUserObjects), Thr=$($summary.DeltaSettledThreads)"
    }
    if ($script:TargetDurationSec -ge 300.0 -and $ols.SlopeMiBPerMin -gt 0.50) {
        throw "Active PrivateBytes OLS slope exceeded +0.50 MiB/min budget: $($ols.SlopeMiBPerMin) MiB/min"
    }
    if ($script:TargetDurationSec -ge 1800.0) {
        if ($summary.ElapsedSec -lt 1800.0) {
            throw "Soak duration below 1800s target: $($summary.ElapsedSec)s"
        }
        if ($summary.ActiveSampleCount -lt 60) {
            throw "Active telemetry sample count below 60: $($summary.ActiveSampleCount)"
        }
        if ($summary.UniqueAxisAFxCovered -lt $summary.TotalAxisACatalog -or $summary.UniqueAxisBShadersCovered -lt $summary.TotalAxisBCatalog) {
            throw "Incomplete full-soak coverage: AxisA=$($summary.UniqueAxisAFxCovered)/$($summary.TotalAxisACatalog) AxisB=$($summary.UniqueAxisBShadersCovered)/$($summary.TotalAxisBCatalog)"
        }
    }
}
