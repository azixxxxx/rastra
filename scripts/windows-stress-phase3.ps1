[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",

    [ValidateRange(0.25, 240.0)]
    [double]$DurationMinutes = 30.0,

    [ValidateRange(5, 300)]
    [int]$SampleIntervalSec = 30,

    [ValidateRange(2000, 60000)]
    [int]$ClientTimeoutMs = 15000,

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
    [Math]::Max(1900, [int][Math]::Ceiling($script:TargetDurationSec) + 180)
} else {
    [Math]::Max(180, [int][Math]::Ceiling($script:TargetDurationSec) + 120)
}

$runTag = "$([Diagnostics.Process]::GetCurrentProcess().Id)-$([Guid]::NewGuid().ToString('N').Substring(0, 8))"
$script:PipeShort = "rastra-stress-p3-$runTag"
$script:PipeFull = "\\.\pipe\$($script:PipeShort)"
$script:TempRoot = Join-Path ([IO.Path]::GetTempPath()) "rastra-stress-p3-$runTag"
$script:IsolatedAppData = Join-Path $script:TempRoot "appdata"
$script:IsolatedLocalAppData = Join-Path $script:TempRoot "localappdata"
$script:FixturesDir = Join-Path $script:TempRoot "fixtures"
$script:ConfigPath = Join-Path $script:IsolatedAppData "Rastra\config.json"
$script:CacheProbePath = Join-Path $script:IsolatedLocalAppData "Rastra\cache-probe.dat"

$script:PreExistingRastra = @{}
$script:ActiveTrackedPids = @{}
$script:DaemonProcess = $null
$script:DaemonPid = 0
$script:DaemonStdoutTask = $null
$script:DaemonStderrTask = $null
$script:SupervisorHwnd = [IntPtr]::Zero
$script:LockTorturer = $null

$script:Samples = New-Object 'System.Collections.Generic.List[object]'
$script:Failures = New-Object 'System.Collections.Generic.List[string]'
$script:IpcSuccess = [int64]0
$script:IpcBusyTransient = [int64]0
$script:IpcConfigCasRetry = [int64]0
$script:ConfigLockRetryExhausted = [int64]0
$script:IpcErrors = [int64]0
$script:OrphanConfigTmpCount = 0
$script:RollbacksVerified = [int64]0
$script:PipeFuzzSent = [int64]0
$script:PipeFuzzRejected = [int64]0
$script:MutexBusyVerified = [int64]0
$script:ConfigValidations = [int64]0
$script:DisplayMsgsSent = [int64]0
$script:PauseResumeCycles = [int64]0
$script:ParamSwitches = [int64]0
$script:CyclesCompleted = [int64]0
$script:LastUptimeMs = [int64]-1
$script:UptimeMonotonicViolations = [int64]0
$script:MaxFramesSeen = [int64]0
$script:MinFramesSeen = [int64]-1
$script:CacheAtomicOps = [int64]0
$script:CacheAtomicErrors = [int64]0

if (-not ("RastraStressPhase3.NativeHelper" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

namespace RastraStressPhase3 {
    public static class NativeHelper {
        public const uint WM_DISPLAYCHANGE = 0x007E;
        public const uint WM_DPICHANGED = 0x02E0;
        public const uint SMTO_ABORTIFHUNG = 0x0002;

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT {
            public int Left;
            public int Top;
            public int Right;
            public int Bottom;
        }

        public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        public static extern int GetClassNameW(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

        [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
        public static extern uint RegisterWindowMessageW(string lpString);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern IntPtr SendMessageTimeoutW(
            IntPtr hWnd, uint msg, IntPtr wParam, ref RECT lParam,
            uint fuFlags, uint uTimeout, out IntPtr lpdwResult);

        public static IntPtr FindSupervisorWindow(uint targetPid) {
            IntPtr found = IntPtr.Zero;
            StringBuilder cls = new StringBuilder(64);
            EnumWindows(delegate(IntPtr hWnd, IntPtr lParam) {
                uint pid = 0;
                GetWindowThreadProcessId(hWnd, out pid);
                if (pid != targetPid) {
                    return true;
                }
                cls.Clear();
                if (GetClassNameW(hWnd, cls, cls.Capacity) > 0 &&
                    string.Equals(cls.ToString(), "RastraSupervisor", StringComparison.Ordinal)) {
                    found = hWnd;
                    return false;
                }
                return true;
            }, IntPtr.Zero);
            return found;
        }

        public static bool PostDisplayChange(IntPtr hwnd, int width, int height) {
            IntPtr lParam = (IntPtr)(((height & 0xFFFF) << 16) | (width & 0xFFFF));
            return PostMessageW(hwnd, WM_DISPLAYCHANGE, (IntPtr)32, lParam);
        }

        public static bool SendDpiChanged(IntPtr hwnd, int dpi, int width, int height) {
            // WM_DPICHANGED carries a RECT* in lParam, so Win32 rejects PostMessageW with
            // ERROR_MESSAGE_SYNC_ONLY (1159); deliver synchronously via SendMessageTimeoutW.
            IntPtr wParam = (IntPtr)(((dpi & 0xFFFF) << 16) | (dpi & 0xFFFF));
            RECT suggested = new RECT { Left = 0, Top = 0, Right = width, Bottom = height };
            IntPtr result;
            IntPtr ok = SendMessageTimeoutW(hwnd, WM_DPICHANGED, wParam, ref suggested, SMTO_ABORTIFHUNG, 2000, out result);
            return ok != IntPtr.Zero;
        }

        public static bool PostTaskbarCreated(IntPtr hwnd) {
            uint msg = RegisterWindowMessageW("TaskbarCreated");
            if (msg == 0) return false;
            return PostMessageW(hwnd, msg, IntPtr.Zero, IntPtr.Zero);
        }

        public static string SendRawPipeFrame(string pipeShortName, byte[] payload, bool expectReply, int timeoutMs) {
            using (var client = new NamedPipeClientStream(".", pipeShortName, PipeDirection.InOut, PipeOptions.Asynchronous)) {
                client.Connect(timeoutMs);
                try {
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
                } catch (Exception ex) {
                    // Oversized frames may trigger immediate server rejection & disconnect while writing.
                    if (!expectReply) {
                        return "__DISCONNECTED_ON_WRITE__:" + ex.GetType().Name;
                    }
                }
                if (!expectReply) {
                    return "__CLOSED_NO_READ__";
                }
                var ms = new MemoryStream();
                var buf = new byte[4096];
                var sw = System.Diagnostics.Stopwatch.StartNew();
                while (sw.ElapsedMilliseconds < timeoutMs) {
                    int remain = Math.Max(50, timeoutMs - (int)sw.ElapsedMilliseconds);
                    try {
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
                    } catch (Exception) {
                        break;
                    }
                }
                return Encoding.UTF8.GetString(ms.ToArray()).Trim();
            }
        }
    }

    public sealed class FileLockTorturer : IDisposable {
        private readonly string _configPath;
        private readonly string _cachePath;
        private readonly Thread _thread;
        private volatile bool _stop;
        private long _lockAcquisitions;
        private long _configLocks;
        private long _cacheLocks;
        private long _transientOpenMisses;

        public long LockAcquisitions { get { return Interlocked.Read(ref _lockAcquisitions); } }
        public long ConfigLocks { get { return Interlocked.Read(ref _configLocks); } }
        public long CacheLocks { get { return Interlocked.Read(ref _cacheLocks); } }
        public long TransientOpenMisses { get { return Interlocked.Read(ref _transientOpenMisses); } }

        public FileLockTorturer(string configPath, string cachePath) {
            _configPath = configPath;
            _cachePath = cachePath;
            _thread = new Thread(RunLoop);
            _thread.IsBackground = true;
            _thread.Name = "RastraStressFileLockTorturer";
        }

        public void Start() {
            _thread.Start();
        }

        public void Stop() {
            _stop = true;
            if (_thread.IsAlive) {
                _thread.Join(3000);
            }
        }

        public void Dispose() {
            Stop();
        }

        private void RunLoop() {
            var rng = new Random(unchecked(Environment.TickCount * 31 + 17));
            int iter = 0;
            while (!_stop) {
                string target = (iter++ % 3 == 2) ? _cachePath : _configPath;
                bool isConfig = (target == _configPath);
                try {
                    if (File.Exists(target)) {
                        // Hold FileShare.Read (no FileShare.Write/Delete) for 50-150ms
                        // to trigger real Win11 ERROR_SHARING_VIOLATION (32) during atomic renames.
                        using (var fs = new FileStream(target, FileMode.Open, FileAccess.Read, FileShare.Read)) {
                            byte[] peek = new byte[Math.Min(128, (int)Math.Min(fs.Length, 128))];
                            if (peek.Length > 0) {
                                fs.Read(peek, 0, peek.Length);
                            }
                            Interlocked.Increment(ref _lockAcquisitions);
                            if (isConfig) Interlocked.Increment(ref _configLocks);
                            else Interlocked.Increment(ref _cacheLocks);
                            int holdMs = rng.Next(50, 151);
                            int slept = 0;
                            while (!_stop && slept < holdMs) {
                                int step = Math.Min(15, holdMs - slept);
                                Thread.Sleep(step);
                                slept += step;
                            }
                        }
                    }
                } catch (IOException) {
                    Interlocked.Increment(ref _transientOpenMisses);
                } catch (UnauthorizedAccessException) {
                    Interlocked.Increment(ref _transientOpenMisses);
                } catch (Exception) {
                    Interlocked.Increment(ref _transientOpenMisses);
                }
                int gapMs = rng.Next(90, 191);
                if (!_stop) {
                    Thread.Sleep(gapMs);
                }
            }
        }
    }
}
"@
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
        # Process may already have exited before StartTime was read.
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
    if ($script:PreExistingRastra.ContainsKey($ProcessId)) {
        throw "SAFETY VIOLATION: Refusing to stop pre-existing production rastra PID $ProcessId!"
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
        # Guard against OS PID reuse: verify both process name and exact StartTime match.
        $actualTicks = [int64]0
        try { $actualTicks = [int64]$proc.StartTime.Ticks } catch {
            # Access denied reading StartTime means this is NOT our child rastra process (PID reused by OS).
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

function Invoke-RastraParallelBatch {
    param(
        [Parameter(Mandatory = $true)]
        [object[]]$ArgLists,
        [int]$TimeoutMs = $script:ClientTimeoutMs
    )
    $entries = New-Object 'System.Collections.Generic.List[object]'
    try {
        foreach ($argList in $ArgLists) {
            $psi = New-IsolatedStartInfo -Arguments ([string[]]$argList)
            $proc = New-Object System.Diagnostics.Process
            $proc.StartInfo = $psi
            if (-not $proc.Start()) {
                $proc.Dispose()
                throw "Failed to launch parallel rastra client"
            }
            Register-TrackedProcess -Process $proc
            $entries.Add([pscustomobject]@{
                Pid = $proc.Id
                Args = ([string[]]$argList)
                Process = $proc
                OutTask = $proc.StandardOutput.ReadToEndAsync()
                ErrTask = $proc.StandardError.ReadToEndAsync()
                Started = [Diagnostics.Stopwatch]::StartNew()
            })
        }

        $results = New-Object 'System.Collections.Generic.List[object]'
        $deadline = [DateTime]::UtcNow.AddMilliseconds($TimeoutMs)
        foreach ($e in $entries) {
            $remain = [int][Math]::Max(50, ($deadline - [DateTime]::UtcNow).TotalMilliseconds)
            $exited = $e.Process.WaitForExit($remain)
            $e.Started.Stop()
            if (-not $exited) {
                [void](Stop-TrackedProcessTree -ProcessId $e.Process.Id -WaitMs 5000)
                $results.Add([pscustomobject]@{
                    Cmd = ($e.Args -join ' ')
                    ExitCode = -999
                    TimedOut = $true
                    Output = ""
                    Error = "TIMEOUT after ${TimeoutMs}ms"
                    ElapsedMs = [math]::Round($e.Started.Elapsed.TotalMilliseconds, 2)
                })
            } else {
                $e.Process.WaitForExit()
                $stdout = if ($e.OutTask.Wait(2000)) { $e.OutTask.Result } else { "" }
                $stderr = if ($e.ErrTask.Wait(2000)) { $e.ErrTask.Result } else { "" }
                $results.Add([pscustomobject]@{
                    Cmd = ($e.Args -join ' ')
                    ExitCode = $e.Process.ExitCode
                    TimedOut = $false
                    Output = $stdout
                    Error = $stderr
                    ElapsedMs = [math]::Round($e.Started.Elapsed.TotalMilliseconds, 2)
                })
            }
        }
        return ,$results.ToArray()
    } finally {
        foreach ($e in $entries) {
            try {
                if (-not $e.Process.HasExited) {
                    [void](Stop-TrackedProcessTree -ProcessId $e.Pid -WaitMs 5000)
                }
            } finally {
                Unregister-TrackedProcess -ProcessId $e.Pid
                $e.Process.Dispose()
            }
        }
    }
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
        if (-not $SilentRetry) { $script:IpcErrors++ }
        throw "status IPC failed (exit=$($r.ExitCode), timedOut=$($r.TimedOut)): $($r.Error) $($r.Output)"
    }
    if (-not $SilentRetry) { $script:IpcSuccess++ }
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
        $script:IpcErrors++
        return $null
    }
    $script:IpcSuccess++
    $m = ($r.Output | Out-String).Trim() | ConvertFrom-Json
    $frames = [int64]$m.frames
    if ($script:MinFramesSeen -lt 0) { $script:MinFramesSeen = $frames }
    if ($frames -gt $script:MaxFramesSeen) { $script:MaxFramesSeen = $frames }
    return $m
}

function Normalize-TargetPath([string]$Value) {
    if ([string]::IsNullOrWhiteSpace($Value)) { return "" }
    return ($Value -replace '^\\\\\?\\', '').Trim()
}

function Assert-ConfigJsonValid([string]$Context) {
    if (-not (Test-Path -LiteralPath $script:ConfigPath)) {
        return
    }
    $lastErr = $null
    for ($attempt = 0; $attempt -lt 8; $attempt++) {
        try {
            $fs = [IO.FileStream]::new($script:ConfigPath, [IO.FileMode]::Open, [IO.FileAccess]::Read, [IO.FileShare]::ReadWrite)
            try {
                $sr = [IO.StreamReader]::new($fs, [Text.Encoding]::UTF8)
                try {
                    $raw = $sr.ReadToEnd()
                } finally {
                    $sr.Dispose()
                }
            } finally {
                $fs.Dispose()
            }
            if ([string]::IsNullOrWhiteSpace($raw)) {
                throw "config.json is empty"
            }
            $parsed = $raw | ConvertFrom-Json
            if ($null -eq $parsed.active_id -or [int]$parsed.fps_limit -lt 15 -or [int]$parsed.fps_limit -gt 120) {
                throw "config.json failed semantic sanity check: active_id=$($parsed.active_id), fps=$($parsed.fps_limit)"
            }
            $script:ConfigValidations++
            return
        } catch {
            $lastErr = $_
            if ($attempt -lt 7) {
                Start-Sleep -Milliseconds (20 * ($attempt + 1))
            }
        }
    }
    $msg = "CRITICAL: config.json validation failed during ${Context}: $($lastErr.Exception.Message)"
    $script:Failures.Add($msg)
    throw $msg
}

function Measure-TelemetrySample {
    param(
        [double]$ElapsedSec,
        [string]$PhaseNote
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
        $gdi = [int][RastraStressPhase3.NativeHelper]::GetGuiResources($proc.Handle, 0)
        $usr = [int][RastraStressPhase3.NativeHelper]::GetGuiResources($proc.Handle, 1)
        $lockAcq = if ($null -ne $script:LockTorturer) { $script:LockTorturer.LockAcquisitions } else { 0 }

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
            IpcSuccess = $script:IpcSuccess
            IpcBusyTransient = $script:IpcBusyTransient
            IpcConfigCasRetry = $script:IpcConfigCasRetry
            IpcErrors = $script:IpcErrors
            RollbacksVerified = $script:RollbacksVerified
            PipeFuzzRejected = $script:PipeFuzzRejected
            MutexBusyVerified = $script:MutexBusyVerified
            LockAcquisitions = $lockAcq
            DisplayMsgsSent = $script:DisplayMsgsSent
            Frames = if ($null -ne $metrics) { [int64]$metrics.frames } else { -1 }
            UptimeMs = [int64]$status.uptime_ms
            Renderer = [string]$status.renderer
            Phase = $PhaseNote
        }
        $script:Samples.Add($sample)

        $inv = [Globalization.CultureInfo]::InvariantCulture
        $line = [string]::Format($inv,
            "[{0,6:F1}s] Priv={1,6:F2}MiB WSPriv={2,6:F2}MiB WS={3,6:F2}MiB Hnd={4,4} GDI={5,3} USR={6,3} Thr={7,2} CPU={8,6:F2}s IPCok={9} Err={10} RB={11} Fuzz={12} Mtx={13} Locks={14} Fr={15}",
            $sample.ElapsedSec, $sample.PrivateBytesMiB, $sample.WorkingSetPrivateMiB, $sample.WorkingSetMiB,
            $sample.HandleCount, $sample.GdiObjects, $sample.UserObjects, $sample.ThreadCount, $sample.CpuSec,
            $sample.IpcSuccess, $sample.IpcErrors, $sample.RollbacksVerified, $sample.PipeFuzzRejected,
            $sample.MutexBusyVerified, $sample.LockAcquisitions, $sample.Frames)
        Write-Host $line

        if (-not [string]::IsNullOrWhiteSpace($CsvOut)) {
            $sample | Export-Csv -Path $CsvOut -NoTypeInformation -Append:($script:Samples.Count -gt 1)
        }
        return $sample
    } finally {
        $proc.Dispose()
    }
}

function Initialize-Fixtures {
    New-Item -ItemType Directory -Force -Path $script:IsolatedAppData, $script:IsolatedLocalAppData, $script:FixturesDir | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $script:IsolatedLocalAppData "Rastra") | Out-Null

    $validA = Join-Path $script:FixturesDir "valid_a.png"
    $validB = Join-Path $script:FixturesDir "valid_b.png"
    $rA = Invoke-RastraSync -Arguments @("smoke-render", "aurora", $validA, "--width", "640", "--height", "360", "--time", "1.0", "--cpu") -TimeoutMs 30000
    if ($rA.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $validA)) {
        throw "Failed to generate valid_a.png fixture: $($rA.Error) $($rA.Output)"
    }
    $rB = Invoke-RastraSync -Arguments @("smoke-render", "nebula", $validB, "--width", "640", "--height", "360", "--time", "2.0", "--cpu") -TimeoutMs 30000
    if ($rB.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $validB)) {
        throw "Failed to generate valid_b.png fixture: $($rB.Error) $($rB.Output)"
    }

    # Corrupt fixture 1: truncated PNG header + partial IHDR
    $truncPath = Join-Path $script:FixturesDir "corrupt_truncated.png"
    [byte[]]$truncBytes = @(0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x02, 0x80)
    [IO.File]::WriteAllBytes($truncPath, $truncBytes)

    # Corrupt fixture 2: zero-byte PNG
    $emptyPath = Join-Path $script:FixturesDir "corrupt_empty.png"
    [IO.File]::WriteAllBytes($emptyPath, [byte[]]@())

    # Corrupt fixture 3: 100 MiB fake PNG (exceeds 64 MiB MAX_IMAGE_FILE_BYTES cap)
    $fake100Path = Join-Path $script:FixturesDir "corrupt_100mib_fake.png"
    $fs = [IO.FileStream]::new($fake100Path, [IO.FileMode]::Create, [IO.FileAccess]::Write, [IO.FileShare]::None)
    try {
        [byte[]]$pngSig = @(0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A)
        $fs.Write($pngSig, 0, $pngSig.Length)
        $fs.SetLength(104857600)
    } finally {
        $fs.Dispose()
    }

    # Corrupt fixture 4: random garbage bytes with .png extension
    $garbagePath = Join-Path $script:FixturesDir "corrupt_garbage.png"
    $garbage = New-Object byte[] 4096
    $rng = [Security.Cryptography.RandomNumberGenerator]::Create()
    try { $rng.GetBytes($garbage) } finally { $rng.Dispose() }
    [IO.File]::WriteAllBytes($garbagePath, $garbage)

    # Corrupt fixture 5: directories (plain dir + dir masquerading as .png)
    $dirPlain = Join-Path $script:FixturesDir "corrupt_dir"
    $dirPng = Join-Path $script:FixturesDir "corrupt_dir.png"
    New-Item -ItemType Directory -Force -Path $dirPlain, $dirPng | Out-Null

    # Corrupt fixture 6: invalid WGSL shader
    $badWgsl = Join-Path $script:FixturesDir "corrupt_shader.wgsl"
    [IO.File]::WriteAllText($badWgsl, "@fragment fn fs_main() -> @location(0) vec4<f32> { BROKEN_SYNTAX($$$ }\n", [Text.Encoding]::UTF8)

    # Seed cache probe file for Win11 sharing-violation torture
    [IO.File]::WriteAllText($script:CacheProbePath, '{"seed":1}', [Text.Encoding]::UTF8)

    return [pscustomobject]@{
        ValidA = $validA
        ValidB = $validB
        TruncatedPng = $truncPath
        EmptyPng = $emptyPath
        Fake100MiBPng = $fake100Path
        GarbagePng = $garbagePath
        NonexistentPng = (Join-Path $script:FixturesDir "does_not_exist_wallpaper.png")
        DirPlain = $dirPlain
        DirPng = $dirPng
        BadWgsl = $badWgsl
    }
}

function Invoke-AxisA-IpcFloodAndPipeFuzz {
    param(
        [int]$CycleIndex,
        [pscustomobject]$Fixtures
    )
    # A1: Parallel burst of 8-16 CLI clients hammering the single-instance named pipe + config.json
    $burstSizes = @(8, 12, 16)
    $burstSize = $burstSizes[$CycleIndex % $burstSizes.Count]
    $templates = @(
        @("status", "--socket", $script:PipeFull),
        @("metrics", "--socket", $script:PipeFull),
        @("apply", "aurora", "--socket", $script:PipeFull),
        @("set", "--fx", "ascii", "--fx-density", "64", "--socket", $script:PipeFull),
        @("set", "--fx", "halftone", "--fx-density", "48", "--socket", $script:PipeFull),
        @("set", "--fx", "none", "--socket", $script:PipeFull),
        @("update-params", "--speed", "1.25", "--socket", $script:PipeFull),
        @("play", "nebula", "--daemon", "--no-pause-fullscreen", "--no-pause-battery", "--fps", "30", "--scale", "fit", "--render-scale", "0.75", "--socket", $script:PipeFull),
        @("apply", $Fixtures.ValidA, "--socket", $script:PipeFull),
        @("pause", "on", "--socket", $script:PipeFull),
        @("pause", "off", "--socket", $script:PipeFull),
        @("play", "aurora", "--daemon", "--no-pause-fullscreen", "--no-pause-battery", "--fps", "60", "--scale", "fill", "--render-scale", "0.75", "--socket", $script:PipeFull),
        @("status", "--socket", $script:PipeFull),
        @("metrics", "--socket", $script:PipeFull),
        @("apply", $Fixtures.ValidB, "--socket", $script:PipeFull),
        @("update-params", "--speed", "1.0", "--socket", $script:PipeFull)
    )
    $batch = @()
    for ($i = 0; $i -lt $burstSize; $i++) {
        $batch += ,$templates[($i + $CycleIndex) % $templates.Count]
    }
    $results = Invoke-RastraParallelBatch -ArgLists $batch -TimeoutMs $script:ClientTimeoutMs
    foreach ($res in $results) {
        if ($res.TimedOut) {
            $script:IpcErrors++
            $script:Failures.Add("Axis A parallel client timed out: $($res.Cmd)")
        } elseif ($res.ExitCode -eq 0) {
            $script:IpcSuccess++
        } elseif ($res.Error -match 'BP_ERR_IPC_BUSY') {
            $script:IpcBusyTransient++
        } elseif ($res.Error -match 'config changed, retry the operation') {
            # Expected optimistic CAS conflict when multiple CLI writers race on config.json simultaneously.
            $script:IpcConfigCasRetry++
        } elseif ($res.Error -match 'config save failed:.*os error (5|32|33)') {
            # Exhausted 420ms win_retry budget under extreme concurrent lock contention; verified non-corrupting below.
            $script:ConfigLockRetryExhausted++
        } else {
            $script:IpcErrors++
            $script:Failures.Add("Axis A unexpected CLI error (exit=$($res.ExitCode)) [$($res.Cmd)]: $($res.Error.Trim())")
        }
    }

    # Ensure unpaused after burst
    $resume = Invoke-RastraSync -Arguments @("pause", "off", "--socket", $script:PipeFull)
    if ($resume.ExitCode -eq 0) { $script:IpcSuccess++ } else { $script:IpcErrors++ }

    # A2: Raw named-pipe fuzzing (malformed JSON, >1 MiB oversized frame, truncated no-newline, NUL byte, bad version, unknown cmd, out-of-range params)
    $utf8 = [Text.Encoding]::UTF8
    $oversized = New-Object byte[] 1052672
    for ($k = 0; $k -lt ($oversized.Length - 1); $k++) { $oversized[$k] = [byte]0x61 }
    $oversized[$oversized.Length - 1] = [byte]0x0A

    $nulFrame = [byte[]]($utf8.GetBytes('{"v":1,"id":77,"cmd":"sta') + [byte]0 + $utf8.GetBytes('tus"}' + "`n"))

    $fuzzCases = @(
        @{ Name = "invalid_json"; Bytes = $utf8.GetBytes("{not valid json`n"); ExpectReply = $true },
        @{ Name = "oversized_gt_1mib"; Bytes = $oversized; ExpectReply = $true },
        @{ Name = "truncated_no_newline"; Bytes = $utf8.GetBytes('{"v":1,"id":88,"cmd":"stat'); ExpectReply = $false },
        @{ Name = "embedded_nul"; Bytes = $nulFrame; ExpectReply = $true },
        @{ Name = "bad_version"; Bytes = $utf8.GetBytes('{"v":999,"id":89,"cmd":"status"}' + "`n"); ExpectReply = $true },
        @{ Name = "unknown_cmd"; Bytes = $utf8.GetBytes('{"v":1,"id":90,"cmd":"bogus_op"}' + "`n"); ExpectReply = $true },
        @{ Name = "bad_params_range"; Bytes = $utf8.GetBytes('{"v":1,"id":91,"cmd":"set_params","fps":99999,"render_scale":99.5,"scale":"bogus"}' + "`n"); ExpectReply = $true }
    )

    foreach ($fc in $fuzzCases) {
        $script:PipeFuzzSent++
        try {
            $reply = [RastraStressPhase3.NativeHelper]::SendRawPipeFrame($script:PipeShort, $fc.Bytes, $fc.ExpectReply, 4000)
            if (-not $fc.ExpectReply) {
                $script:PipeFuzzRejected++
            } elseif ($reply -match '"ok"\s*:\s*false' -or $reply -eq "" -or $reply -match '^__DISCONNECTED_ON_WRITE__') {
                $script:PipeFuzzRejected++
            } else {
                $script:IpcErrors++
                $script:Failures.Add("Axis A fuzz case '$($fc.Name)' was NOT rejected cleanly: $reply")
            }
        } catch {
            # Server closing pipe on invalid/oversized frame is acceptable if daemon stays alive & healthy right after.
            $script:PipeFuzzRejected++
        }
    }

    Assert-DaemonAlive
    [void](Get-TestDaemonStatus)
    Assert-ConfigJsonValid -Context "Axis A cycle $CycleIndex"
}

function Invoke-AxisB-CorruptMediaRollback {
    param(
        [int]$CycleIndex,
        [pscustomobject]$Fixtures
    )
    # Establish a known-good active wallpaper (alternating shader and valid PNGs)
    $validPool = @(
        @{ Target = "aurora"; ExpectedRenderer = "shader"; ExpectedTarget = "shader:aurora" },
        @{ Target = $Fixtures.ValidA; ExpectedRenderer = "image"; ExpectedTarget = $Fixtures.ValidA },
        @{ Target = "nebula"; ExpectedRenderer = "shader"; ExpectedTarget = "shader:nebula" },
        @{ Target = $Fixtures.ValidB; ExpectedRenderer = "image"; ExpectedTarget = $Fixtures.ValidB }
    )
    $pick = $validPool[$CycleIndex % $validPool.Count]
    $applyValid = $null
    for ($ba = 0; $ba -lt 3; $ba++) {
        $applyValid = Invoke-RastraSync -Arguments @(
            "play", $pick.Target, "--daemon",
            "--no-pause-fullscreen", "--no-pause-battery",
            "--fps", "60", "--scale", "fill", "--render-scale", "0.75",
            "--fx", "none", "--socket", $script:PipeFull
        )
        if ($applyValid.ExitCode -eq 0) { break }
        if ($applyValid.Error -match 'config save failed:.*os error (5|32|33)') {
            $script:ConfigLockRetryExhausted++
            Assert-ConfigJsonValid -Context "Axis B baseline sharing retry"
            Start-Sleep -Milliseconds 120
            continue
        }
        break
    }
    if ($applyValid.ExitCode -ne 0) {
        $script:IpcErrors++
        throw "Axis B baseline valid apply failed ($($pick.Target)): $($applyValid.Error) $($applyValid.Output)"
    }
    $script:IpcSuccess++
    $before = Get-TestDaemonStatus
    $expectedRenderer = [string]$before.renderer
    $expectedTarget = Normalize-TargetPath ([string]$before.target)

    if ($expectedRenderer -ne $pick.ExpectedRenderer) {
        throw "Axis B baseline renderer mismatch: expected $($pick.ExpectedRenderer), got $expectedRenderer"
    }

    # CLI corrupt targets (exercises both Rust CLI validators and daemon WIC/naga error paths)
    $corruptCliTargets = @(
        $Fixtures.TruncatedPng,
        $Fixtures.EmptyPng,
        $Fixtures.Fake100MiBPng,
        $Fixtures.GarbagePng,
        $Fixtures.NonexistentPng,
        $Fixtures.DirPlain,
        $Fixtures.DirPng,
        $Fixtures.BadWgsl
    )

    foreach ($badTarget in $corruptCliTargets) {
        $r = Invoke-RastraSync -Arguments @("apply", $badTarget, "--socket", $script:PipeFull)
        if ($r.TimedOut) {
            $script:IpcErrors++
            throw "Axis B corrupt CLI apply timed out on $badTarget"
        }
        if ($r.ExitCode -eq 0) {
            $script:IpcErrors++
            throw "Axis B SECURITY/ROBUSTNESS FAILURE: corrupt target '$badTarget' unexpectedly succeeded!"
        }
        Assert-DaemonAlive
        $after = Get-TestDaemonStatus
        $afterTarget = Normalize-TargetPath ([string]$after.target)
        if ([string]$after.renderer -ne $expectedRenderer -or
            -not [string]::Equals($afterTarget, $expectedTarget, [StringComparison]::OrdinalIgnoreCase)) {
            $msg = "Axis B ROLLBACK BROKEN after CLI '$badTarget': expected ($expectedRenderer, $expectedTarget), got ($($after.renderer), $afterTarget)"
            $script:Failures.Add($msg)
            throw $msg
        }
        $script:RollbacksVerified++
    }

    # Direct daemon-side corrupt IPC torture (bypasses CLI prechecks to hammer Win32 WIC decode & D3DCompile rollback directly!)
    $utf8 = [Text.Encoding]::UTF8
    $escTrunc = $Fixtures.TruncatedPng.Replace('\', '\\')
    $escEmpty = $Fixtures.EmptyPng.Replace('\', '\\')
    $esc100M = $Fixtures.Fake100MiBPng.Replace('\', '\\')
    $escGarb = $Fixtures.GarbagePng.Replace('\', '\\')
    $escMissing = $Fixtures.NonexistentPng.Replace('\', '\\')
    $escDir = $Fixtures.DirPng.Replace('\', '\\')

    $rawCorruptFrames = @(
        ('{"v":1,"id":201,"cmd":"apply","mode":"image","target":"' + $escTrunc + '"}' + "`n"),
        ('{"v":1,"id":202,"cmd":"apply","mode":"image","target":"' + $escEmpty + '"}' + "`n"),
        ('{"v":1,"id":203,"cmd":"apply","mode":"image","target":"' + $esc100M + '"}' + "`n"),
        ('{"v":1,"id":204,"cmd":"apply","mode":"image","target":"' + $escGarb + '"}' + "`n"),
        ('{"v":1,"id":205,"cmd":"apply","mode":"image","target":"' + $escMissing + '"}' + "`n"),
        ('{"v":1,"id":206,"cmd":"apply","mode":"image","target":"' + $escDir + '"}' + "`n"),
        ('{"v":1,"id":207,"cmd":"apply","mode":"shader","target":"shader:corrupt_hlsl","hlsl":"INVALID HLSL $$$ SYNTAX"}' + "`n")
    )

    foreach ($frame in $rawCorruptFrames) {
        $reply = [RastraStressPhase3.NativeHelper]::SendRawPipeFrame($script:PipeShort, $utf8.GetBytes($frame), $true, 5000)
        if ($reply -notmatch '"ok"\s*:\s*false') {
            $script:IpcErrors++
            throw "Axis B raw daemon corrupt apply unexpectedly succeeded: $reply"
        }
        Assert-DaemonAlive
        $after = Get-TestDaemonStatus
        $afterTarget = Normalize-TargetPath ([string]$after.target)
        if ([string]$after.renderer -ne $expectedRenderer -or
            -not [string]::Equals($afterTarget, $expectedTarget, [StringComparison]::OrdinalIgnoreCase)) {
            $msg = "Axis B DAEMON ROLLBACK BROKEN after raw IPC: expected ($expectedRenderer, $expectedTarget), got ($($after.renderer), $afterTarget)"
            $script:Failures.Add($msg)
            throw $msg
        }
        $script:RollbacksVerified++
    }
}

function Invoke-AxisC-FileLockContention {
    param([int]$CycleIndex)
    # FileLockTorturer thread is continuously holding 50-150ms FileShare.Read locks on config.json and cache-probe.dat.
    # Exercise sequential config writes via CLI so Rust win_retry / rename_replace_retry must survive active sharing violations!
    $fxModes = @("ascii", "halftone", "bayer_dither", "pixel_art", "none")
    $fxMode = $fxModes[$CycleIndex % $fxModes.Count]
    $speed = @("0.75", "1.0", "1.25", "1.5")[$CycleIndex % 4]

    $r1 = Invoke-RastraSync -Arguments @("set", "--fx", $fxMode, "--speed", $speed, "--socket", $script:PipeFull)
    if ($r1.TimedOut) {
        $script:IpcErrors++
        $script:Failures.Add("Axis C config write timed out under FileShare.Read lock (fx=$fxMode)")
    } elseif ($r1.ExitCode -eq 0) {
        $script:IpcSuccess++
    } elseif ($r1.Error -match 'config save failed:.*os error (5|32|33)') {
        $script:ConfigLockRetryExhausted++
    } else {
        $script:IpcErrors++
        $script:Failures.Add("Axis C config write failed under FileShare.Read lock (fx=$fxMode): $($r1.Error.Trim())")
    }
    Assert-ConfigJsonValid -Context "Axis C after set fx=$fxMode"

    # Also exercise atomic replace on cache-probe.dat under active FileShare.Read locks with bounded Win11 retry
    $tmpProbe = "$($script:CacheProbePath).$CycleIndex.tmp"
    $payload = "{`"cycle`":$CycleIndex,`"utc`":`"$([DateTime]::UtcNow.ToString('o'))`"}"
    $replaced = $false
    try {
        [IO.File]::WriteAllText($tmpProbe, $payload, [Text.Encoding]::UTF8)
        for ($attempt = 0; $attempt -lt 10; $attempt++) {
            try {
                [IO.File]::Copy($tmpProbe, $script:CacheProbePath, $true)
                $replaced = $true
                break
            } catch [IO.IOException] {
                Start-Sleep -Milliseconds (20 * ($attempt + 1))
            }
        }
    } finally {
        if (Test-Path -LiteralPath $tmpProbe) { Remove-Item -LiteralPath $tmpProbe -Force -ErrorAction SilentlyContinue }
    }
    if ($replaced) { $script:CacheAtomicOps++ } else { $script:CacheAtomicErrors++ }
}

function Invoke-AxisD-DualInstanceMutex {
    param([int]$CycleIndex)
    # Alternate between short pipe alias and full \\.\pipe\ path to verify canonical mutex collision (BP_ERR_IPC_BUSY = -8)
    $targets = @($script:PipeShort, $script:PipeFull)
    foreach ($sockArg in $targets) {
        $dup = Invoke-RastraSync -Arguments @(
            "daemon", "--foreground", "--no-restore",
            "--duration", "10", "--socket", $sockArg
        ) -TimeoutMs 10000 -OffscreenHost
        if ($dup.TimedOut) {
            $script:IpcErrors++
            throw "Axis D duplicate daemon HUNG instead of exiting with BP_ERR_IPC_BUSY (socket=$sockArg)"
        }
        if ($dup.ExitCode -eq 0) {
            $script:IpcErrors++
            throw "Axis D MUTEX BREACH: duplicate daemon exited 0 on socket=$sockArg!"
        }
        $combined = ($dup.Error + " " + $dup.Output).Trim()
        if ($combined -notmatch 'error code -8|BP_ERR_IPC_BUSY') {
            $script:IpcErrors++
            throw "Axis D unexpected duplicate daemon error (expected -8/BP_ERR_IPC_BUSY) on socket=${sockArg}: $combined"
        }
        $script:MutexBusyVerified++
    }
    # Primary daemon must remain completely undisturbed
    Assert-DaemonAlive
    [void](Get-TestDaemonStatus)
}

function Invoke-AxisE-DisplayReattachAndControls {
    param([int]$CycleIndex)
    # E1: Display/DPI/TaskbarCreated messages sent DIRECTLY to our isolated test daemon's RastraSupervisor HWND (NEVER HWND_BROADCAST!)
    if ($script:SupervisorHwnd -ne [IntPtr]::Zero) {
        $msgKind = $CycleIndex % 3
        $msgLabel = ""
        $delivered = $false
        if ($msgKind -eq 0) {
            $msgLabel = "WM_DISPLAYCHANGE"
            $delivered = [RastraStressPhase3.NativeHelper]::PostDisplayChange($script:SupervisorHwnd, 2880, 1800)
        } elseif ($msgKind -eq 1) {
            $msgLabel = "WM_DPICHANGED"
            $delivered = [RastraStressPhase3.NativeHelper]::SendDpiChanged($script:SupervisorHwnd, 192, 2880, 1800)
        } else {
            $msgLabel = "TaskbarCreated"
            $delivered = [RastraStressPhase3.NativeHelper]::PostTaskbarCreated($script:SupervisorHwnd)
        }
        if ($delivered) {
            $script:DisplayMsgsSent++
        } else {
            $gle = [Runtime.InteropServices.Marshal]::GetLastWin32Error()
            $script:IpcErrors++
            $script:Failures.Add("Axis E $msgLabel delivery failed (Win32Error=$gle)")
        }
    }

    # Also test IPC reload_displays every other cycle
    if ($CycleIndex % 2 -eq 0) {
        $utf8 = [Text.Encoding]::UTF8
        $reply = [RastraStressPhase3.NativeHelper]::SendRawPipeFrame($script:PipeShort, $utf8.GetBytes('{"v":1,"id":301,"cmd":"reload_displays"}' + "`n"), $true, 5000)
        if ($reply -match '"ok"\s*:\s*true') {
            $script:IpcSuccess++
            $script:DisplayMsgsSent++
        } else {
            $script:IpcErrors++
            $script:Failures.Add("Axis E reload_displays failed: $reply")
        }
    }

    # E2: Pause / Resume verification
    $pOn = Invoke-RastraSync -Arguments @("pause", "on", "--socket", $script:PipeFull)
    if ($pOn.ExitCode -ne 0) { throw "Axis E pause on failed: $($pOn.Error)" }
    $script:IpcSuccess++
    $stPaused = Get-TestDaemonStatus
    if (-not [bool]$stPaused.manual_paused) {
        throw "Axis E pause on did not set manual_paused=true"
    }

    $pOff = Invoke-RastraSync -Arguments @("pause", "off", "--socket", $script:PipeFull)
    if ($pOff.ExitCode -ne 0) { throw "Axis E pause off failed: $($pOff.Error)" }
    $script:IpcSuccess++
    $stResumed = Get-TestDaemonStatus
    if ([bool]$stResumed.manual_paused) {
        throw "Axis E pause off did not clear manual_paused=false"
    }
    $script:PauseResumeCycles++

    # E3: FPS / Scale / RenderScale / Transition switching via raw IPC + CLI play
    $fpsChoice = @(15, 30, 60)[$CycleIndex % 3]
    $scaleChoice = @("fill", "fit", "stretch")[$CycleIndex % 3]
    $rsChoice = @(0.5, 0.75, 1.0)[$CycleIndex % 3]
    $trChoice = @("none", "dew", "wipe", "bayer")[$CycleIndex % 4]

    $utf8 = [Text.Encoding]::UTF8
    $setParamsJson = ('{"v":1,"id":302,"cmd":"set_params","fps":' + $fpsChoice + ',"scale":"' + $scaleChoice + '","render_scale":' + $rsChoice.ToString([Globalization.CultureInfo]::InvariantCulture) + ',"transition":"' + $trChoice + '","transition_ms":120,"pause_fs":false,"pause_bat":false}' + "`n")
    $spReply = [RastraStressPhase3.NativeHelper]::SendRawPipeFrame($script:PipeShort, $utf8.GetBytes($setParamsJson), $true, 5000)
    if ($spReply -match '"ok"\s*:\s*true') {
        $script:IpcSuccess++
        $script:ParamSwitches++
    } else {
        $script:IpcErrors++
        $script:Failures.Add("Axis E set_params failed: $spReply")
    }

    # Ensure live shader renders frames so offscreen heartbeat advances monotonically
    $shaderChoice = @("aurora", "cobalt_ripple", "terracotta_dunes", "kinetic_grid")[$CycleIndex % 4]
    $rPlay = Invoke-RastraSync -Arguments @(
        "play", $shaderChoice, "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "$fpsChoice", "--scale", $scaleChoice, "--render-scale", $rsChoice.ToString([Globalization.CultureInfo]::InvariantCulture),
        "--fx", "none", "--socket", $script:PipeFull
    )
    if ($rPlay.TimedOut) {
        $script:IpcErrors++
        $script:Failures.Add("Axis E live shader apply timed out ($shaderChoice)")
    } elseif ($rPlay.ExitCode -eq 0) {
        $script:IpcSuccess++
    } elseif ($rPlay.Error -match 'config save failed:.*os error (5|32|33)') {
        $script:ConfigLockRetryExhausted++
        Assert-ConfigJsonValid -Context "Axis E after sharing contention"
    } else {
        $script:IpcErrors++
        $script:Failures.Add("Axis E live shader apply failed ($shaderChoice): $($rPlay.Error.Trim())")
    }
    Start-Sleep -Milliseconds 120
    [void](Get-TestDaemonMetrics)
}

# ==============================================================================
# MAIN EXECUTION
# ==============================================================================
Write-Host "=== Rastra Windows 11 Aggressive Stress Test Phase 3 ==="
Write-Host "Binary         : $($script:Binary)"
Write-Host "Duration       : $DurationMinutes min ($($script:TargetDurationSec) s), SampleInterval=${SampleIntervalSec}s"
Write-Host "Isolated Pipe  : $($script:PipeFull)"
Write-Host "Isolated Root  : $($script:TempRoot)"
Write-Host "Host Mode      : RASTRA_TEST_OFFSCREEN_HOST=1 (live Progman & production daemon untouched)"

foreach ($wp in @(Get-CimInstance Win32_Process -Filter "Name='rastra.exe'" -ErrorAction SilentlyContinue)) {
    $cmdLine = [string]$wp.CommandLine
    $isProd = ($cmdLine -match '\bdaemon\b') -and ($cmdLine -notmatch '--duration|rastra-stress-|rastra-benchmark-')
    if ($isProd) {
        $pObj = Get-Process -Id ([int]$wp.ProcessId) -ErrorAction SilentlyContinue
        if ($null -ne $pObj) {
            try {
                $script:PreExistingRastra[[int]$wp.ProcessId] = $pObj.StartTime.Ticks
                Write-Host "Pre-existing production rastra daemon PID $($wp.ProcessId) recorded (will NOT be disturbed)."
            } finally {
                $pObj.Dispose()
            }
        }
    }
}

$soakSw = $null
$nextSampleSec = 0.0
$fatalError = $null

try {
    $fixtures = Initialize-Fixtures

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
    $readyDeadline = [DateTime]::UtcNow.AddSeconds(15)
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
        throw "Isolated test daemon PID $($script:DaemonPid) did not respond on $($script:PipeFull) within 15s"
    }

    # Disable test daemon tray icon so user's taskbar stays clean during TaskbarCreated stress
    $trayReply = [RastraStressPhase3.NativeHelper]::SendRawPipeFrame(
        $script:PipeShort,
        [Text.Encoding]::UTF8.GetBytes('{"v":1,"id":1,"cmd":"tray","tray":false}' + "`n"),
        $true, 5000
    )
    if ($trayReply -notmatch '"ok"\s*:\s*true') {
        Write-Warning "Failed to disable test daemon tray icon: $trayReply"
    }

    # Locate ONLY our isolated test daemon's RastraSupervisor window
    $script:SupervisorHwnd = [RastraStressPhase3.NativeHelper]::FindSupervisorWindow([uint32]$script:DaemonPid)
    Write-Host "Isolated test daemon supervisor HWND: 0x$($script:SupervisorHwnd.ToString('X'))"

    # Apply initial valid wallpaper (creates isolated config.json)
    $initPlay = Invoke-RastraSync -Arguments @(
        "play", "aurora", "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "0.75",
        "--socket", $script:PipeFull
    )
    if ($initPlay.ExitCode -ne 0) {
        throw "Initial wallpaper apply failed: $($initPlay.Error) $($initPlay.Output)"
    }
    $script:IpcSuccess++
    Assert-ConfigJsonValid -Context "initial bootstrap"

    # Start continuous Win11 FileShare.Read sharing-violation background thread
    $script:LockTorturer = New-Object RastraStressPhase3.FileLockTorturer($script:ConfigPath, $script:CacheProbePath)
    $script:LockTorturer.Start()
    Write-Host "FileLockTorturer background thread started (50-150ms FileShare.Read locks on isolated config.json & cache-probe.dat)."

    $soakSw = [Diagnostics.Stopwatch]::StartNew()
    [void](Measure-TelemetrySample -ElapsedSec 0.0 -PhaseNote "start")
    $nextSampleSec = [double]$SampleIntervalSec

    $cycle = 0
    while ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec) {
        Invoke-AxisA-IpcFloodAndPipeFuzz -CycleIndex $cycle -Fixtures $fixtures
        if ($soakSw.Elapsed.TotalSeconds -ge $nextSampleSec) {
            [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "after-A")
            $nextSampleSec = [Math]::Floor($soakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
        }
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        Invoke-AxisB-CorruptMediaRollback -CycleIndex $cycle -Fixtures $fixtures
        if ($soakSw.Elapsed.TotalSeconds -ge $nextSampleSec) {
            [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "after-B")
            $nextSampleSec = [Math]::Floor($soakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
        }
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        Invoke-AxisC-FileLockContention -CycleIndex $cycle
        if ($soakSw.Elapsed.TotalSeconds -ge $nextSampleSec) {
            [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "after-C")
            $nextSampleSec = [Math]::Floor($soakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
        }
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        Invoke-AxisD-DualInstanceMutex -CycleIndex $cycle
        if ($soakSw.Elapsed.TotalSeconds -ge $nextSampleSec) {
            [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "after-D")
            $nextSampleSec = [Math]::Floor($soakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
        }
        if ($soakSw.Elapsed.TotalSeconds -ge $script:TargetDurationSec) { break }

        Invoke-AxisE-DisplayReattachAndControls -CycleIndex $cycle
        $script:CyclesCompleted++
        if ($soakSw.Elapsed.TotalSeconds -ge $nextSampleSec) {
            [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "after-E")
            $nextSampleSec = [Math]::Floor($soakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
        }
        $cycle++
    }

    # Final settle & final telemetry sample after reaching full TargetDurationSec
    Assert-ConfigJsonValid -Context "final post-soak check"
    [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "final")
} catch {
    $fatalError = $_
    Write-Error "FATAL STRESS FAILURE: $($_.Exception.Message)"
} finally {
    if ($null -ne $soakSw) { $soakSw.Stop() }

    if ($null -ne $script:LockTorturer) {
        try { $script:LockTorturer.Stop(); $script:LockTorturer.Dispose() } catch {}
    }

    # Graceful daemon shutdown
    if ($script:DaemonPid -gt 0 -and $null -ne $script:DaemonProcess) {
        try {
            if (-not $script:DaemonProcess.HasExited) {
                $stopRes = Invoke-RastraSync -Arguments @("stop", "--socket", $script:PipeFull) -TimeoutMs 10000
                if (-not $script:DaemonProcess.WaitForExit(10000)) {
                    Write-Warning "Graceful stop timed out; force-killing tracked test daemon PID $($script:DaemonPid)"
                    [void](Stop-TrackedProcessTree -ProcessId $script:DaemonPid -WaitMs 5000)
                }
            }
        } catch {
            [void](Stop-TrackedProcessTree -ProcessId $script:DaemonPid -WaitMs 5000)
        }
    }

    # Capture daemon stderr/stdout before disposing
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

    # Ensure ZERO active tracked test PIDs remain alive (PID + StartTime guarded against OS PID reuse)
    $lingering = @()
    foreach ($tpid in @($script:ActiveTrackedPids.Keys)) {
        if (-not (Stop-TrackedProcessTree -ProcessId ([int]$tpid) -WaitMs 3000)) {
            $lingering += [int]$tpid
        }
    }

    # Verify every pre-existing production rastra daemon is still alive & untouched
    $prodUntouched = $true
    foreach ($kv in $script:PreExistingRastra.GetEnumerator()) {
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
        for ($rm = 0; $rm -lt 5; $rm++) {
            try {
                Remove-Item -LiteralPath $script:TempRoot -Recurse -Force -ErrorAction Stop
                break
            } catch {
                Start-Sleep -Milliseconds 200
            }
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

    $lockAcqTotal = if ($null -ne $script:LockTorturer) { [int64]$script:LockTorturer.LockAcquisitions } else { [int64]0 }
    $cfgLocksTotal = if ($null -ne $script:LockTorturer) { [int64]$script:LockTorturer.ConfigLocks } else { [int64]0 }
    $cacheLocksTotal = if ($null -ne $script:LockTorturer) { [int64]$script:LockTorturer.CacheLocks } else { [int64]0 }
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
    $stderrTail = if ($null -ne $daemonStderr -and $daemonStderr.Length -gt 2000) { $daemonStderr.Substring($daemonStderr.Length - 2000) } else { [string]$daemonStderr }
    $failureArr = @()
    if ($script:Failures.Count -gt 0) {
        $takeFail = [Math]::Min(50, $script:Failures.Count)
        for ($fi = 0; $fi -lt $takeFail; $fi++) { $failureArr += $script:Failures[$fi] }
    }
    $samplesArr = @($script:Samples.ToArray())

    $summaryMap = [ordered]@{
        CompletedUtc = [DateTime]::UtcNow.ToString("o")
        HostMode = "RASTRA_TEST_OFFSCREEN_HOST=1"
        ElapsedSec = $elapsedFinal
        ElapsedMin = $elapsedMin
        TargetDurationSec = $script:TargetDurationSec
        DaemonPid = $script:DaemonPid
        ProductionDaemonsUntouched = $prodUntouched
        LingeringTestPids = $lingering.Count
        CyclesCompleted = $script:CyclesCompleted
        IpcSuccess = $script:IpcSuccess
        IpcBusyTransient = $script:IpcBusyTransient
        IpcConfigCasRetry = $script:IpcConfigCasRetry
        ConfigLockRetryExhausted = $script:ConfigLockRetryExhausted
        OrphanConfigTmpCount = $script:OrphanConfigTmpCount
        IpcErrors = $script:IpcErrors
        RollbacksVerified = $script:RollbacksVerified
        PipeFuzzSent = $script:PipeFuzzSent
        PipeFuzzRejected = $script:PipeFuzzRejected
        MutexBusyVerified = $script:MutexBusyVerified
        ConfigValidations = $script:ConfigValidations
        LockAcquisitions = $lockAcqTotal
        ConfigLocks = $cfgLocksTotal
        CacheLocks = $cacheLocksTotal
        CacheAtomicOps = $script:CacheAtomicOps
        CacheAtomicErrors = $script:CacheAtomicErrors
        DisplayMsgsSent = $script:DisplayMsgsSent
        PauseResumeCycles = $script:PauseResumeCycles
        ParamSwitches = $script:ParamSwitches
        UptimeMonotonicViolations = $script:UptimeMonotonicViolations
        MinFrames = $script:MinFramesSeen
        MaxFrames = $script:MaxFramesSeen
        StartSample = $first
        EndSample = $last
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
        Samples = $samplesArr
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
    Write-Host "=== Phase 3 Stress Summary ==="
    Write-Host ([string]::Format($inv,
        "Elapsed={0}s ({1}m) | Cycles={2} | IPCok={3} Busy={4} CasRetry={5} Err={6} | Rollbacks={7} | Fuzz={8}/{9} | MutexBusy={10}",
        [object[]]@($summary.ElapsedSec, $summary.ElapsedMin, $summary.CyclesCompleted, $summary.IpcSuccess, $summary.IpcBusyTransient,
        $summary.IpcConfigCasRetry, $summary.IpcErrors, $summary.RollbacksVerified, $summary.PipeFuzzRejected, $summary.PipeFuzzSent, $summary.MutexBusyVerified)))
    Write-Host ([string]::Format($inv,
        "Locks={0} (cfg={1}, cache={2}) | CfgValid={3} | LockRetryExh={4} | CacheErr={5} | OrphanTmp={6} | DisplayMsgs={7} | PauseRes={8} | ParamSw={9} | Frames={10}->{11}",
        [object[]]@($summary.LockAcquisitions, $summary.ConfigLocks, $summary.CacheLocks, $summary.ConfigValidations,
        $summary.ConfigLockRetryExhausted, $summary.CacheAtomicErrors, $summary.OrphanConfigTmpCount, $summary.DisplayMsgsSent, $summary.PauseResumeCycles, $summary.ParamSwitches, $summary.MinFrames, $summary.MaxFrames)))
    Write-Host ([string]::Format($inv,
        "Delta: Handles={0}, GDI={1}, USER={2}, Threads={3} | PrivMiB min/avg/max/end={4}/{5}/{6}/{7} | WSPrivMiB min/avg/max/end={8}/{9}/{10}/{11}",
        [object[]]@($summary.DeltaHandles, $summary.DeltaGdiObjects, $summary.DeltaUserObjects, $summary.DeltaThreads,
        $summary.PrivateBytesMinMiB, $summary.PrivateBytesAvgMiB, $summary.PrivateBytesMaxMiB, $summary.PrivateBytesEndMiB,
        $summary.WorkingSetPrivateMinMiB, $summary.WorkingSetPrivateAvgMiB, $summary.WorkingSetPrivateMaxMiB, $summary.WorkingSetPrivateEndMiB)))
    Write-Host ([string]::Format($inv,
        "Failures={0} | LingeringTestPids={1} | ProductionDaemonsUntouched={2}",
        [object[]]@($summary.FailureCount, $summary.LingeringTestPids, $summary.ProductionDaemonsUntouched)))

    if ($null -ne $fatalError) {
        throw $fatalError
    }
    if ($summary.LingeringTestPids -gt 0 -or -not $summary.ProductionDaemonsUntouched -or $summary.OrphanConfigTmpCount -gt 0) {
        throw "Hygiene violation: lingering=$($summary.LingeringTestPids), prodUntouched=$($summary.ProductionDaemonsUntouched), orphanTmp=$($summary.OrphanConfigTmpCount)"
    }
    if ($summary.FailureCount -gt 0 -or $summary.IpcErrors -gt 0 -or $summary.UptimeMonotonicViolations -gt 0 -or $summary.CacheAtomicErrors -gt 0) {
        throw "Stress test detected errors: failures=$($summary.FailureCount), ipcErrors=$($summary.IpcErrors), uptimeViolations=$($summary.UptimeMonotonicViolations), cacheErrors=$($summary.CacheAtomicErrors)"
    }
}
