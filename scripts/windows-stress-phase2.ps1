<#
.SYNOPSIS
    Rastra Windows 11 Aggressive Stress Test Phase 2 (30-Minute Live Win32 GUI Soak).
.DESCRIPTION
    Runs an aggressive, strictly isolated live Win32 GUI + offscreen daemon stress soak across
    4 high-intensity axes for DurationSeconds (default 1800s = 30.0 min):
      - Axis A: Cold Live GUI Open / Interact / Clean WM_CLOSE Churn (>= 24 cycles in 30m),
                verifying ready inspect snapshot, exit code 0, and 0.0 MiB GUI RAM when closed.
      - Axis B: Rapid Studio FX Storm (5-10 clicks/sec bursts across all 9 categories:
                GRID, PRINT, GEO, GLASS, LIGHT, PAINT, GLITCH, WARP, LIVE), sliders/post-FX
                (param_a/b/c, MOTION/SPEED, SCALE, GRAIN, palette, Bayer), A/B Split wipe drag,
                [ RESET ], and SAVED drawer churn (seed -> open -> scroll -> select -> apply -> delete -> refresh).
      - Axis C: Library navigation (offline/local/catalog tabs), Search typing/clearing, mouse-wheel
                scroll/clamping, Filters popover, Global Purity Downgrade Purge (SFW -> SKETCHY -> NSFW -> SFW),
                5-Theme switching, and Displays toggles (FILL/FIT/STRETCH, 0.50/0.75/1.00, 30/60 FPS,
                AUTO ADAPT) — strictly NEVER touching LAUNCH AT LOGIN or HKCU\...\Run\Rastra.
      - Axis D: Live Win32 MoveWindow resize storm (1280x800 <-> 1120x720 <-> 1440x900) and rapid
                Command Blade navigation (LIBRARY <-> STUDIO <-> DISPLAYS) + PAUSE/RESUME toggles.
.NOTES
    Drives the real desktop cursor and foreground focus via Win32 SendInput; run unattended.
    Never touches any pre-existing production daemon or concurrent offscreen stress runs.
#>
[CmdletBinding()]
param(
    [string]$Binary = "target\release\rastra.exe",

    [ValidateRange(15, 14400)]
    [int]$DurationSeconds = 1800,

    [ValidateRange(5, 120)]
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

$script:TargetDurationSec = [double]$DurationSeconds
$script:IsSmokeRun = ($DurationSeconds -lt 1800)
$script:DaemonDurationSec = if ($DurationSeconds -ge 1800) {
    [Math]::Max(2300, $DurationSeconds + 500)
} else {
    [Math]::Max(180, $DurationSeconds + 120)
}

$runTag = "$([Diagnostics.Process]::GetCurrentProcess().Id)-$([Guid]::NewGuid().ToString('N').Substring(0, 8))"
$script:PipeShort = "rastra-stress-p2-$runTag"
$script:PipeFull = "\\.\pipe\$($script:PipeShort)"
$script:TempRoot = [IO.Path]::GetFullPath((Join-Path ([IO.Path]::GetTempPath()) "rastra-stress-p2-$runTag"))
$script:IsolatedAppData = Join-Path $script:TempRoot "appdata"
$script:IsolatedLocalAppData = Join-Path $script:TempRoot "localappdata"
$script:IsolatedProfile = Join-Path $script:TempRoot "profile"
$script:IsolatedTemp = Join-Path $script:TempRoot "tmp"
$script:FixturesDir = Join-Path $script:TempRoot "fixtures"
$script:ResolvedDir = Join-Path $script:IsolatedLocalAppData "Rastra\catalog\resolved"
$script:InspectFile = Join-Path $script:TempRoot "inspect.json"
$script:ConfigPath = Join-Path $script:IsolatedAppData "Rastra\config.json"

# Safety tracking: strictly separate forbidden pre-existing PIDs from our own StartTime-verified PIDs.
$script:PreExistingProd = @{}
$script:ForbiddenPids = @{}
$script:ActiveTrackedPids = @{}

$script:RunRegSubKey = 'Software\Microsoft\Windows\CurrentVersion\Run'
$script:RunRegValueName = 'Rastra'
$script:PreRunValExisted = $false
$script:PreRunValData = $null
$script:PreRunValKind = [Microsoft.Win32.RegistryValueKind]::String

$script:DaemonHandle = $null
$script:DaemonProcess = $null
$script:DaemonPid = 0
$script:ActiveGuiHandle = $null
$script:ActiveGuiProc = $null
$script:ActiveGuiPid = 0
$script:ActiveGuiHwnd = [IntPtr]::Zero
$script:LastGuiPresentId = [int64]0

# Telemetry & Counters
$script:Samples = New-Object 'System.Collections.Generic.List[object]'
$script:GuiCycles = New-Object 'System.Collections.Generic.List[object]'
$script:Failures = New-Object 'System.Collections.Generic.List[string]'

$script:GuiLaunches = [int64]0
$script:GuiCleanCloses = [int64]0
$script:GuiCrashes = [int64]0
$script:TotalClicks = [int64]0
$script:CycleClicks = [int64]0
$script:TotalKeyInputs = [int64]0
$script:TotalWheelInputs = [int64]0
$script:TotalDrags = [int64]0
$script:TotalResizes = [int64]0
$script:FxStormClicks = [int64]0
$script:FxStormDurationMs = [int64]0
$script:SavedDrawerCycles = [int64]0
$script:PurityPurgeChecks = [int64]0
$script:ThemeSwitches = [int64]0
$script:DisplaysToggles = [int64]0
$script:BladeNavClicks = [int64]0
$script:PauseToggles = [int64]0
$script:ErrorsCount = [int64]0
$script:IpcTimeouts = [int64]0
$script:LastDaemonUptimeMs = [int64]-1
$script:UptimeMonotonicViolations = [int64]0
$script:MinDaemonFrames = [int64]-1
$script:MaxDaemonFrames = [int64]0
$script:CurrentAxis = "init"
$script:CurrentCycle = 0
$script:OrphanConfigTmpCount = 0
$script:LastReadInspectErr = ""

$script:CategoriesCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:ThemesCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:LibraryTabsCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)
$script:ResizeTargetsCovered = New-Object 'System.Collections.Generic.HashSet[string]' ([StringComparer]::OrdinalIgnoreCase)

Add-Type -AssemblyName System.Drawing
if (-not ('RastraStressPhase2.Win32Driver' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

namespace RastraStressPhase2
{
    public sealed class IsolatedProc : IDisposable
    {
        public Process Process { get; private set; }
        public int Pid { get; private set; }
        public long StartTicks { get; private set; }
        public string OutLogPath { get; private set; }
        public string ErrLogPath { get; private set; }
        private readonly FileStream _outFs;
        private readonly FileStream _errFs;
        private readonly Task _outPump;
        private readonly Task _errPump;

        public IsolatedProc(Process proc, string outLog, string errLog)
        {
            Process = proc;
            Pid = proc.Id;
            try { StartTicks = proc.StartTime.Ticks; } catch { StartTicks = 0; }
            OutLogPath = outLog;
            ErrLogPath = errLog;
            _outFs = new FileStream(outLog, FileMode.Create, FileAccess.Write, FileShare.ReadWrite);
            _errFs = new FileStream(errLog, FileMode.Create, FileAccess.Write, FileShare.ReadWrite);
            _outPump = proc.StandardOutput.BaseStream.CopyToAsync(_outFs);
            _errPump = proc.StandardError.BaseStream.CopyToAsync(_errFs);
        }

        public string ReadStderrTail(int maxChars)
        {
            try
            {
                _errPump.Wait(400);
                _errFs.Flush();
            }
            catch { }
            try
            {
                using (var fs = new FileStream(ErrLogPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
                using (var sr = new StreamReader(fs, Encoding.UTF8))
                {
                    string all = sr.ReadToEnd();
                    if (all.Length > maxChars) return all.Substring(all.Length - maxChars);
                    return all;
                }
            }
            catch (Exception ex)
            {
                return "<failed to read stderr: " + ex.Message + ">";
            }
        }

        public void Dispose()
        {
            try { _outPump.Wait(400); } catch { }
            try { _errPump.Wait(400); } catch { }
            try { _outFs.Dispose(); } catch { }
            try { _errFs.Dispose(); } catch { }
            try { Process.Dispose(); } catch { }
        }
    }

    public static class Win32Driver
    {
        private const int SW_RESTORE = 9;
        private const uint WS_OVERLAPPEDWINDOW = 0x00CF0000;
        private const int SM_XVIRTUALSCREEN = 76;
        private const int SM_YVIRTUALSCREEN = 77;
        private const int SM_CXVIRTUALSCREEN = 78;
        private const int SM_CYVIRTUALSCREEN = 79;

        private const uint INPUT_MOUSE = 0;
        private const uint INPUT_KEYBOARD = 1;
        private const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
        private const uint MOUSEEVENTF_LEFTUP = 0x0004;
        private const uint MOUSEEVENTF_WHEEL = 0x0800;
        private const uint KEYEVENTF_KEYUP = 0x0002;
        private const uint KEYEVENTF_UNICODE = 0x0004;
        private const uint WM_CLOSE = 0x0010;

        private const ushort VK_SHIFT = 0x10;
        private const ushort VK_CONTROL = 0x11;
        private const ushort VK_MENU = 0x12;
        private const ushort VK_LWIN = 0x5B;
        private const ushort VK_RWIN = 0x5C;

        [StructLayout(LayoutKind.Sequential)]
        public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

        [StructLayout(LayoutKind.Sequential)]
        public struct POINT { public int X; public int Y; }

        [StructLayout(LayoutKind.Sequential)]
        private struct INPUT { public uint type; public InputUnion u; }

        [StructLayout(LayoutKind.Explicit)]
        private struct InputUnion
        {
            [FieldOffset(0)] public MOUSEINPUT mi;
            [FieldOffset(0)] public KEYBDINPUT ki;
            [FieldOffset(0)] public HARDWAREINPUT hi;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct MOUSEINPUT
        {
            public int dx; public int dy; public uint mouseData; public uint dwFlags; public uint time; public UIntPtr dwExtraInfo;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct KEYBDINPUT
        {
            public ushort wVk; public ushort wScan; public uint dwFlags; public uint time; public UIntPtr dwExtraInfo;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct HARDWAREINPUT
        {
            public uint uMsg; public ushort wParamL; public ushort wParamH;
        }

        private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

        [DllImport("user32.dll")]
        private static extern bool SetProcessDpiAwarenessContext(IntPtr value);

        [DllImport("user32.dll", SetLastError = true)]
        public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);

        [DllImport("user32.dll")]
        private static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);

        [DllImport("user32.dll")]
        private static extern bool IsWindowVisible(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern int GetClassNameW(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

        [DllImport("user32.dll")]
        private static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

        [DllImport("user32.dll")]
        private static extern bool SetForegroundWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern bool BringWindowToTop(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern IntPtr GetForegroundWindow();

        [DllImport("user32.dll")]
        private static extern bool AttachThreadInput(uint idAttach, uint idAttachTo, bool fAttach);

        [DllImport("kernel32.dll")]
        private static extern uint GetCurrentThreadId();

        [DllImport("user32.dll")]
        private static extern bool ClientToScreen(IntPtr hWnd, ref POINT lpPoint);

        [DllImport("user32.dll")]
        private static extern bool GetClientRect(IntPtr hWnd, out RECT lpRect);

        [DllImport("user32.dll")]
        private static extern uint GetDpiForWindow(IntPtr hWnd);

        [DllImport("user32.dll")]
        private static extern int GetSystemMetrics(int nIndex);

        [DllImport("user32.dll")]
        private static extern bool AdjustWindowRectExForDpi(ref RECT lpRect, uint dwStyle, bool bMenu, uint dwExStyle, uint dpi);

        [DllImport("user32.dll")]
        private static extern bool MoveWindow(IntPtr hWnd, int X, int Y, int nWidth, int nHeight, bool bRepaint);

        [DllImport("user32.dll")]
        private static extern bool SetCursorPos(int X, int Y);

        [DllImport("user32.dll")]
        private static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

        [DllImport("user32.dll")]
        private static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

        [StructLayout(LayoutKind.Sequential)]
        private struct JOBOBJECT_BASIC_LIMIT_INFORMATION
        {
            public long PerProcessUserTimeLimit;
            public long PerJobUserTimeLimit;
            public uint LimitFlags;
            public UIntPtr MinimumWorkingSetSize;
            public UIntPtr MaximumWorkingSetSize;
            public uint ActiveProcessLimit;
            public UIntPtr Affinity;
            public uint PriorityClass;
            public uint SchedulingClass;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct IO_COUNTERS
        {
            public ulong ReadOperationCount;
            public ulong WriteOperationCount;
            public ulong OtherOperationCount;
            public ulong ReadTransferCount;
            public ulong WriteTransferCount;
            public ulong OtherTransferCount;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct JOBOBJECT_EXTENDED_LIMIT_INFORMATION
        {
            public JOBOBJECT_BASIC_LIMIT_INFORMATION BasicLimitInformation;
            public IO_COUNTERS IoInfo;
            public UIntPtr ProcessMemoryLimit;
            public UIntPtr JobMemoryLimit;
            public UIntPtr PeakProcessMemoryUsed;
            public UIntPtr PeakJobMemoryUsed;
        }

        private const int JobObjectExtendedLimitInformation = 9;
        private const uint JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE = 0x00002000;
        private static readonly object _jobLock = new object();
        private static IntPtr _killOnCloseJob = IntPtr.Zero;

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr CreateJobObjectW(IntPtr lpJobAttributes, string lpName);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool SetInformationJobObject(IntPtr hJob, int infoType, IntPtr lpJobObjectInfo, uint cbJobObjectInfoLength);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool AssignProcessToJobObject(IntPtr hJob, IntPtr hProcess);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool CloseHandle(IntPtr hObject);

        private static IntPtr EnsureKillJob()
        {
            lock (_jobLock)
            {
                if (_killOnCloseJob != IntPtr.Zero) return _killOnCloseJob;
                IntPtr hJob = CreateJobObjectW(IntPtr.Zero, null);
                if (hJob == IntPtr.Zero)
                    throw new InvalidOperationException("CreateJobObjectW failed: win32=" + Marshal.GetLastWin32Error());
                var info = new JOBOBJECT_EXTENDED_LIMIT_INFORMATION();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                int len = Marshal.SizeOf(typeof(JOBOBJECT_EXTENDED_LIMIT_INFORMATION));
                IntPtr ptr = Marshal.AllocHGlobal(len);
                try
                {
                    Marshal.StructureToPtr(info, ptr, false);
                    if (!SetInformationJobObject(hJob, JobObjectExtendedLimitInformation, ptr, (uint)len))
                    {
                        int err = Marshal.GetLastWin32Error();
                        CloseHandle(hJob);
                        throw new InvalidOperationException("SetInformationJobObject(KILL_ON_JOB_CLOSE) failed: win32=" + err);
                    }
                }
                finally
                {
                    Marshal.FreeHGlobal(ptr);
                }
                _killOnCloseJob = hJob;
                return _killOnCloseJob;
            }
        }

        public static void AssignToKillJob(IntPtr hProcess)
        {
            if (hProcess == IntPtr.Zero) return;
            IntPtr hJob = EnsureKillJob();
            // Best-effort if the process already exited before assignment; never leaves a live untethered process if still running.
            AssignProcessToJobObject(hJob, hProcess);
        }

        public static void InitDpi()
        {
            SetProcessDpiAwarenessContext(new IntPtr(-4));
            EnsureKillJob();
        }

        public static IsolatedProc StartIsolated(
            string filePath,
            string arguments,
            string workingDir,
            IDictionary<string, string> envOverrides,
            string outLogPath,
            string errLogPath)
        {
            var psi = new ProcessStartInfo
            {
                FileName = filePath,
                Arguments = arguments,
                WorkingDirectory = workingDir,
                UseShellExecute = false,
                RedirectStandardOutput = true,
                RedirectStandardError = true
            };
            var toRemove = new List<string>();
            foreach (string key in psi.EnvironmentVariables.Keys)
            {
                if (key != null && key.StartsWith("RASTRA_", StringComparison.OrdinalIgnoreCase))
                    toRemove.Add(key);
            }
            foreach (string key in toRemove)
                psi.EnvironmentVariables.Remove(key);
            foreach (var kv in envOverrides)
                psi.EnvironmentVariables[kv.Key] = kv.Value;

            var proc = Process.Start(psi);
            if (proc == null)
                throw new InvalidOperationException("Failed to launch process: " + filePath);
            AssignToKillJob(proc.Handle);
            return new IsolatedProc(proc, outLogPath, errLogPath);
        }

        public static string SendRawPipeFrame(string pipeShortName, byte[] payload, int timeoutMs)
        {
            using (var client = new NamedPipeClientStream(".", pipeShortName, PipeDirection.InOut, PipeOptions.Asynchronous))
            {
                client.Connect(timeoutMs);
                int offset = 0;
                const int chunk = 32768;
                while (offset < payload.Length)
                {
                    int count = Math.Min(chunk, payload.Length - offset);
                    var writeTask = client.WriteAsync(payload, offset, count);
                    if (!writeTask.Wait(timeoutMs)) return "__WRITE_TIMEOUT__";
                    offset += count;
                }
                client.Flush();

                var ms = new MemoryStream();
                var buf = new byte[4096];
                var sw = Stopwatch.StartNew();
                while (sw.ElapsedMilliseconds < timeoutMs)
                {
                    int remain = Math.Max(50, timeoutMs - (int)sw.ElapsedMilliseconds);
                    var readTask = client.ReadAsync(buf, 0, buf.Length);
                    if (!readTask.Wait(remain)) return "__READ_TIMEOUT__";
                    int got = readTask.Result;
                    if (got <= 0) break;
                    ms.Write(buf, 0, got);
                    bool hasNl = false;
                    for (int i = 0; i < got; i++)
                    {
                        if (buf[i] == (byte)'\n') { hasNl = true; break; }
                    }
                    if (hasNl || ms.Length > 65536) break;
                }
                return Encoding.UTF8.GetString(ms.ToArray()).Trim();
            }
        }

        public static IntPtr FindRastraWindow(int pid)
        {
            IntPtr found = IntPtr.Zero;
            EnumWindows((hwnd, lParam) =>
            {
                if (!IsWindowVisible(hwnd)) return true;
                uint winPid;
                GetWindowThreadProcessId(hwnd, out winPid);
                if (winPid != (uint)pid) return true;
                var cls = new StringBuilder(128);
                GetClassNameW(hwnd, cls, cls.Capacity);
                if (cls.ToString() == "RastraUiWindow")
                {
                    found = hwnd;
                    return false;
                }
                return true;
            }, IntPtr.Zero);
            return found;
        }

        public static bool FocusWindow(IntPtr hwnd)
        {
            for (int attempt = 0; attempt < 12; attempt++)
            {
                if (GetForegroundWindow() == hwnd) return true;
                ShowWindow(hwnd, SW_RESTORE);
                IntPtr fg = GetForegroundWindow();
                uint dummy;
                uint fgThread = fg != IntPtr.Zero ? GetWindowThreadProcessId(fg, out dummy) : 0;
                uint curThread = GetCurrentThreadId();
                uint targetThread = GetWindowThreadProcessId(hwnd, out dummy);

                bool attachedFg = false;
                bool attachedTarget = false;
                try
                {
                    if (fgThread != 0 && fgThread != curThread)
                        attachedFg = AttachThreadInput(curThread, fgThread, true);
                    if (targetThread != 0 && targetThread != curThread)
                        attachedTarget = AttachThreadInput(curThread, targetThread, true);
                    BringWindowToTop(hwnd);
                    SetForegroundWindow(hwnd);
                }
                finally
                {
                    if (attachedTarget) AttachThreadInput(curThread, targetThread, false);
                    if (attachedFg) AttachThreadInput(curThread, fgThread, false);
                }
                Thread.Sleep(35);
                if (GetForegroundWindow() == hwnd) return true;
            }
            return GetForegroundWindow() == hwnd;
        }

        public static void EnsureFocused(IntPtr hwnd, string context)
        {
            if (!FocusWindow(hwnd))
                throw new InvalidOperationException("Refusing SendInput (" + context + "): Rastra test window did not acquire foreground focus.");
        }

        private static void SendOneMouse(uint flags)
        {
            INPUT[] ev = new INPUT[1];
            ev[0].type = INPUT_MOUSE;
            ev[0].u.mi.dwFlags = flags;
            if (SendInput(1, ev, Marshal.SizeOf(typeof(INPUT))) != 1)
                throw new InvalidOperationException("SendInput mouse failed (flags=0x" + flags.ToString("X") + ")");
        }

        private static void SendOneKey(ushort vk, uint flags)
        {
            INPUT[] ev = new INPUT[1];
            ev[0].type = INPUT_KEYBOARD;
            ev[0].u.ki.wVk = vk;
            ev[0].u.ki.dwFlags = flags;
            if (SendInput(1, ev, Marshal.SizeOf(typeof(INPUT))) != 1)
                throw new InvalidOperationException("SendInput key failed (vk=0x" + vk.ToString("X") + ")");
        }

        public static void ReleaseAllModifiersAndMouse()
        {
            ushort[] mods = new ushort[] { VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN };
            INPUT[] batch = new INPUT[mods.Length + 1];
            for (int i = 0; i < mods.Length; i++)
            {
                batch[i].type = INPUT_KEYBOARD;
                batch[i].u.ki.wVk = mods[i];
                batch[i].u.ki.dwFlags = KEYEVENTF_KEYUP;
            }
            batch[mods.Length].type = INPUT_MOUSE;
            batch[mods.Length].u.mi.dwFlags = MOUSEEVENTF_LEFTUP;
            SendInput((uint)batch.Length, batch, Marshal.SizeOf(typeof(INPUT)));
        }

        public static void MoveClientLogical(IntPtr hwnd, double lx, double ly, double uiScale)
        {
            POINT pt = new POINT
            {
                X = (int)Math.Round(lx * uiScale),
                Y = (int)Math.Round(ly * uiScale)
            };
            if (!ClientToScreen(hwnd, ref pt))
                throw new InvalidOperationException("ClientToScreen failed");
            int vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            int vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            int vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            int vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if (pt.X < vx || pt.X >= vx + vw || pt.Y < vy || pt.Y >= vy + vh)
                throw new InvalidOperationException("Target point (" + pt.X + "," + pt.Y + ") outside virtual screen");
            if (!SetCursorPos(pt.X, pt.Y))
                throw new InvalidOperationException("SetCursorPos failed");
            Thread.Sleep(20);
        }

        public static void ClickClientLogical(IntPtr hwnd, double lx, double ly, double uiScale)
        {
            EnsureFocused(hwnd, "ClickClientLogical");
            MoveClientLogical(hwnd, lx, ly, uiScale);
            bool leftDown = false;
            try
            {
                SendOneMouse(MOUSEEVENTF_LEFTDOWN);
                leftDown = true;
                Thread.Sleep(30);
                SendOneMouse(MOUSEEVENTF_LEFTUP);
                leftDown = false;
                Thread.Sleep(30);
            }
            finally
            {
                if (leftDown) { try { SendOneMouse(MOUSEEVENTF_LEFTUP); } catch { } }
            }
        }

        public static void FastClickClientLogical(IntPtr hwnd, double lx, double ly, double uiScale, int holdMs, int postMs)
        {
            EnsureFocused(hwnd, "FastClickClientLogical");
            POINT pt = new POINT
            {
                X = (int)Math.Round(lx * uiScale),
                Y = (int)Math.Round(ly * uiScale)
            };
            if (!ClientToScreen(hwnd, ref pt))
                throw new InvalidOperationException("ClientToScreen failed");
            int vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            int vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            int vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            int vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if (pt.X < vx || pt.X >= vx + vw || pt.Y < vy || pt.Y >= vy + vh)
                throw new InvalidOperationException("Target fast-click point outside virtual screen");
            if (!SetCursorPos(pt.X, pt.Y))
                throw new InvalidOperationException("SetCursorPos failed");
            Thread.Sleep(8);
            bool leftDown = false;
            try
            {
                SendOneMouse(MOUSEEVENTF_LEFTDOWN);
                leftDown = true;
                Thread.Sleep(Math.Max(10, holdMs));
                SendOneMouse(MOUSEEVENTF_LEFTUP);
                leftDown = false;
                if (postMs > 0) Thread.Sleep(postMs);
            }
            finally
            {
                if (leftDown) { try { SendOneMouse(MOUSEEVENTF_LEFTUP); } catch { } }
            }
        }

        public static void DragClientLogical(IntPtr hwnd, double x1, double y1, double x2, double y2, double uiScale, int steps)
        {
            EnsureFocused(hwnd, "DragClientLogical");
            MoveClientLogical(hwnd, x1, y1, uiScale);
            int vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            int vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            int vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            int vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            int nSteps = Math.Max(4, steps);
            bool leftDown = false;
            try
            {
                SendOneMouse(MOUSEEVENTF_LEFTDOWN);
                leftDown = true;
                Thread.Sleep(20);
                for (int i = 1; i <= nSteps; i++)
                {
                    double t = (double)i / (double)nSteps;
                    POINT pt = new POINT
                    {
                        X = (int)Math.Round((x1 + (x2 - x1) * t) * uiScale),
                        Y = (int)Math.Round((y1 + (y2 - y1) * t) * uiScale)
                    };
                    if (!ClientToScreen(hwnd, ref pt))
                        throw new InvalidOperationException("ClientToScreen failed during drag");
                    pt.X = Math.Max(vx + 2, Math.Min(vx + vw - 3, pt.X));
                    pt.Y = Math.Max(vy + 2, Math.Min(vy + vh - 3, pt.Y));
                    SetCursorPos(pt.X, pt.Y);
                    Thread.Sleep(14);
                }
                Thread.Sleep(18);
                SendOneMouse(MOUSEEVENTF_LEFTUP);
                leftDown = false;
                Thread.Sleep(24);
            }
            finally
            {
                if (leftDown) { try { SendOneMouse(MOUSEEVENTF_LEFTUP); } catch { } }
            }
        }

        public static void SendKeyCombo(IntPtr hwnd, bool ctrl, ushort vk)
        {
            EnsureFocused(hwnd, "SendKeyCombo");
            bool ctrlDown = false;
            bool keyDown = false;
            try
            {
                if (ctrl)
                {
                    SendOneKey(VK_CONTROL, 0);
                    ctrlDown = true;
                    Thread.Sleep(16);
                }
                SendOneKey(vk, 0);
                keyDown = true;
                Thread.Sleep(18);
                SendOneKey(vk, KEYEVENTF_KEYUP);
                keyDown = false;
                Thread.Sleep(16);
                if (ctrl)
                {
                    SendOneKey(VK_CONTROL, KEYEVENTF_KEYUP);
                    ctrlDown = false;
                    Thread.Sleep(16);
                }
            }
            finally
            {
                if (keyDown) { try { SendOneKey(vk, KEYEVENTF_KEYUP); } catch { } }
                if (ctrlDown) { try { SendOneKey(VK_CONTROL, KEYEVENTF_KEYUP); } catch { } }
            }
        }

        public static void SendUnicodeText(IntPtr hwnd, string text)
        {
            if (string.IsNullOrEmpty(text)) return;
            EnsureFocused(hwnd, "SendUnicodeText");
            int sz = Marshal.SizeOf(typeof(INPUT));
            foreach (char ch in text)
            {
                INPUT[] pair = new INPUT[2];
                pair[0].type = INPUT_KEYBOARD;
                pair[0].u.ki.wScan = (ushort)ch;
                pair[0].u.ki.dwFlags = KEYEVENTF_UNICODE;
                pair[1].type = INPUT_KEYBOARD;
                pair[1].u.ki.wScan = (ushort)ch;
                pair[1].u.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
                if (SendInput(2, pair, sz) != 2)
                    throw new InvalidOperationException("SendInput UNICODE failed");
                Thread.Sleep(18);
            }
        }

        public static void SendMouseWheel(IntPtr hwnd, double lx, double ly, double uiScale, int wheelDelta)
        {
            EnsureFocused(hwnd, "SendMouseWheel");
            MoveClientLogical(hwnd, lx, ly, uiScale);
            INPUT[] ev = new INPUT[1];
            ev[0].type = INPUT_MOUSE;
            ev[0].u.mi.dwFlags = MOUSEEVENTF_WHEEL;
            ev[0].u.mi.mouseData = unchecked((uint)wheelDelta);
            if (SendInput(1, ev, Marshal.SizeOf(typeof(INPUT))) != 1)
                throw new InvalidOperationException("SendInput MOUSEEVENTF_WHEEL failed");
            Thread.Sleep(30);
        }

        public static int[] MoveWindowClientLogical(IntPtr hwnd, int widthPt, int heightPt, int posX, int posY)
        {
            uint dpi = GetDpiForWindow(hwnd);
            if (dpi == 0) dpi = 96;
            int clientW = (int)Math.Round(widthPt * (dpi / 96.0));
            int clientH = (int)Math.Round(heightPt * (dpi / 96.0));
            RECT r = new RECT { Left = 0, Top = 0, Right = clientW, Bottom = clientH };
            AdjustWindowRectExForDpi(ref r, WS_OVERLAPPEDWINDOW, false, 0, dpi);
            int outerW = r.Right - r.Left;
            int outerH = r.Bottom - r.Top;
            if (!MoveWindow(hwnd, posX, posY, outerW, outerH, true))
                throw new InvalidOperationException("MoveWindow failed for " + widthPt + "x" + heightPt);
            Thread.Sleep(55);
            RECT actual;
            if (!GetClientRect(hwnd, out actual))
                throw new InvalidOperationException("GetClientRect failed after MoveWindow");
            return new int[] { actual.Right - actual.Left, actual.Bottom - actual.Top, (int)dpi };
        }

        public static void RequestClose(IntPtr hwnd)
        {
            PostMessageW(hwnd, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
        }

        public static void WriteSwatchPng(string path, int width, int height, int r, int g, int b)
        {
            using (var bmp = new Bitmap(width, height, PixelFormat.Format32bppArgb))
            {
                using (var gr = Graphics.FromImage(bmp))
                using (var brush = new System.Drawing.Drawing2D.LinearGradientBrush(
                    new Rectangle(0, 0, width, height),
                    Color.FromArgb(255, Math.Max(0, Math.Min(255, r)), Math.Max(0, Math.Min(255, g)), Math.Max(0, Math.Min(255, b))),
                    Color.FromArgb(255, Math.Max(0, Math.Min(255, r / 3 + 24)), Math.Max(0, Math.Min(255, g / 3 + 30)), Math.Max(0, Math.Min(255, b / 3 + 40))),
                    35f))
                {
                    gr.FillRectangle(brush, 0, 0, width, height);
                    using (var pen = new Pen(Color.FromArgb(220, 240, 244, 248), 3f))
                    {
                        gr.DrawRectangle(pen, 24, 24, width - 48, height - 48);
                        gr.DrawLine(pen, 24, height / 2, width - 24, height / 2);
                    }
                }
                bmp.Save(path, ImageFormat.Png);
            }
        }
    }
}
'@ -ReferencedAssemblies System.Drawing
}

[RastraStressPhase2.Win32Driver]::InitDpi()

# ==============================================================================
# HELPER FUNCTIONS (ISOLATION, SAFETY, IPC, INSPECT, TELEMETRY, OLS)
# ==============================================================================
function Read-HkcuRunSnapshot {
    $rk = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($script:RunRegSubKey, $false)
    if ($null -eq $rk) {
        return [pscustomobject]@{ Exists = $false; Data = $null; Kind = [Microsoft.Win32.RegistryValueKind]::String }
    }
    try {
        $raw = $rk.GetValue($script:RunRegValueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
        if ($null -eq $raw) {
            return [pscustomobject]@{ Exists = $false; Data = $null; Kind = [Microsoft.Win32.RegistryValueKind]::String }
        }
        return [pscustomobject]@{ Exists = $true; Data = [string]$raw; Kind = $rk.GetValueKind($script:RunRegValueName) }
    } finally {
        $rk.Dispose()
    }
}

function Test-HkcuRunUntouched {
    $cur = Read-HkcuRunSnapshot
    if ($script:PreRunValExisted) {
        return ($cur.Exists -and ([string]$cur.Data -eq [string]$script:PreRunValData) -and ($cur.Kind -eq $script:PreRunValKind))
    }
    return (-not $cur.Exists)
}

function ConvertTo-NativeArgument([string]$Value) {
    $escaped = [regex]::Replace($Value, '(\\*)"', { param($m) ($m.Groups[1].Value + $m.Groups[1].Value) + '\"' })
    $escaped = [regex]::Replace($escaped, '(\\+)$', { param($m) $m.Groups[1].Value + $m.Groups[1].Value })
    return '"' + $escaped + '"'
}

function New-IsolatedEnvDict([hashtable]$ExtraEnv = @{}) {
    $dict = New-Object 'System.Collections.Generic.Dictionary[string,string]'
    $dict['APPDATA'] = $script:IsolatedAppData
    $dict['LOCALAPPDATA'] = $script:IsolatedLocalAppData
    $dict['USERPROFILE'] = $script:IsolatedProfile
    $dict['HOME'] = $script:IsolatedProfile
    $dict['TEMP'] = $script:IsolatedTemp
    $dict['TMP'] = $script:IsolatedTemp
    $dict['RASTRA_TEST_OFFSCREEN_HOST'] = '1'
    foreach ($k in $ExtraEnv.Keys) {
        $dict[[string]$k] = [string]$ExtraEnv[$k]
    }
    return $dict
}

function Register-TrackedProcess([int]$ProcessId, [int64]$StartTicks, [Diagnostics.Process]$ProcessHandle = $null) {
    if ($ProcessId -le 0) {
        throw "SAFETY VIOLATION: Refusing to register invalid PID $ProcessId"
    }
    if ($StartTicks -le 0 -and $null -ne $ProcessHandle) {
        try {
            if (-not $ProcessHandle.HasExited) {
                $StartTicks = [int64]$ProcessHandle.StartTime.Ticks
            } else {
                return
            }
        } catch {
            # Still unable to read StartTime on a live child: terminate via handle and fail loud.
            try { if (-not $ProcessHandle.HasExited) { $ProcessHandle.Kill() } } catch {}
            throw "SAFETY VIOLATION: Could not read StartTime.Ticks for spawned PID $ProcessId; terminated handle and aborted."
        }
    }
    if ($StartTicks -le 0) {
        throw "SAFETY VIOLATION: Cannot track spawned PID $ProcessId without valid StartTime.Ticks"
    }
    $script:ActiveTrackedPids[$ProcessId] = $StartTicks
}

function Unregister-TrackedProcess([int]$ProcessId) {
    if ($script:ActiveTrackedPids.ContainsKey($ProcessId)) {
        $script:ActiveTrackedPids.Remove($ProcessId)
    }
}

function Stop-TrackedProcessTree {
    param(
        [Parameter(Mandatory = $true)][int]$ProcessId,
        [int]$WaitMs = 5000
    )
    if ($script:ForbiddenPids.ContainsKey($ProcessId)) {
        throw "SAFETY VIOLATION: Refusing to touch pre-existing rastra PID $ProcessId!"
    }
    if (-not $script:ActiveTrackedPids.ContainsKey($ProcessId)) {
        throw "SAFETY VIOLATION: Refusing to touch untracked PID $ProcessId!"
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
        try { $actualTicks = [int64]$proc.StartTime.Ticks } catch {
            Unregister-TrackedProcess -ProcessId $ProcessId
            return $true
        }
        if ($proc.ProcessName -ne "rastra" -or $actualTicks -ne $expectedTicks) {
            Unregister-TrackedProcess -ProcessId $ProcessId
            return $true
        }
        # Handle-based Kill() eliminates PID-reuse TOCTOU (no second PID lookup via taskkill/Stop-Process).
        try {
            $proc.Kill()
        } catch [System.InvalidOperationException] {
            # Process already exited between check and Kill().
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
        [Parameter(Mandatory = $true)][string[]]$Arguments,
        [int]$TimeoutMs = $script:ClientTimeoutMs
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $script:Binary
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.WorkingDirectory = $repoRoot
    $psi.Arguments = (($Arguments | ForEach-Object { ConvertTo-NativeArgument $_ }) -join ' ')
    $strip = New-Object 'System.Collections.Generic.List[string]'
    foreach ($ek in $psi.EnvironmentVariables.Keys) {
        if ($null -ne $ek -and ([string]$ek).StartsWith("RASTRA_", [StringComparison]::OrdinalIgnoreCase)) {
            $strip.Add([string]$ek)
        }
    }
    foreach ($sk in $strip) { [void]$psi.EnvironmentVariables.Remove($sk) }
    $envDict = New-IsolatedEnvDict
    foreach ($kv in $envDict.GetEnumerator()) {
        $psi.EnvironmentVariables[$kv.Key] = $kv.Value
    }

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    if (-not $proc.Start()) {
        $proc.Dispose()
        throw "Failed to start $($script:Binary)"
    }
    try { [RastraStressPhase2.Win32Driver]::AssignToKillJob($proc.Handle) } catch {}
    $procId = $proc.Id
    $startTicks = [int64]0
    try { $startTicks = [int64]$proc.StartTime.Ticks } catch {}
    Register-TrackedProcess -ProcessId $procId -StartTicks $startTicks -ProcessHandle $proc
    $sw = [Diagnostics.Stopwatch]::StartNew()
    try {
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $exited = $proc.WaitForExit($TimeoutMs)
        if (-not $exited) {
            $script:IpcTimeouts++
            [void](Stop-TrackedProcessTree -ProcessId $procId -WaitMs 5000)
            return [pscustomobject]@{
                Pid = $procId; ExitCode = -999; TimedOut = $true; Output = ""; Error = "TIMEOUT after ${TimeoutMs}ms"; ElapsedMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
            }
        }
        $proc.WaitForExit()
        $stdout = if ($outTask.Wait(2000)) { $outTask.Result } else { "" }
        $stderr = if ($errTask.Wait(2000)) { $errTask.Result } else { "" }
        return [pscustomobject]@{
            Pid = $procId; ExitCode = $proc.ExitCode; TimedOut = $false; Output = $stdout; Error = $stderr; ElapsedMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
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
    param([Parameter(Mandatory = $true)][string]$JsonLine, [int]$TimeoutMs = 8000)
    $bytes = [Text.Encoding]::UTF8.GetBytes($JsonLine.TrimEnd("`r", "`n") + "`n")
    return [RastraStressPhase2.Win32Driver]::SendRawPipeFrame($script:PipeShort, $bytes, $TimeoutMs)
}

function Assert-DaemonAlive {
    if ($null -eq $script:DaemonProcess) { throw "Test daemon process handle is null" }
    $script:DaemonProcess.Refresh()
    if ($script:DaemonProcess.HasExited) {
        throw "CRITICAL: Isolated test daemon PID $($script:DaemonPid) exited prematurely (code $($script:DaemonProcess.ExitCode))!"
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
    if ($script:LastDaemonUptimeMs -ge 0 -and $up -lt $script:LastDaemonUptimeMs) {
        $script:UptimeMonotonicViolations++
        $script:Failures.Add("Non-monotonic daemon uptime_ms: prev=$($script:LastDaemonUptimeMs) cur=$up")
    }
    $script:LastDaemonUptimeMs = $up
    return $st
}

function Get-TestDaemonMetrics {
    $r = Invoke-RastraSync -Arguments @("metrics", "--socket", $script:PipeFull) -TimeoutMs $script:ClientTimeoutMs
    if ($r.TimedOut -or $r.ExitCode -ne 0) {
        throw "metrics IPC failed (exit=$($r.ExitCode), timedOut=$($r.TimedOut)): $($r.Error) $($r.Output)"
    }
    $m = ($r.Output | Out-String).Trim() | ConvertFrom-Json
    $frames = [int64]$m.frames
    if ($script:MinDaemonFrames -lt 0) { $script:MinDaemonFrames = $frames }
    if ($frames -gt $script:MaxDaemonFrames) { $script:MaxDaemonFrames = $frames }
    return $m
}

function Get-ProcessTelemetry([int]$TargetPid) {
    $proc = Get-Process -Id $TargetPid -ErrorAction Stop
    try {
        $proc.Refresh()
        $wsPrivMiB = -1.0
        try {
            $cim = @(Get-CimInstance -ClassName "Win32_PerfFormattedData_PerfProc_Process" -Filter "IDProcess=$TargetPid" -ErrorAction Stop)
            if ($cim.Count -ge 1) {
                $wsPrivMiB = [math]::Round([double]$cim[0].WorkingSetPrivate / 1MB, 3)
            }
        } catch {
            Write-Warning "Win32_PerfFormattedData_PerfProc_Process query failed for PID ${TargetPid}: $($_.Exception.Message)"
            $wsPrivMiB = -1.0
        }
        $gdi = [int][RastraStressPhase2.Win32Driver]::GetGuiResources($proc.Handle, 0)
        $usr = [int][RastraStressPhase2.Win32Driver]::GetGuiResources($proc.Handle, 1)
        return [pscustomobject]@{
            PrivateBytesMiB = [math]::Round($proc.PrivateMemorySize64 / 1MB, 3)
            WorkingSetPrivateMiB = $wsPrivMiB
            WorkingSetMiB = [math]::Round($proc.WorkingSet64 / 1MB, 3)
            HandleCount = [int]$proc.HandleCount
            GdiObjects = $gdi
            UserObjects = $usr
            ThreadCount = [int]$proc.Threads.Count
            CpuSec = [math]::Round($proc.TotalProcessorTime.TotalSeconds, 3)
        }
    } finally {
        $proc.Dispose()
    }
}

function Measure-TelemetrySample {
    param(
        [double]$ElapsedSec,
        [string]$PhaseNote = ""
    )
    Assert-DaemonAlive
    $st = Get-TestDaemonStatus
    $mt = Get-TestDaemonMetrics
    $dt = Get-ProcessTelemetry -TargetPid $script:DaemonPid

    $guiActive = $false
    $gPid = 0
    $gPriv = 0.0
    $gWsPriv = 0.0
    $gWs = 0.0
    $gHnd = 0
    $gGdi = 0
    $gUsr = 0
    $gThr = 0
    $gPres = [int64]0

    if ($script:ActiveGuiPid -gt 0 -and $null -ne $script:ActiveGuiProc) {
        try {
            $script:ActiveGuiProc.Refresh()
            if (-not $script:ActiveGuiProc.HasExited) {
                $gt = Get-ProcessTelemetry -TargetPid $script:ActiveGuiPid
                $guiActive = $true
                $gPid = $script:ActiveGuiPid
                $gPriv = $gt.PrivateBytesMiB
                $gWsPriv = $gt.WorkingSetPrivateMiB
                $gWs = $gt.WorkingSetMiB
                $gHnd = $gt.HandleCount
                $gGdi = $gt.GdiObjects
                $gUsr = $gt.UserObjects
                $gThr = $gt.ThreadCount
                $gPres = $script:LastGuiPresentId
            }
        } catch {
            # GUI may have closed right on the boundary.
        }
    }

    $sample = [pscustomobject]@{
        Utc = [DateTime]::UtcNow.ToString("o")
        ElapsedSec = [math]::Round($ElapsedSec, 1)
        Cycle = $script:CurrentCycle
        Axis = $script:CurrentAxis
        Phase = $PhaseNote
        DaemonPrivateBytesMiB = $dt.PrivateBytesMiB
        DaemonWorkingSetPrivateMiB = $dt.WorkingSetPrivateMiB
        DaemonWorkingSetMiB = $dt.WorkingSetMiB
        DaemonHandleCount = $dt.HandleCount
        DaemonGdiObjects = $dt.GdiObjects
        DaemonUserObjects = $dt.UserObjects
        DaemonThreadCount = $dt.ThreadCount
        DaemonCpuSec = $dt.CpuSec
        DaemonUptimeMs = [int64]$st.uptime_ms
        DaemonFrameCount = [int64]$mt.frames
        GuiActive = $guiActive
        GuiPid = $gPid
        GuiPrivateBytesMiB = $gPriv
        GuiWorkingSetPrivateMiB = $gWsPriv
        GuiWorkingSetMiB = $gWs
        GuiHandleCount = $gHnd
        GuiGdiObjects = $gGdi
        GuiUserObjects = $gUsr
        GuiThreadCount = $gThr
        GuiPresentId = $gPres
        GuiLaunches = $script:GuiLaunches
        GuiCleanCloses = $script:GuiCleanCloses
        TotalClicks = $script:TotalClicks
        TotalKeyInputs = $script:TotalKeyInputs
        TotalWheelInputs = $script:TotalWheelInputs
        TotalResizes = $script:TotalResizes
        FxStormClicks = $script:FxStormClicks
        Errors = $script:ErrorsCount
    }
    $script:Samples.Add($sample)

    $inv = [Globalization.CultureInfo]::InvariantCulture
    $line = [string]::Format($inv,
        "[{0,6:F1}s] C{1,2} D(Priv={2,6:F2} WSPriv={3,6:F2} Hnd={4,3} GDI={5,2} USR={6,2} Thr={7,2} Fr={8}) G(Act={9} WSPriv={10,6:F2} GDI={11,2} USR={12,2}) Open/Cls={13}/{14} Clks={15} Err={16} [{17}]",
        [object[]]@(
            $sample.ElapsedSec, $sample.Cycle,
            $sample.DaemonPrivateBytesMiB, $sample.DaemonWorkingSetPrivateMiB,
            $sample.DaemonHandleCount, $sample.DaemonGdiObjects, $sample.DaemonUserObjects, $sample.DaemonThreadCount, $sample.DaemonFrameCount,
            $(if ($sample.GuiActive) { "1" } else { "0" }), $sample.GuiWorkingSetPrivateMiB, $sample.GuiGdiObjects, $sample.GuiUserObjects,
            $sample.GuiLaunches, $sample.GuiCleanCloses, $sample.TotalClicks, $sample.Errors, $sample.Phase
        ))
    Write-Host $line

    if (-not [string]::IsNullOrWhiteSpace($CsvOut)) {
        $csvDir = Split-Path -Parent $CsvOut
        if (-not [string]::IsNullOrWhiteSpace($csvDir)) {
            New-Item -ItemType Directory -Force -Path $csvDir | Out-Null
        }
        $sample | Export-Csv -Path $CsvOut -NoTypeInformation -Append:($script:Samples.Count -gt 1)
    }
    return $sample
}

function Maybe-SampleTelemetry {
    param(
        [Diagnostics.Stopwatch]$SoakSw,
        [ref]$NextSampleSec,
        [string]$PhaseNote
    )
    if ($SoakSw.Elapsed.TotalSeconds -ge $NextSampleSec.Value) {
        [void](Measure-TelemetrySample -ElapsedSec $SoakSw.Elapsed.TotalSeconds -PhaseNote $PhaseNote)
        $NextSampleSec.Value = [Math]::Floor($SoakSw.Elapsed.TotalSeconds / $SampleIntervalSec) * $SampleIntervalSec + $SampleIntervalSec
    }
}

function Compute-OlsLinearRegression {
    param([double[]]$X, [double[]]$Y)
    $n = $X.Count
    if ($n -lt 2 -or $Y.Count -ne $n) {
        return [pscustomobject]@{ N = $n; Slope = 0.0; Intercept = 0.0; R2 = 0.0 }
    }
    $sumX = 0.0; $sumY = 0.0
    for ($i = 0; $i -lt $n; $i++) { $sumX += $X[$i]; $sumY += $Y[$i] }
    $meanX = $sumX / $n
    $meanY = $sumY / $n
    $sxx = 0.0; $sxy = 0.0; $syy = 0.0
    for ($i = 0; $i -lt $n; $i++) {
        $dx = $X[$i] - $meanX
        $dy = $Y[$i] - $meanY
        $sxx += ($dx * $dx)
        $sxy += ($dx * $dy)
        $syy += ($dy * $dy)
    }
    if ($sxx -le 1e-12) {
        return [pscustomobject]@{ N = $n; Slope = 0.0; Intercept = [math]::Round($meanY, 4); R2 = 0.0 }
    }
    $slope = $sxy / $sxx
    $intercept = $meanY - ($slope * $meanX)
    $r2 = if ($syy -gt 1e-12) { ($sxy * $sxy) / ($sxx * $syy) } else { 0.0 }
    return [pscustomobject]@{
        N = $n
        Slope = [math]::Round($slope, 4)
        Intercept = [math]::Round($intercept, 4)
        R2 = [math]::Round($r2, 4)
    }
}

function Get-MedianValue([double[]]$Values) {
    if ($null -eq $Values -or $Values.Count -eq 0) { return 0.0 }
    $sorted = @($Values | Sort-Object)
    $n = $sorted.Count
    if (($n % 2) -eq 1) {
        return [math]::Round([double]$sorted[[int][Math]::Floor($n / 2)], 3)
    }
    return [math]::Round(([double]$sorted[($n / 2) - 1] + [double]$sorted[$n / 2]) * 0.5, 3)
}

function Read-InspectJson {
    $script:LastReadInspectErr = ""
    for ($i = 0; $i -lt 15; $i++) {
        if (-not [IO.File]::Exists($script:InspectFile)) {
            $script:LastReadInspectErr = "inspect file not yet created"
            Start-Sleep -Milliseconds 15
            continue
        }
        try {
            $fs = [IO.File]::Open(
                $script:InspectFile,
                [IO.FileMode]::Open,
                [IO.FileAccess]::Read,
                ([IO.FileShare]::ReadWrite -bor [IO.FileShare]::Delete)
            )
            $sr = $null
            try {
                $sr = New-Object IO.StreamReader($fs, [Text.Encoding]::UTF8)
                $raw = $sr.ReadToEnd()
            } finally {
                if ($null -ne $sr) { $sr.Dispose() }
                $fs.Dispose()
            }
            if (-not [string]::IsNullOrWhiteSpace($raw)) {
                $obj = $raw | ConvertFrom-Json
                if ($null -ne $obj -and $null -ne $obj.present_id) {
                    $script:LastGuiPresentId = [int64]$obj.present_id
                }
                return $obj
            }
            $script:LastReadInspectErr = "inspect file empty"
        } catch {
            $script:LastReadInspectErr = $_.Exception.Message
            Start-Sleep -Milliseconds 15
        }
    }
    return $null
}

function Wait-InspectCondition([string]$Label, [scriptblock]$Predicate, [int]$TimeoutMs = 8000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $last = $null
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        Assert-DaemonAlive
        if ($null -ne $script:ActiveGuiProc -and $script:ActiveGuiProc.HasExited) {
            $script:GuiCrashes++
            $gErr = if ($null -ne $script:ActiveGuiHandle) { $script:ActiveGuiHandle.ReadStderrTail(1500) } else { "" }
            throw "GUI PID $($script:ActiveGuiPid) exited unexpectedly (code $($script:ActiveGuiProc.ExitCode)) while waiting for '$Label'. stderr: $gErr"
        }
        $snap = Read-InspectJson
        if ($null -ne $snap) {
            $last = $snap
            if (& $Predicate $snap) { return $snap }
        }
        Start-Sleep -Milliseconds 20
    }
    $diag = if ($null -ne $last) {
        "present=$($last.present_id) view=$($last.view) theme=$($last.theme_id) filter=$($last.filter) purity=$($last.purity) filters=$($last.filters_open) drawer=$($last.studio_drawer_open) saved=$($last.saved_count) fx_cat=$($last.fx_category) fx_id=$($last.selected_fx_id) pend=$($last.preview_pending) busy=$($last.ipc_busy) vp=$($last.viewport_w)x$($last.viewport_h) status='$($last.status)'"
    } else {
        "no inspect JSON ($($script:LastReadInspectErr))"
    }
    throw "Timed out ($TimeoutMs ms) waiting for '$Label'. Last state: $diag"
}

function Get-HitRect($Snap, [string]$ActionName) {
    $hitMatches = @($Snap.hits | Where-Object { $_.action -eq $ActionName })
    if ($hitMatches.Count -eq 0) {
        $avail = ($Snap.hits | Select-Object -ExpandProperty action) -join ', '
        throw "Hit action '$ActionName' not found (view=$($Snap.view), present=$($Snap.present_id)). Avail: $avail"
    }
    return $hitMatches[$hitMatches.Count - 1]
}

function Click-Rect($Snap, $Rect) {
    if ($Rect.action -eq 'SetRenderScale:254' -or $Rect.action -eq 'SetRenderScale:255') {
        throw "SAFETY VIOLATION: Refusing to click LAUNCH AT LOGIN action '$($Rect.action)'!"
    }
    $cx = [double]$Rect.x + ([double]$Rect.w * 0.5)
    $cy = [double]$Rect.y + ([double]$Rect.h * 0.5)
    [RastraStressPhase2.Win32Driver]::ClickClientLogical($script:ActiveGuiHwnd, $cx, $cy, [double]$Snap.ui_scale)
    $script:TotalClicks++
    $script:CycleClicks++
}

function Click-Action($Snap, [string]$ActionName) {
    if ($ActionName -eq 'SetRenderScale:254' -or $ActionName -eq 'SetRenderScale:255') {
        throw "SAFETY VIOLATION: Refusing to click LAUNCH AT LOGIN action '$ActionName'!"
    }
    $h = Get-HitRect $Snap $ActionName
    Click-Rect $Snap $h
    return $h
}

function FastClick-Rect($Snap, $Rect, [int]$HoldMs = 16, [int]$PostMs = 45) {
    if ($Rect.action -eq 'SetRenderScale:254' -or $Rect.action -eq 'SetRenderScale:255') {
        throw "SAFETY VIOLATION: Refusing to fast-click LAUNCH AT LOGIN action '$($Rect.action)'!"
    }
    $cx = [double]$Rect.x + ([double]$Rect.w * 0.5)
    $cy = [double]$Rect.y + ([double]$Rect.h * 0.5)
    [RastraStressPhase2.Win32Driver]::FastClickClientLogical($script:ActiveGuiHwnd, $cx, $cy, [double]$Snap.ui_scale, $HoldMs, $PostMs)
    $script:TotalClicks++
    $script:CycleClicks++
}

function Send-Key($Ctrl, [uint16]$Vk) {
    [RastraStressPhase2.Win32Driver]::SendKeyCombo($script:ActiveGuiHwnd, [bool]$Ctrl, $Vk)
    $script:TotalKeyInputs++
}

function Send-Text([string]$Text) {
    [RastraStressPhase2.Win32Driver]::SendUnicodeText($script:ActiveGuiHwnd, $Text)
    $script:TotalKeyInputs += $Text.Length
}

function Send-Wheel($Snap, [double]$Lx, [double]$Ly, [int]$Delta) {
    [RastraStressPhase2.Win32Driver]::SendMouseWheel($script:ActiveGuiHwnd, $Lx, $Ly, [double]$Snap.ui_scale, $Delta)
    $script:TotalWheelInputs++
}

function Send-Drag($Snap, [double]$X1, [double]$Y1, [double]$X2, [double]$Y2, [int]$Steps = 8) {
    [RastraStressPhase2.Win32Driver]::DragClientLogical($script:ActiveGuiHwnd, $X1, $Y1, $X2, $Y2, [double]$Snap.ui_scale, $Steps)
    $script:TotalDrags++
}

function Dismiss-ToastIfVisible($Snap) {
    if ($Snap.status_visible) {
        Send-Key $false 0x1B
        return (Wait-InspectCondition "Dismiss toast via Esc" { param($s) -not $s.status_visible } 4000)
    }
    return $Snap
}

function Initialize-SeedAssets {
    [void][IO.Directory]::CreateDirectory($script:IsolatedAppData)
    [void][IO.Directory]::CreateDirectory($script:IsolatedLocalAppData)
    [void][IO.Directory]::CreateDirectory($script:IsolatedProfile)
    [void][IO.Directory]::CreateDirectory($script:IsolatedTemp)
    [void][IO.Directory]::CreateDirectory($script:FixturesDir)
    [void][IO.Directory]::CreateDirectory($script:ResolvedDir)

    $auroraPng = Join-Path $script:FixturesDir "seed_aurora.png"
    $nebulaPng = Join-Path $script:FixturesDir "seed_nebula.png"

    foreach ($spec in @(
        @{ Shader = "aurora"; Path = $auroraPng; Time = "2.0" },
        @{ Shader = "nebula"; Path = $nebulaPng; Time = "3.0" }
    )) {
        $r = Invoke-RastraSync -Arguments @(
            "smoke-render", $spec.Shader, $spec.Path,
            "--width", "1280", "--height", "720", "--time", $spec.Time, "--cpu"
        ) -TimeoutMs 45000
        if ($r.TimedOut -or $r.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $spec.Path)) {
            throw "Failed to render seed PNG $($spec.Shader): exit=$($r.ExitCode) err=$($r.Error)"
        }
    }

    # Pre-seed 14 local saved wallpapers (15 with dynamic per-cycle PNG -> 810pt > 654pt viewport) so SAVED drawer wheel-scroll always activates.
    $baseUtc = [DateTime]::UtcNow.AddMinutes(-30)
    Copy-Item -LiteralPath $auroraPng -Destination (Join-Path $script:ResolvedDir "seed_aurora_00.png") -Force
    Copy-Item -LiteralPath $nebulaPng -Destination (Join-Path $script:ResolvedDir "seed_nebula_01.png") -Force
    [IO.File]::SetLastWriteTimeUtc((Join-Path $script:ResolvedDir "seed_aurora_00.png"), $baseUtc)
    [IO.File]::SetLastWriteTimeUtc((Join-Path $script:ResolvedDir "seed_nebula_01.png"), $baseUtc.AddSeconds(30))

    $swatches = @(
        @{ name = "bauhaus_cobalt_02.png";     r = 42;  g = 94;  b = 178 },
        @{ name = "vermilion_studio_03.png";   r = 198; g = 72;  b = 54  },
        @{ name = "celadon_atelier_04.png";    r = 104; g = 148; b = 124 },
        @{ name = "limestone_grid_05.png";     r = 204; g = 190; b = 166 },
        @{ name = "ochre_monolith_06.png";     r = 186; g = 134; b = 62  },
        @{ name = "obsidian_prism_07.png";     r = 48;  g = 56;  b = 74  },
        @{ name = "alpine_ridge_08.png";       r = 56;  g = 104; b = 162 },
        @{ name = "terrace_dawn_09.png";       r = 192; g = 118; b = 96  },
        @{ name = "slate_horizon_10.png";      r = 68;  g = 84;  b = 104 },
        @{ name = "brass_pavilion_11.png";     r = 156; g = 132; b = 58  },
        @{ name = "nordic_fjord_12.png";       r = 52;  g = 116; b = 142 },
        @{ name = "concrete_studio_13.png";    r = 136; g = 140; b = 146 }
    )
    for ($i = 0; $i -lt $swatches.Count; $i++) {
        $sw = $swatches[$i]
        $dest = Join-Path $script:ResolvedDir $sw.name
        [RastraStressPhase2.Win32Driver]::WriteSwatchPng($dest, 640, 360, $sw.r, $sw.g, $sw.b)
        [IO.File]::SetLastWriteTimeUtc($dest, $baseUtc.AddSeconds(60 + $i * 30))
    }

    return [pscustomobject]@{
        AuroraPng = $auroraPng
        NebulaPng = $nebulaPng
    }
}

# ==============================================================================
# AXIS A: LIVE GUI OPEN & CLEAN CLOSE CHURN
# ==============================================================================
function Open-LiveGuiCycle([int]$CycleIdx) {
    $script:CurrentAxis = "axisA_open"
    $script:CycleClicks = 0
    $script:LastGuiPresentId = 0

    if ([IO.File]::Exists($script:InspectFile)) {
        try { [IO.File]::Delete($script:InspectFile) } catch {}
    }

    $launchSw = [Diagnostics.Stopwatch]::StartNew()
    $envDict = New-IsolatedEnvDict @{ 'RASTRA_UI_TEST_INSPECT_FILE' = $script:InspectFile }
    $guiOut = Join-Path $script:TempRoot ("gui_c{0}.out.log" -f $CycleIdx)
    $guiErr = Join-Path $script:TempRoot ("gui_c{0}.err.log" -f $CycleIdx)
    $guiArgs = "gui --socket `"$($script:PipeFull)`" --view library --theme twilight_slate"

    $script:ActiveGuiHandle = [RastraStressPhase2.Win32Driver]::StartIsolated($script:Binary, $guiArgs, $repoRoot, $envDict, $guiOut, $guiErr)
    $script:ActiveGuiProc = $script:ActiveGuiHandle.Process
    $script:ActiveGuiPid = $script:ActiveGuiHandle.Pid
    Register-TrackedProcess -ProcessId $script:ActiveGuiPid -StartTicks $script:ActiveGuiHandle.StartTicks -ProcessHandle $script:ActiveGuiProc
    $script:GuiLaunches++

    $hwnd = [IntPtr]::Zero
    $winSw = [Diagnostics.Stopwatch]::StartNew()
    while ($winSw.ElapsedMilliseconds -lt 10000) {
        if ($script:ActiveGuiProc.HasExited) {
            $script:GuiCrashes++
            $errText = $script:ActiveGuiHandle.ReadStderrTail(1500)
            throw "GUI cycle #$CycleIdx exited before creating window (code $($script:ActiveGuiProc.ExitCode)): $errText"
        }
        $hwnd = [RastraStressPhase2.Win32Driver]::FindRastraWindow($script:ActiveGuiPid)
        if ($hwnd -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 30
    }
    if ($hwnd -eq [IntPtr]::Zero) {
        throw "GUI cycle #$CycleIdx did not open visible RastraUiWindow within 10s"
    }
    $script:ActiveGuiHwnd = $hwnd

    $snap = Wait-InspectCondition "GUI cycle #$CycleIdx ready snapshot" {
        param($s) ($s.present_id -ge 1) -and $s.daemon_running -and ($s.items_count -gt 0) -and ($null -ne $s.selected_id)
    } 12000
    $launchSw.Stop()

    [RastraStressPhase2.Win32Driver]::EnsureFocused($script:ActiveGuiHwnd, "cycle-$CycleIdx-start")
    return [pscustomobject]@{
        Snap = $snap
        LaunchMs = [math]::Round($launchSw.Elapsed.TotalMilliseconds, 1)
    }
}

function Close-LiveGuiCycle([int]$CycleIdx, [double]$StartElapsedSec, [double]$LaunchMs, [Diagnostics.Stopwatch]$SoakSw) {
    $script:CurrentAxis = "axisA_close"
    $guiTelem = Get-ProcessTelemetry -TargetPid $script:ActiveGuiPid
    $finalPres = $script:LastGuiPresentId
    $closingPid = $script:ActiveGuiPid

    $closeSw = [Diagnostics.Stopwatch]::StartNew()
    [RastraStressPhase2.Win32Driver]::RequestClose($script:ActiveGuiHwnd)
    $exited = $script:ActiveGuiProc.WaitForExit(8000)
    $closeSw.Stop()
    if (-not $exited) {
        throw "GUI cycle #$CycleIdx (PID $closingPid) hung on WM_CLOSE (> 8s)"
    }
    $exitCode = [int]$script:ActiveGuiProc.ExitCode
    if ($exitCode -ne 0) {
        $errText = $script:ActiveGuiHandle.ReadStderrTail(1500)
        throw "GUI cycle #$CycleIdx (PID $closingPid) exited with non-zero code $exitCode : $errText"
    }

    Unregister-TrackedProcess -ProcessId $closingPid
    $script:ActiveGuiHandle.Dispose()
    $script:ActiveGuiHandle = $null
    $script:ActiveGuiProc = $null
    $script:ActiveGuiPid = 0
    $script:ActiveGuiHwnd = [IntPtr]::Zero
    $script:GuiCleanCloses++

    # Verify GUI process is fully gone -> 0.0 MiB GUI RAM when closed.
    $stillAlive = Get-Process -Id $closingPid -ErrorAction SilentlyContinue
    $closedRamMiB = 0.0
    if ($null -ne $stillAlive) {
        try {
            if ($stillAlive.ProcessName -eq "rastra") {
                $closedRamMiB = [math]::Round($stillAlive.WorkingSet64 / 1MB, 3)
                throw "Closed GUI PID $closingPid is still alive with ${closedRamMiB} MiB!"
            }
        } finally {
            $stillAlive.Dispose()
        }
    }

    # Remove per-cycle GUI logs to prevent temp bloat across 30+ cycles.
    foreach ($lf in @(
        (Join-Path $script:TempRoot ("gui_c{0}.out.log" -f $CycleIdx)),
        (Join-Path $script:TempRoot ("gui_c{0}.err.log" -f $CycleIdx))
    )) {
        if ([IO.File]::Exists($lf)) { try { [IO.File]::Delete($lf) } catch {} }
    }

    $daemonAfter = Get-ProcessTelemetry -TargetPid $script:DaemonPid
    $rec = [pscustomobject]@{
        Cycle = $CycleIdx
        StartElapsedSec = [math]::Round($StartElapsedSec, 1)
        EndElapsedSec = [math]::Round($SoakSw.Elapsed.TotalSeconds, 1)
        GuiPid = $closingPid
        LaunchMs = $LaunchMs
        CloseMs = [math]::Round($closeSw.Elapsed.TotalMilliseconds, 1)
        ExitCode = $exitCode
        ClosedGuiRamMiB = $closedRamMiB
        GuiPrivateBytesMiB = $guiTelem.PrivateBytesMiB
        GuiWorkingSetPrivateMiB = $guiTelem.WorkingSetPrivateMiB
        GuiWorkingSetMiB = $guiTelem.WorkingSetMiB
        GuiHandleCount = $guiTelem.HandleCount
        GuiGdiObjects = $guiTelem.GdiObjects
        GuiUserObjects = $guiTelem.UserObjects
        GuiThreadCount = $guiTelem.ThreadCount
        FinalPresentId = $finalPres
        ClicksInCycle = $script:CycleClicks
        DaemonPrivateBytesAfterCloseMiB = $daemonAfter.PrivateBytesMiB
        DaemonWorkingSetPrivateAfterCloseMiB = $daemonAfter.WorkingSetPrivateMiB
        DaemonHandleCountAfterClose = $daemonAfter.HandleCount
        DaemonGdiAfterClose = $daemonAfter.GdiObjects
        DaemonUserAfterClose = $daemonAfter.UserObjects
        DaemonThreadsAfterClose = $daemonAfter.ThreadCount
    }
    $script:GuiCycles.Add($rec)
    return $rec
}

# ==============================================================================
# AXIS B: STUDIO RAPID FX STORM + SLIDERS/POST-FX + A/B SPLIT + SAVED DRAWER CHURN
# ==============================================================================
function Invoke-AxisB-StudioFxAndSaved($Snap, [int]$CycleIdx, $Seeds, [Diagnostics.Stopwatch]$SoakSw, [ref]$NextSampleSec) {
    $script:CurrentAxis = "axisB_studio_fx_saved"
    [void](Click-Action $Snap 'TabStudio')
    $Snap = Wait-InspectCondition "Enter STUDIO" { param($s) $s.view -eq 'studio' } 5000
    $Snap = Dismiss-ToastIfVisible $Snap

    # 1) SAVED Drawer churn: save new PNG on disk -> open -> scroll -> select -> quick-apply -> close -> delete -> reopen -> verify count -> close.
    $dynPath = Join-Path $script:ResolvedDir ("soak_dyn_c{0:d3}.png" -f $CycleIdx)
    $srcSeed = if (($CycleIdx % 2) -eq 0) { $Seeds.AuroraPng } else { $Seeds.NebulaPng }
    Copy-Item -LiteralPath $srcSeed -Destination $dynPath -Force
    [IO.File]::SetLastWriteTimeUtc($dynPath, [DateTime]::UtcNow)

    [void](Click-Action $Snap 'ToggleStudioDrawer')
    $Snap = Wait-InspectCondition "SAVED drawer opens with dynamic PNG" {
        param($s) $s.studio_drawer_open -and ([int]$s.saved_count -ge 15)
    } 6000
    $countWithDyn = [int]$Snap.saved_count

    # Scroll SAVED drawer down & back up if scrollable
    $savedRows = @($Snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })
    if ($savedRows.Count -ge 2) {
        $r0 = $savedRows[0]
        $rx = [double]$r0.x + [double]$r0.w * 0.5
        $ry = [double]$r0.y + [double]$r0.h * 0.5
        if ([double]$Snap.studio_drawer_max_scroll_y -gt 10.0) {
            Send-Wheel $Snap $rx $ry -240
            Send-Wheel $Snap $rx $ry 240
            $Snap = Read-InspectJson
            $savedRows = @($Snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })
        }
        # Select saved asset onto Studio canvas
        $pickRow = $savedRows[0]
        $pickId = $pickRow.action.Substring('SelectSavedAsset:'.Length)
        Click-Rect $Snap $pickRow
        $Snap = Wait-InspectCondition "Select saved photo onto Studio canvas" {
            param($s) ($s.selected_id -eq $pickId) -and (-not $s.selected_is_shader) -and ([int]$s.hero_image_id -gt 0)
        } 6000

        # Quick-apply [>] from SAVED drawer to daemon
        $applyRows = @($Snap.hits | Where-Object { $_.action -match '^ApplySavedAsset:[0-9a-f]{16}$' })
        if ($applyRows.Count -ge 1) {
            $appRow = $applyRows[0]
            $appId = $appRow.action.Substring('ApplySavedAsset:'.Length)
            Click-Rect $Snap $appRow
            $Snap = Wait-InspectCondition "Quick-apply [>] from SAVED drawer completes" {
                param($s) (-not $s.ipc_busy) -and ($s.applied_id -eq $appId) -and (-not $s.status_is_error)
            } 12000
        }
    }

    # Close drawer, delete dynamic PNG from disk, reopen to verify clean refresh/removal, then close.
    [void](Click-Action $Snap 'ToggleStudioDrawer')
    $Snap = Wait-InspectCondition "Close SAVED drawer before delete" { param($s) -not $s.studio_drawer_open } 4000
    if ([IO.File]::Exists($dynPath)) { [IO.File]::Delete($dynPath) }

    [void](Click-Action $Snap 'ToggleStudioDrawer')
    $Snap = Wait-InspectCondition "Re-open SAVED drawer after delete reflects count drop" {
        param($s) $s.studio_drawer_open -and ([int]$s.saved_count -lt $countWithDyn)
    } 6000
    # Re-select AND quick-apply an existing retained photo so both Studio and daemon hold a valid file after deletion
    $remainingRows = @($Snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })
    if ($remainingRows.Count -ge 1) {
        $keepId = $remainingRows[0].action.Substring('SelectSavedAsset:'.Length)
        Click-Rect $Snap $remainingRows[0]
        $Snap = Wait-InspectCondition "Select retained photo after delete" {
            param($s) ($s.selected_id -eq $keepId) -and (-not $s.selected_is_shader)
        } 6000
        $keepApplyRows = @($Snap.hits | Where-Object { $_.action -eq "ApplySavedAsset:$keepId" })
        if ($keepApplyRows.Count -ge 1) {
            Click-Rect $Snap $keepApplyRows[0]
            $Snap = Wait-InspectCondition "Apply retained photo after delete" {
                param($s) (-not $s.ipc_busy) -and ($s.applied_id -eq $keepId) -and (-not $s.status_is_error)
            } 12000
        }
    }
    [void](Click-Action $Snap 'ToggleStudioDrawer')
    $Snap = Wait-InspectCondition "Close SAVED drawer after churn" { param($s) -not $s.studio_drawer_open } 4000
    $script:SavedDrawerCycles++
    $Snap = Dismiss-ToastIfVisible $Snap

    Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisB-saved"

    # 2) Rapid FX Storm (5-10 clicks/sec burst across ALL 9 categories: GRID..LIVE).
    $catLabels = @('GRID','PRINT','GEO','GLASS','LIGHT','PAINT','GLITCH','WARP','LIVE')
    $picksPerCat = 3
    $stormSw = [Diagnostics.Stopwatch]::StartNew()
    $lastKind = ""
    $lastCode = -1

    for ($ci = 0; $ci -lt 9; $ci++) {
        $catCode = ($ci + $CycleIdx) % 9
        $wantCat = $catLabels[$catCode]
        $catHit = Get-HitRect $Snap "SetFxCategory:$catCode"
        FastClick-Rect $Snap $catHit 14 20
        $Snap = Wait-InspectCondition "FX category -> $wantCat" { param($s) $s.fx_category -eq $wantCat } 4000
        [void]$script:CategoriesCovered.Add($wantCat)

        for ($pi = 0; $pi -lt $picksPerCat; $pi++) {
            $fxHits = if ($catCode -eq 8) {
                @($Snap.hits | Where-Object { $_.action -match '^SelectLiveFx:\d+$' })
            } else {
                @($Snap.hits | Where-Object { $_.action -match '^SelectStudioFx:\d+$' -and $_.action -ne 'SelectStudioFx:0' })
            }
            if ($fxHits.Count -eq 0) { break }
            $fh = $fxHits[($CycleIdx * 3 + $pi) % $fxHits.Count]
            $prevPres = [int64]$Snap.present_id
            FastClick-Rect $Snap $fh 14 36
            $script:FxStormClicks++
            if ($fh.action.StartsWith('SelectLiveFx:')) {
                $lastKind = 'live'
                $lastCode = [int]$fh.action.Substring('SelectLiveFx:'.Length)
            } else {
                $lastKind = 'studio'
                $lastCode = [int]$fh.action.Substring('SelectStudioFx:'.Length)
            }
            # Wait 1 frame so bottom-anchored FX slab height updates (e.g. LIVE -> GRID) never leave stale hit rects.
            $Snap = Wait-InspectCondition "FX storm frame advance" { param($s) [int64]$s.present_id -gt $prevPres } 2000
        }
    }
    $stormSw.Stop()
    $script:FxStormDurationMs += $stormSw.ElapsedMilliseconds

    # Verify latest-wins settles cleanly without UI freeze or error toast.
    $liveFxLabels = @{ 25 = 'LIVING'; 26 = 'WATER'; 27 = 'SUNBEAMS'; 28 = 'BREEZE'; 29 = 'PARTICLES'; 30 = 'TWINKLE' }
    $wantLiveLabel = if ($lastKind -eq 'live' -and $liveFxLabels.ContainsKey($lastCode)) { $liveFxLabels[$lastCode] } else { $null }
    $Snap = Wait-InspectCondition "FX storm settles (${lastKind}:$lastCode)" {
        param($s)
        if ($s.preview_pending) { return $false }
        if ($lastKind -eq 'studio') { return ([int]$s.selected_fx_id -eq $lastCode) -and ($null -eq $s.live_fx) }
        if ($null -ne $wantLiveLabel) { return ($s.live_fx -eq $wantLiveLabel) }
        return ($null -ne $s.live_fx)
    } 10000
    if ($Snap.status_visible -and $Snap.status_is_error) {
        throw "FX storm emitted error toast: '$($Snap.status)'"
    }

    Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisB-fx-storm"

    # 3) Sliders, Post-FX (GRAIN on legacy FX), Palette, Bayer, A/B Split wipe drag, and [ RESET ].
    if (($CycleIdx % 2) -eq 1) {
        # Modular FX path: GRID -> LEGO (param_a/b/c + MOTION/SPEED + palette)
        [void](Click-Action $Snap 'SetFxCategory:0')
        $Snap = Wait-InspectCondition "GRID for modular sliders" { param($s) $s.fx_category -eq 'GRID' } 4000
        [void](Click-Action $Snap 'SelectStudioFx:5') # LEGO
        $Snap = Wait-InspectCondition "LEGO settles" { param($s) ([int]$s.selected_fx_id -eq 5) -and (-not $s.preview_pending) } 8000

        foreach ($pIdx in @(0, 1, 2)) {
            $ph = Get-HitRect $Snap "DragFxParam:$pIdx"
            $py = [double]$ph.y + [double]$ph.h * 0.5
            $frac = @(0.78, 0.30, 0.65)[$pIdx]
            Send-Drag $Snap ([double]$ph.x + [double]$ph.w * 0.5) $py ([double]$ph.x + [double]$ph.w * $frac) $py 6
            $Snap = Wait-InspectCondition "DragFxParam:$pIdx release" { param($s) $s.active_drag -eq 'none' } 4000
        }
        [void](Click-Action $Snap 'ToggleFxMotion')
        $Snap = Wait-InspectCondition "ToggleFxMotion ON" {
            param($s) ([double]$s.fx_motion -ge 0.15) -and (@($s.hits | Where-Object { $_.action -eq 'DragSpeed' }).Count -eq 1)
        } 4000
        if (@($Snap.hits | Where-Object { $_.action -eq 'DragFxMotion' }).Count -ge 1) {
            $mH = Get-HitRect $Snap 'DragFxMotion'
            $my = [double]$mH.y + [double]$mH.h * 0.5
            Send-Drag $Snap ([double]$mH.x + [double]$mH.w * 0.35) $my ([double]$mH.x + [double]$mH.w * 0.75) $my 6
            $Snap = Wait-InspectCondition "DragFxMotion release" { param($s) $s.active_drag -eq 'none' } 4000
        }
        $spH = Get-HitRect $Snap 'DragSpeed'
        [RastraStressPhase2.Win32Driver]::ClickClientLogical($script:ActiveGuiHwnd, ([double]$spH.x + [double]$spH.w * 0.72), ([double]$spH.y + [double]$spH.h * 0.5), [double]$Snap.ui_scale)
        $script:TotalClicks++; $script:CycleClicks++
        $Snap = Wait-InspectCondition "DragSpeed update" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.fx_speed -ge 1.15) } 4000
        [void](Click-Action $Snap 'ToggleFxMotion')
        $Snap = Wait-InspectCondition "ToggleFxMotion OFF" {
            param($s) ([double]$s.fx_motion -le 0.001) -and (@($s.hits | Where-Object { $_.action -eq 'DragSpeed' }).Count -eq 0)
        } 4000
        [void](Click-Action $Snap 'SetFxPalette:2') # GB
        $Snap = Wait-InspectCondition "Palette GB" { param($s) $s.fx_palette -eq 'GB' } 4000
    } else {
        # Legacy FX path: PRINT -> BAYER DITHER (SCALE + GRAIN + BAYER 2/4/8 + palette)
        [void](Click-Action $Snap 'SetFxCategory:1')
        $Snap = Wait-InspectCondition "PRINT for legacy sliders" { param($s) $s.fx_category -eq 'PRINT' } 4000
        [void](Click-Action $Snap 'SelectStudioFx:17') # BAYER DITHER
        $Snap = Wait-InspectCondition "BAYER DITHER settles" { param($s) ([int]$s.selected_fx_id -eq 17) -and (-not $s.preview_pending) } 8000

        $scH = Get-HitRect $Snap 'DragScale'
        [RastraStressPhase2.Win32Driver]::ClickClientLogical($script:ActiveGuiHwnd, ([double]$scH.x + [double]$scH.w * 0.80), ([double]$scH.y + [double]$scH.h * 0.5), [double]$Snap.ui_scale)
        $script:TotalClicks++; $script:CycleClicks++
        $Snap = Wait-InspectCondition "DragScale release" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.fx_scale -ge 1.0) } 4000
        # Post-FX GRAIN slider on legacy FX (CRT/CHROMA toggles were removed from Studio slab in MT #11)
        $grH = Get-HitRect $Snap 'DragGrain'
        [RastraStressPhase2.Win32Driver]::ClickClientLogical($script:ActiveGuiHwnd, ([double]$grH.x + [double]$grH.w * 0.65), ([double]$grH.y + [double]$grH.h * 0.5), [double]$Snap.ui_scale)
        $script:TotalClicks++; $script:CycleClicks++
        $Snap = Wait-InspectCondition "Post-FX GRAIN > 5%" { param($s) ($s.active_drag -eq 'none') -and $s.post_grain -and ([double]$s.fx_grain -gt 5.0) } 4000
        [void](Click-Action $Snap 'SetFxBayer:8')
        $Snap = Wait-InspectCondition "BAYER 8x8" { param($s) [int]$s.fx_bayer -eq 8 } 4000
        [void](Click-Action $Snap 'SetFxPalette:3') # CGA
        $Snap = Wait-InspectCondition "Palette CGA" { param($s) $s.fx_palette -eq 'CGA' } 4000
    }

    # A/B Split toggle ON + wipe drag
    [void](Click-Action $Snap 'ToggleSplit')
    $Snap = Wait-InspectCondition "A/B Split ON" { param($s) $s.split_enabled } 4000
    $vw = [double]$Snap.viewport_w
    $vh = [double]$Snap.viewport_h
    Send-Drag $Snap ($vw * 0.50) ($vh * 0.42) ($vw * 0.25) ($vh * 0.42) 7
    $Snap = Wait-InspectCondition "A/B Split dragged left" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.split_pos -lt 0.35) } 4000
    Send-Drag $Snap ($vw * [double]$Snap.split_pos) ($vh * 0.42) ($vw * 0.72) ($vh * 0.42) 7
    $Snap = Wait-InspectCondition "A/B Split dragged right" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.split_pos -gt 0.62) } 4000

    # [ RESET ] restores every Studio param & A/B split back to CLEAN
    [void](Click-Action $Snap 'SetFxMode:255')
    $Snap = Wait-InspectCondition "[ RESET ] restores CLEAN defaults" {
        param($s) ($s.selected_fx -eq 'CLEAN') -and (-not $s.split_enabled) -and (-not $s.post_grain) -and (-not $s.fx_is_modified)
    } 5000
    $Snap = Dismiss-ToastIfVisible $Snap

    return $Snap
}

# ==============================================================================
# AXIS C: LIBRARY, SEARCH, SCROLL, FILTERS, PURITY PURGE, 5 THEMES & DISPLAYS
# ==============================================================================
function Invoke-AxisC-LibraryPurityThemesDisplays($Snap, [int]$CycleIdx, [Diagnostics.Stopwatch]$SoakSw, [ref]$NextSampleSec) {
    $script:CurrentAxis = "axisC_library_purity_themes"
    [void](Click-Action $Snap 'TabLibrary')
    $Snap = Wait-InspectCondition "Enter LIBRARY" { param($s) $s.view -eq 'library' } 5000
    $Snap = Dismiss-ToastIfVisible $Snap

    # 1) Cycle Library tabs (GALLERY, SHADERS, WALLHAVEN, ALPHA, ALL)
    foreach ($tb in @(
        @{ code = 1; name = 'curated' },
        @{ code = 7; name = 'shaders' },
        @{ code = 2; name = 'wallhaven' },
        @{ code = 6; name = 'alphacoders' },
        @{ code = 0; name = 'all' }
    )) {
        [void](Click-Action $Snap "SetFilter:$($tb.code)")
        $wantF = $tb.name
        $Snap = Wait-InspectCondition "Library tab -> $wantF" { param($s) $s.filter -eq $wantF } 5000
        [void]$script:LibraryTabsCovered.Add($wantF)
    }

    # 2) Search bar: Ctrl+F -> type query -> clear via [X] -> Esc
    $queries = @('aurora', 'nebula', 'cobalt', 'bauhaus', 'zzznomatch999')
    $qStr = $queries[$CycleIdx % $queries.Count]
    Send-Key $true ([uint16][char]'F')
    $Snap = Wait-InspectCondition "Ctrl+F opens Search" { param($s) $s.search_open } 4000
    Send-Text $qStr
    $Snap = Wait-InspectCondition "Search query '$qStr'" { param($s) $s.query -eq $qStr } 4000
    [void](Click-Action $Snap 'SetFilter:254')
    $Snap = Wait-InspectCondition "Clear search via [X]" { param($s) $s.search_open -and ($s.query -eq '') } 4000
    Send-Key $false 0x1B
    $Snap = Wait-InspectCondition "Close search via Esc" { param($s) -not $s.search_open } 4000

    # 3) Mouse-wheel scroll down & back up on SHADERS
    [void](Click-Action $Snap 'SetFilter:7')
    $Snap = Wait-InspectCondition "SHADERS for wheel scroll" { param($s) $s.filter -eq 'shaders' } 4000
    if ([double]$Snap.max_scroll_y -gt 80.0) {
        $mx = [double]$Snap.viewport_w * 0.5
        $my = [double]$Snap.viewport_h * 0.5
        for ($ws = 0; $ws -lt 4; $ws++) { Send-Wheel $Snap $mx $my -360 }
        $Snap = Wait-InspectCondition "Library wheel scroll down" { param($s) [double]$s.scroll_y -gt 20.0 } 4000
        for ($ws = 0; $ws -lt 8; $ws++) { Send-Wheel $Snap $mx $my 360 }
        $Snap = Wait-InspectCondition "Library wheel scroll back to 0" { param($s) [double]$s.scroll_y -le 1.0 } 4000
    }
    [void](Click-Action $Snap 'SetFilter:0')
    $Snap = Wait-InspectCondition "Return to ALL" { param($s) $s.filter -eq 'all' } 4000

    # 4) Filters popover + filter chips + Global Purity Downgrade Purge (SFW -> SKETCHY -> NSFW -> SFW)
    $bladeTop = [double]$Snap.viewport_h - 65.0
    $fltToggle = @($Snap.hits | Where-Object { $_.action -eq 'ToggleFilters' -and [double]$_.y -ge $bladeTop }) | Select-Object -Last 1
    Click-Rect $Snap $fltToggle
    $Snap = Wait-InspectCondition "Open FILTERS popover" { param($s) $s.filters_open } 4000

    # Exercise popover filter controls
    [void](Click-Action $Snap 'SetResolutionFilter:3') # 4K+
    $Snap = Wait-InspectCondition "RES -> 4k" { param($s) $s.res_filter -eq '4k' } 4000
    [void](Click-Action $Snap 'SetAspectFilter:1') # 16:9
    $Snap = Wait-InspectCondition "ASPECT -> 16x9" { param($s) $s.aspect_filter -eq '16x9' } 4000
    [void](Click-Action $Snap 'SetColorFilter:0066cc')
    $Snap = Wait-InspectCondition "COLOR -> 0066cc" { param($s) $s.color_filter -eq '0066cc' } 4000

    # Global Purity inside popover: SFW -> SKETCHY -> NSFW -> SFW (fail-closed purge)
    $popPurity1 = @($Snap.hits | Where-Object { $_.action -eq 'SetContentPurity:1' -and [double]$_.y -lt $bladeTop }) | Select-Object -Last 1
    Click-Rect $Snap $popPurity1
    $Snap = Wait-InspectCondition "Purity -> SKETCHY" { param($s) $s.purity -eq 'sketchy' } 4000

    $popPurity2 = @($Snap.hits | Where-Object { $_.action -eq 'SetContentPurity:2' -and [double]$_.y -lt $bladeTop }) | Select-Object -Last 1
    Click-Rect $Snap $popPurity2
    $Snap = Wait-InspectCondition "Purity -> NSFW" { param($s) $s.purity -eq 'nsfw' } 4000

    $popPurity0 = @($Snap.hits | Where-Object { $_.action -eq 'SetContentPurity:0' -and [double]$_.y -lt $bladeTop }) | Select-Object -Last 1
    Click-Rect $Snap $popPurity0
    $Snap = Wait-InspectCondition "Purity downgrade NSFW -> SFW fail-closed purge" {
        param($s) ($s.purity -eq 'sfw') -and ([int]$s.non_sfw_items_count -eq 0) -and (@($s.hits | Where-Object { $_.action -eq 'FocusWallhavenKey' }).Count -eq 0)
    } 5000
    $script:PurityPurgeChecks++

    [void](Click-Action $Snap 'ResetFilters')
    $Snap = Wait-InspectCondition "ResetFilters restores defaults" {
        param($s) ($s.res_filter -eq 'any') -and ($s.aspect_filter -eq 'any') -and ($null -eq $s.color_filter) -and ($s.purity -eq 'sfw')
    } 4000
    Send-Key $false 0x1B
    $Snap = Wait-InspectCondition "Close FILTERS popover via Esc" { param($s) -not $s.filters_open } 4000
    $Snap = Dismiss-ToastIfVisible $Snap

    Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisC-library-purity"

    # 5) All 5 Theme Switches
    $themeSeq = @(
        @{ idx = 1; id = 'morning_mist' },
        @{ idx = 2; id = 'limestone_braun' },
        @{ idx = 3; id = 'blueprint_fog' },
        @{ idx = 4; id = 'celadon_sage' },
        @{ idx = 0; id = 'twilight_slate' }
    )
    foreach ($th in $themeSeq) {
        [void](Click-Action $Snap "ThemeSwatch:$($th.idx)")
        $wantT = $th.id
        $Snap = Wait-InspectCondition "Theme -> $wantT" { param($s) $s.theme_id -eq $wantT } 4000
        [void]$script:ThemesCovered.Add($wantT)
        $script:ThemeSwitches++
    }
    $Snap = Dismiss-ToastIfVisible $Snap

    # 6) DISPLAYS toggles (FILL/FIT/STRETCH, 0.50/0.75/1.00, 30/60 FPS, AUTO ADAPT) — NEVER LAUNCH AT LOGIN!
    [void](Click-Action $Snap 'TabDisplays')
    $Snap = Wait-InspectCondition "Enter DISPLAYS" { param($s) $s.view -eq 'displays' } 5000

    foreach ($fm in @(
        @{ code = 1; want = 'fit' },
        @{ code = 2; want = 'stretch' },
        @{ code = 0; want = 'fill' }
    )) {
        [void](Click-Action $Snap "SetFit:$($fm.code)")
        $wf = $fm.want
        $Snap = Wait-InspectCondition "Fit -> $wf" { param($s) ($s.fit_mode -eq $wf) -and (-not $s.ipc_busy) -and (-not $s.status_is_error) } 10000
        $script:DisplaysToggles++
    }
    foreach ($rs in @(
        @{ code = 0; want = 0.50 },
        @{ code = 1; want = 0.75 },
        @{ code = 2; want = 1.00 }
    )) {
        [void](Click-Action $Snap "SetRenderScale:$($rs.code)")
        $wrs = $rs.want
        $Snap = Wait-InspectCondition "RenderScale -> $wrs" { param($s) ([Math]::Abs([double]$s.render_scale - $wrs) -le 0.02) -and (-not $s.status_is_error) } 5000
        $script:DisplaysToggles++
    }
    foreach ($fpsVal in @(30, 60)) {
        [void](Click-Action $Snap "SetFps:$fpsVal")
        $wfps = $fpsVal
        $Snap = Wait-InspectCondition "FPS -> $wfps" { param($s) ([int]$s.fps_limit -eq $wfps) -and (-not $s.status_is_error) } 5000
        $script:DisplaysToggles++
    }
    [void](Click-Action $Snap 'SetAutoAdapt:true')
    $Snap = Wait-InspectCondition "AUTO ADAPT ON" { param($s) [bool]$s.auto_adapt } 4000
    $script:DisplaysToggles++
    [void](Click-Action $Snap 'SetAutoAdapt:false')
    $Snap = Wait-InspectCondition "AUTO ADAPT OFF" { param($s) -not [bool]$s.auto_adapt } 4000
    $script:DisplaysToggles++
    $Snap = Dismiss-ToastIfVisible $Snap

    Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisC-displays"
    return $Snap
}

# ==============================================================================
# AXIS D: LIVE MOVEWINDOW RESIZE & COMMAND BLADE NAVIGATION STORM
# ==============================================================================
function Invoke-AxisD-ResizeAndBladeStorm($Snap, [int]$CycleIdx, [Diagnostics.Stopwatch]$SoakSw, [ref]$NextSampleSec) {
    $script:CurrentAxis = "axisD_resize_blade"

    $resizePlan = @(
        @{ label = "1280x800"; w = 1280; h = 800; x = 60; y = 24; minW = 1250; minH = 770 },
        @{ label = "1120x720"; w = 1120; h = 720; x = 80; y = 36; minW = 1090; minH = 690 },
        @{ label = "1440x900"; w = 1440; h = 900; x = 0;  y = 0;  minW = 1360; minH = 820 },
        @{ label = "1280x800"; w = 1280; h = 800; x = 60; y = 24; minW = 1250; minH = 770 }
    )

    foreach ($rz in $resizePlan) {
        $prevPres = [int64]$Snap.present_id
        [void][RastraStressPhase2.Win32Driver]::MoveWindowClientLogical($script:ActiveGuiHwnd, $rz.w, $rz.h, $rz.x, $rz.y)
        $script:TotalResizes++
        [void]$script:ResizeTargetsCovered.Add($rz.label)
        $minW = $rz.minW; $minH = $rz.minH
        $Snap = Wait-InspectCondition "MoveWindow -> $($rz.label)" {
            param($s) ([double]$s.viewport_w -ge $minW) -and ([double]$s.viewport_h -ge $minH) -and ([int64]$s.present_id -gt $prevPres)
        } 5000
        # Verify Command Blade still has valid interactive hits after swapchain resize
        [void](Get-HitRect $Snap 'TabLibrary')
        [void](Get-HitRect $Snap 'TabStudio')
        [void](Get-HitRect $Snap 'TabDisplays')
    }

    # Rapid Command Blade Navigation (LIBRARY <-> STUDIO <-> DISPLAYS) + PAUSE/RESUME storm
    $navSeq = @('TabLibrary', 'TabStudio', 'TabDisplays', 'TabLibrary', 'TabStudio', 'TabDisplays', 'TabLibrary')
    foreach ($nav in $navSeq) {
        $wantView = $nav.Substring(3).ToLowerInvariant()
        [void](Click-Action $Snap $nav)
        $script:BladeNavClicks++
        $Snap = Wait-InspectCondition "Blade nav -> $wantView" { param($s) $s.view -eq $wantView } 4000
    }

    $initPaused = [bool]$Snap.daemon_paused
    [void](Click-Action $Snap 'TogglePause')
    $script:PauseToggles++
    $Snap = Wait-InspectCondition "Pause toggle 1" { param($s) ([bool]$s.daemon_paused) -ne $initPaused } 5000
    [void](Click-Action $Snap 'TogglePause')
    $script:PauseToggles++
    $Snap = Wait-InspectCondition "Pause toggle 2" { param($s) ([bool]$s.daemon_paused) -eq $initPaused } 5000
    $Snap = Dismiss-ToastIfVisible $Snap

    Maybe-SampleTelemetry -SoakSw $SoakSw -NextSampleSec $NextSampleSec -PhaseNote "axisD-resize-blade"
    return $Snap
}

# ==============================================================================
# MAIN EXECUTION
# ==============================================================================
Write-Host "=== Rastra Windows 11 Aggressive Stress Test Phase 2 (Live Win32 GUI Soak) ==="
Write-Host "Binary          : $($script:Binary)"
Write-Host "Duration        : $DurationSeconds s ($([math]::Round($DurationSeconds / 60.0, 2)) min), SampleInterval=${SampleIntervalSec}s"
Write-Host "Isolated Pipe   : $($script:PipeFull)"
Write-Host "Isolated Root   : $($script:TempRoot)"
Write-Host "Host Mode       : RASTRA_TEST_OFFSCREEN_HOST=1 (daemon) + Live Win32 GUI (sole GUI owner)"

# Snapshot HKCU Run\Rastra BEFORE anything runs
$preReg = Read-HkcuRunSnapshot
$script:PreRunValExisted = $preReg.Exists
$script:PreRunValData = $preReg.Data
$script:PreRunValKind = $preReg.Kind
Write-Host "HKCU Run\Rastra : Exists=$($script:PreRunValExisted) Data='$($script:PreRunValData)' (will NOT be touched)"

# Snapshot ALL pre-existing rastra.exe PIDs into ForbiddenPids
foreach ($wp in @(Get-CimInstance Win32_Process -Filter "Name='rastra.exe'" -ErrorAction SilentlyContinue)) {
    $pidInt = [int]$wp.ProcessId
    $cmdLine = [string]$wp.CommandLine
    $pObj = Get-Process -Id $pidInt -ErrorAction SilentlyContinue
    if ($null -ne $pObj) {
        try {
            $ticks = [int64]$pObj.StartTime.Ticks
            $script:ForbiddenPids[$pidInt] = $ticks
            $isProd = ($cmdLine -match '\bdaemon\b') -and ($cmdLine -notmatch '--duration|rastra-stress-|rastra-benchmark-|worktrees')
            if ($isProd) {
                $script:PreExistingProd[$pidInt] = $ticks
                Write-Host "Protected production rastra daemon PID $pidInt (StartTicks=$ticks)."
            } else {
                Write-Host "Protected external rastra process PID $pidInt (StartTicks=$ticks)."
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

try {
    Write-Host "Pre-seeding offline high-res PNG fixtures and SAVED drawer assets..."
    $seeds = Initialize-SeedAssets
    Write-Host "Seeded aurora/nebula PNGs + 14 SAVED drawer assets in $($script:ResolvedDir)."

    # Start isolated offscreen test daemon with --duration fallback
    $daemonEnv = New-IsolatedEnvDict
    $daemonArgs = "daemon --foreground --no-restore --socket `"$($script:PipeFull)`" --duration $($script:DaemonDurationSec)"
    $script:DaemonHandle = [RastraStressPhase2.Win32Driver]::StartIsolated(
        $script:Binary, $daemonArgs, $repoRoot, $daemonEnv,
        (Join-Path $script:TempRoot "daemon.out.log"),
        (Join-Path $script:TempRoot "daemon.err.log")
    )
    $script:DaemonProcess = $script:DaemonHandle.Process
    $script:DaemonPid = $script:DaemonHandle.Pid
    Register-TrackedProcess -ProcessId $script:DaemonPid -StartTicks $script:DaemonHandle.StartTicks -ProcessHandle $script:DaemonProcess
    Write-Host "Isolated offscreen test daemon started: PID=$($script:DaemonPid) (--duration $($script:DaemonDurationSec)s)"

    # Wait for IPC readiness
    $ready = $false
    $readyDeadline = [DateTime]::UtcNow.AddSeconds(20)
    while ([DateTime]::UtcNow -lt $readyDeadline) {
        Assert-DaemonAlive
        try {
            $st = Get-TestDaemonStatus
            if ([int64]$st.pid -eq [int64]$script:DaemonPid) { $ready = $true; break }
        } catch {
            Start-Sleep -Milliseconds 100
        }
    }
    if (-not $ready) {
        throw "Isolated test daemon PID $($script:DaemonPid) did not answer IPC on $($script:PipeFull) within 20s"
    }

    # Disable test daemon tray icon so user's taskbar stays clean
    $trayReply = Invoke-RawPipeJson -JsonLine '{"v":1,"id":1,"cmd":"tray","tray":false}' -TimeoutMs 5000
    if ($trayReply -notmatch '"ok"\s*:\s*true') {
        Write-Warning "Could not disable test daemon tray icon: $trayReply"
    }

    # Apply initial wallpaper so daemon is live & rendering
    $initPlay = Invoke-RastraSync -Arguments @(
        "play", $seeds.AuroraPng, "--daemon",
        "--no-pause-fullscreen", "--no-pause-battery",
        "--fps", "60", "--scale", "fill", "--render-scale", "1.0",
        "--fx", "none", "--socket", $script:PipeFull
    ) -TimeoutMs $script:ClientTimeoutMs
    if ($initPlay.TimedOut -or $initPlay.ExitCode -ne 0) {
        throw "Initial wallpaper apply failed: $($initPlay.Error) $($initPlay.Output)"
    }

    $soakSw = [Diagnostics.Stopwatch]::StartNew()
    [void](Measure-TelemetrySample -ElapsedSec 0.0 -PhaseNote "start_baseline")
    $nextSampleSec = [double]$SampleIntervalSec

    $cycleIdx = 0
    while ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec) {
        $cycleIdx++
        $script:CurrentCycle = $cycleIdx
        $cycleStartSec = $soakSw.Elapsed.TotalSeconds

        # Axis A (Open)
        $openInfo = Open-LiveGuiCycle -CycleIdx $cycleIdx
        $snap = $openInfo.Snap
        Maybe-SampleTelemetry -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec) -PhaseNote "axisA-opened"

        # Axis B (Studio Rapid FX Storm + Sliders + Post-FX + A/B Split + SAVED Drawer Churn)
        if ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec -or $cycleIdx -eq 1) {
            $snap = Invoke-AxisB-StudioFxAndSaved -Snap $snap -CycleIdx $cycleIdx -Seeds $seeds -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec)
        }

        # Axis C (Library + Search + Scroll + Filters + Global Purity Purge + 5 Themes + Displays)
        if ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec -or $cycleIdx -eq 1) {
            $snap = Invoke-AxisC-LibraryPurityThemesDisplays -Snap $snap -CycleIdx $cycleIdx -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec)
        }

        # Axis D (Live MoveWindow Resize + Command Blade Nav + Pause/Resume)
        if ($soakSw.Elapsed.TotalSeconds -lt $script:TargetDurationSec -or $cycleIdx -eq 1) {
            $snap = Invoke-AxisD-ResizeAndBladeStorm -Snap $snap -CycleIdx $cycleIdx -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec)
        }

        # Axis A (Clean WM_CLOSE + 0.0 MiB GUI RAM verification)
        [void](Close-LiveGuiCycle -CycleIdx $cycleIdx -StartElapsedSec $cycleStartSec -LaunchMs $openInfo.LaunchMs -SoakSw $soakSw)
        Maybe-SampleTelemetry -SoakSw $soakSw -NextSampleSec ([ref]$nextSampleSec) -PhaseNote "axisA-closed"
    }

    # Wait 2s after final GUI close so transient IPC worker threads settle before final sample
    Start-Sleep -Seconds 2
    [void](Measure-TelemetrySample -ElapsedSec $soakSw.Elapsed.TotalSeconds -PhaseNote "end_final")
} catch {
    $fatalError = $_
    $script:ErrorsCount++
    $script:Failures.Add($_.Exception.Message)
    Write-Host "FATAL PHASE 2 FAILURE: $($_.Exception.Message)" -ForegroundColor Red
} finally {
    if ($null -ne $soakSw) { $soakSw.Stop() }
    try { [RastraStressPhase2.Win32Driver]::ReleaseAllModifiersAndMouse() } catch {}

    # Cleanly close any still-open GUI window tracked by this script
    if ($script:ActiveGuiPid -gt 0 -and $null -ne $script:ActiveGuiProc) {
        try {
            if (-not $script:ActiveGuiProc.HasExited) {
                if ($script:ActiveGuiHwnd -ne [IntPtr]::Zero) {
                    [RastraStressPhase2.Win32Driver]::RequestClose($script:ActiveGuiHwnd)
                }
                if (-not $script:ActiveGuiProc.WaitForExit(4000)) {
                    [void](Stop-TrackedProcessTree -ProcessId $script:ActiveGuiPid -WaitMs 5000)
                }
            }
        } catch {
            if ($script:ActiveTrackedPids.ContainsKey($script:ActiveGuiPid)) {
                [void](Stop-TrackedProcessTree -ProcessId $script:ActiveGuiPid -WaitMs 5000)
            }
        } finally {
            Unregister-TrackedProcess -ProcessId $script:ActiveGuiPid
            if ($null -ne $script:ActiveGuiHandle) { $script:ActiveGuiHandle.Dispose() }
            $script:ActiveGuiHandle = $null
            $script:ActiveGuiProc = $null
            $script:ActiveGuiPid = 0
            $script:ActiveGuiHwnd = [IntPtr]::Zero
        }
    }

    # Graceful daemon stop via IPC `stop --socket ...`
    if ($script:DaemonPid -gt 0 -and $null -ne $script:DaemonProcess) {
        try {
            if (-not $script:DaemonProcess.HasExited) {
                [void](Invoke-RastraSync -Arguments @("stop", "--socket", $script:PipeFull) -TimeoutMs 10000)
                if (-not $script:DaemonProcess.WaitForExit(10000)) {
                    Write-Warning "Graceful daemon stop timed out; terminating tracked PID $($script:DaemonPid)"
                    [void](Stop-TrackedProcessTree -ProcessId $script:DaemonPid -WaitMs 5000)
                }
            }
        } catch {
            if ($script:ActiveTrackedPids.ContainsKey($script:DaemonPid)) {
                [void](Stop-TrackedProcessTree -ProcessId $script:DaemonPid -WaitMs 5000)
            }
        }
    }

    $daemonStderrTail = ""
    if ($null -ne $script:DaemonHandle) {
        try { $daemonStderrTail = $script:DaemonHandle.ReadStderrTail(2500) } catch {}
        try {
            if ($script:DaemonProcess.HasExited) { Unregister-TrackedProcess -ProcessId $script:DaemonPid }
        } catch {}
        try { $script:DaemonHandle.Dispose() } catch {}
    }

    # Ensure ZERO active tracked test PIDs remain alive (PID + StartTime guarded)
    $lingering = @()
    foreach ($tpid in @($script:ActiveTrackedPids.Keys)) {
        if (-not (Stop-TrackedProcessTree -ProcessId ([int]$tpid) -WaitMs 3000)) {
            $lingering += [int]$tpid
        }
    }

    # Verify every pre-existing production rastra daemon is alive & untouched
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

    # Verify HKCU Run\Rastra completely untouched
    $hkcuRunUntouched = Test-HkcuRunUntouched
    if (-not $hkcuRunUntouched) {
        Write-Warning "HKCU Run\Rastra changed during stress run!"
    }

    # Check orphan .tmp files in isolated config dir before removing TempRoot
    $cfgDir = Split-Path -Parent $script:ConfigPath
    if (Test-Path -LiteralPath $cfgDir) {
        $script:OrphanConfigTmpCount = @(Get-ChildItem -LiteralPath $cfgDir -Filter "*.tmp" -File -ErrorAction SilentlyContinue).Count
    }

    # Clean up TempRoot
    $tempRootRemoved = $true
    if (-not $KeepTemp -and (Test-Path -LiteralPath $script:TempRoot)) {
        $lastRmErr = ""
        for ($rm = 0; $rm -lt 6; $rm++) {
            try {
                Remove-Item -LiteralPath $script:TempRoot -Recurse -Force -ErrorAction Stop
                break
            } catch {
                $lastRmErr = $_.Exception.Message
                Start-Sleep -Milliseconds 250
            }
        }
        if (Test-Path -LiteralPath $script:TempRoot) {
            $tempRootRemoved = $false
            $script:Failures.Add("Failed to remove TempRoot '$($script:TempRoot)': $lastRmErr")
        }
    } elseif ($KeepTemp) {
        $tempRootRemoved = $false
    }

    # Compute summary statistics & OLS regression
    $elapsedFinal = if ($null -ne $soakSw) { [math]::Round([double]$soakSw.Elapsed.TotalSeconds, 2) } else { 0.0 }
    $elapsedMin = [math]::Round($elapsedFinal / 60.0, 2)
    $first = if ($script:Samples.Count -gt 0) { $script:Samples[0] } else { $null }
    $last = if ($script:Samples.Count -gt 0) { $script:Samples[$script:Samples.Count - 1] } else { $null }

    $allXMin = @($script:Samples | ForEach-Object { [double]$_.ElapsedSec / 60.0 })
    $allYPriv = @($script:Samples | ForEach-Object { [double]$_.DaemonPrivateBytesMiB })
    $olsAll = Compute-OlsLinearRegression -X $allXMin -Y $allYPriv

    $steadySamples = @($script:Samples | Where-Object { [double]$_.ElapsedSec -ge 30.0 })
    $steadyXMin = @($steadySamples | ForEach-Object { [double]$_.ElapsedSec / 60.0 })
    $steadyYPriv = @($steadySamples | ForEach-Object { [double]$_.DaemonPrivateBytesMiB })
    $olsSteady = Compute-OlsLinearRegression -X $steadyXMin -Y $steadyYPriv

    $dPrivStats = if ($allYPriv.Count -gt 0) { $allYPriv | Measure-Object -Minimum -Maximum -Average } else { $null }
    $dWsPrivVals = @($script:Samples | Where-Object { [double]$_.DaemonWorkingSetPrivateMiB -ge 0.0 } | ForEach-Object { [double]$_.DaemonWorkingSetPrivateMiB })
    $dWsPrivStats = if ($dWsPrivVals.Count -gt 0) { $dWsPrivVals | Measure-Object -Minimum -Maximum -Average } else { $null }
    $dHndVals = @($script:Samples | ForEach-Object { [int]$_.DaemonHandleCount })
    $dHndStats = if ($dHndVals.Count -gt 0) { $dHndVals | Measure-Object -Minimum -Maximum -Average } else { $null }

    $deltaDaemonHandles = if ($null -ne $first -and $null -ne $last) { [int]$last.DaemonHandleCount - [int]$first.DaemonHandleCount } else { 0 }
    $deltaDaemonGdi = if ($null -ne $first -and $null -ne $last) { [int]$last.DaemonGdiObjects - [int]$first.DaemonGdiObjects } else { 0 }
    $deltaDaemonUser = if ($null -ne $first -and $null -ne $last) { [int]$last.DaemonUserObjects - [int]$first.DaemonUserObjects } else { 0 }
    $deltaDaemonThreads = if ($null -ne $first -and $null -ne $last) { [int]$last.DaemonThreadCount - [int]$first.DaemonThreadCount } else { 0 }

    $gWsPrivVals = @($script:GuiCycles | Where-Object { [double]$_.GuiWorkingSetPrivateMiB -ge 0.0 } | ForEach-Object { [double]$_.GuiWorkingSetPrivateMiB })
    $gPrivVals = @($script:GuiCycles | ForEach-Object { [double]$_.GuiPrivateBytesMiB })
    $gGdiVals = @($script:GuiCycles | ForEach-Object { [int]$_.GuiGdiObjects })
    $gUsrVals = @($script:GuiCycles | ForEach-Object { [int]$_.GuiUserObjects })
    $gHndVals = @($script:GuiCycles | ForEach-Object { [int]$_.GuiHandleCount })
    $gLaunchVals = @($script:GuiCycles | ForEach-Object { [double]$_.LaunchMs })
    $gCloseVals = @($script:GuiCycles | ForEach-Object { [double]$_.CloseMs })

    $fxClicksPerSec = if ($script:FxStormDurationMs -gt 0) {
        [math]::Round(([double]$script:FxStormClicks / ([double]$script:FxStormDurationMs / 1000.0)), 2)
    } else { 0.0 }

    $summary = New-Object PSObject -Property ([ordered]@{
        CompletedUtc = [DateTime]::UtcNow.ToString("o")
        HostMode = "RASTRA_TEST_OFFSCREEN_HOST=1 (daemon) + Live Win32 GUI"
        ElapsedSec = $elapsedFinal
        ElapsedMin = $elapsedMin
        TargetDurationSec = $script:TargetDurationSec
        SampleCount = $script:Samples.Count
        DaemonPid = $script:DaemonPid
        ProductionDaemonsUntouched = $prodUntouched
        HkcuRunUntouched = $hkcuRunUntouched
        LingeringTestPids = $lingering.Count
        TempRootRemoved = $tempRootRemoved
        OrphanConfigTmpCount = $script:OrphanConfigTmpCount
        GuiLaunches = $script:GuiLaunches
        GuiCleanCloses = $script:GuiCleanCloses
        GuiCrashes = $script:GuiCrashes
        TotalClicks = $script:TotalClicks
        TotalKeyInputs = $script:TotalKeyInputs
        TotalWheelInputs = $script:TotalWheelInputs
        TotalDrags = $script:TotalDrags
        TotalResizes = $script:TotalResizes
        FxStormClicks = $script:FxStormClicks
        FxStormDurationMs = $script:FxStormDurationMs
        FxStormClicksPerSec = $fxClicksPerSec
        SavedDrawerCycles = $script:SavedDrawerCycles
        PurityPurgeChecks = $script:PurityPurgeChecks
        ThemeSwitches = $script:ThemeSwitches
        DisplaysToggles = $script:DisplaysToggles
        BladeNavClicks = $script:BladeNavClicks
        PauseToggles = $script:PauseToggles
        CategoriesCovered = @($script:CategoriesCovered)
        ThemesCovered = @($script:ThemesCovered)
        LibraryTabsCovered = @($script:LibraryTabsCovered)
        ResizeTargetsCovered = @($script:ResizeTargetsCovered)
        ErrorsCount = $script:ErrorsCount
        IpcTimeouts = $script:IpcTimeouts
        UptimeMonotonicViolations = $script:UptimeMonotonicViolations
        MinDaemonFrames = $script:MinDaemonFrames
        MaxDaemonFrames = $script:MaxDaemonFrames
        DaemonPrivateBytesOlsAll = $olsAll
        DaemonPrivateBytesOlsSteady = $olsSteady
        DaemonPrivateBytesMinMiB = if ($null -ne $dPrivStats) { [math]::Round([double]$dPrivStats.Minimum, 3) } else { 0.0 }
        DaemonPrivateBytesAvgMiB = if ($null -ne $dPrivStats) { [math]::Round([double]$dPrivStats.Average, 3) } else { 0.0 }
        DaemonPrivateBytesMaxMiB = if ($null -ne $dPrivStats) { [math]::Round([double]$dPrivStats.Maximum, 3) } else { 0.0 }
        DaemonWorkingSetPrivateMinMiB = if ($null -ne $dWsPrivStats) { [math]::Round([double]$dWsPrivStats.Minimum, 3) } else { 0.0 }
        DaemonWorkingSetPrivateAvgMiB = if ($null -ne $dWsPrivStats) { [math]::Round([double]$dWsPrivStats.Average, 3) } else { 0.0 }
        DaemonWorkingSetPrivateMaxMiB = if ($null -ne $dWsPrivStats) { [math]::Round([double]$dWsPrivStats.Maximum, 3) } else { 0.0 }
        DaemonHandleCountMin = if ($null -ne $dHndStats) { [int]$dHndStats.Minimum } else { 0 }
        DaemonHandleCountMax = if ($null -ne $dHndStats) { [int]$dHndStats.Maximum } else { 0 }
        DeltaDaemonHandles = $deltaDaemonHandles
        DeltaDaemonGdiObjects = $deltaDaemonGdi
        DeltaDaemonUserObjects = $deltaDaemonUser
        DeltaDaemonThreads = $deltaDaemonThreads
        GuiWorkingSetPrivateMedianMiB = Get-MedianValue $gWsPrivVals
        GuiWorkingSetPrivateMaxMiB = if ($gWsPrivVals.Count -gt 0) { [math]::Round(($gWsPrivVals | Measure-Object -Maximum).Maximum, 3) } else { 0.0 }
        GuiPrivateBytesMedianMiB = Get-MedianValue $gPrivVals
        GuiPrivateBytesMaxMiB = if ($gPrivVals.Count -gt 0) { [math]::Round(($gPrivVals | Measure-Object -Maximum).Maximum, 3) } else { 0.0 }
        GuiGdiObjectsMax = if ($gGdiVals.Count -gt 0) { [int]($gGdiVals | Measure-Object -Maximum).Maximum } else { 0 }
        GuiUserObjectsMax = if ($gUsrVals.Count -gt 0) { [int]($gUsrVals | Measure-Object -Maximum).Maximum } else { 0 }
        GuiHandleCountMax = if ($gHndVals.Count -gt 0) { [int]($gHndVals | Measure-Object -Maximum).Maximum } else { 0 }
        GuiLaunchMedianMs = Get-MedianValue $gLaunchVals
        GuiCloseMedianMs = Get-MedianValue $gCloseVals
        StartSample = $first
        EndSample = $last
        FailureCount = $script:Failures.Count
        Failures = @($script:Failures.ToArray())
        DaemonStderrTail = $daemonStderrTail
        GuiCycles = @($script:GuiCycles.ToArray())
        Samples = @($script:Samples.ToArray())
    })

    if (-not [string]::IsNullOrWhiteSpace($JsonOut)) {
        $jsonDir = Split-Path -Parent $JsonOut
        if (-not [string]::IsNullOrWhiteSpace($jsonDir)) {
            New-Item -ItemType Directory -Force -Path $jsonDir | Out-Null
        }
        $summary | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath $JsonOut -Encoding UTF8
    }

    $inv = [Globalization.CultureInfo]::InvariantCulture
    Write-Host "=== Phase 2 Live GUI Stress Summary ==="
    Write-Host ([string]::Format($inv,
        "Elapsed={0}s ({1}m) | Samples={2} | GUI Open/Close/Crash={3}/{4}/{5} | Clicks={6} Keys={7} Wheel={8} Drags={9} Resizes={10}",
        [object[]]@($summary.ElapsedSec, $summary.ElapsedMin, $summary.SampleCount, $summary.GuiLaunches, $summary.GuiCleanCloses, $summary.GuiCrashes,
        $summary.TotalClicks, $summary.TotalKeyInputs, $summary.TotalWheelInputs, $summary.TotalDrags, $summary.TotalResizes)))
    Write-Host ([string]::Format($inv,
        "FXStorm={0} clks ({1} clk/s, {2}/9 cats) | SavedCycles={3} | PurityPurges={4} | Themes={5} ({6}/5) | Displays={7}",
        [object[]]@($summary.FxStormClicks, $summary.FxStormClicksPerSec, $summary.CategoriesCovered.Count, $summary.SavedDrawerCycles,
        $summary.PurityPurgeChecks, $summary.ThemeSwitches, $summary.ThemesCovered.Count, $summary.DisplaysToggles)))
    Write-Host ([string]::Format($inv,
        "Daemon OLS(all/steady)={0}/{1} MiB/min | Delta Hnd/GDI/USR/Thr={2}/{3}/{4}/{5} | GUI WSPriv med/max={6}/{7} MiB | GDI/USR max={8}/{9}",
        [object[]]@($summary.DaemonPrivateBytesOlsAll.Slope, $summary.DaemonPrivateBytesOlsSteady.Slope,
        $summary.DeltaDaemonHandles, $summary.DeltaDaemonGdiObjects, $summary.DeltaDaemonUserObjects, $summary.DeltaDaemonThreads,
        $summary.GuiWorkingSetPrivateMedianMiB, $summary.GuiWorkingSetPrivateMaxMiB, $summary.GuiGdiObjectsMax, $summary.GuiUserObjectsMax)))
    Write-Host ([string]::Format($inv,
        "Errors={0} IpcTimeouts={1} | LingeringTestPids={2} | ProdUntouched={3} | HkcuRunUntouched={4} | TempRemoved={5}",
        [object[]]@($summary.ErrorsCount, $summary.IpcTimeouts, $summary.LingeringTestPids, $summary.ProductionDaemonsUntouched,
        $summary.HkcuRunUntouched, $summary.TempRootRemoved)))

    if ($null -ne $fatalError) { throw $fatalError }
    if ($summary.LingeringTestPids -gt 0 -or -not $summary.ProductionDaemonsUntouched -or -not $summary.HkcuRunUntouched -or $summary.OrphanConfigTmpCount -gt 0) {
        throw "Safety/hygiene violation: lingering=$($summary.LingeringTestPids), prodUntouched=$($summary.ProductionDaemonsUntouched), hkcuUntouched=$($summary.HkcuRunUntouched), orphanTmp=$($summary.OrphanConfigTmpCount)"
    }
    if (-not $KeepTemp -and -not $summary.TempRootRemoved) {
        throw "TempRoot was not removed cleanly: $($script:TempRoot)"
    }
    if ($summary.ErrorsCount -gt 0 -or $summary.GuiCrashes -gt 0 -or $summary.IpcTimeouts -gt 0 -or $summary.UptimeMonotonicViolations -gt 0) {
        throw "Stress errors detected: errors=$($summary.ErrorsCount), crashes=$($summary.GuiCrashes), timeouts=$($summary.IpcTimeouts), uptimeViol=$($summary.UptimeMonotonicViolations)"
    }
    if (-not $script:IsSmokeRun) {
        if ($summary.ElapsedSec -lt 1800.0) { throw "Elapsed duration $($summary.ElapsedSec)s < 1800s" }
        if ($summary.GuiCleanCloses -lt 24) { throw "GUI clean open/close cycles $($summary.GuiCleanCloses) < 24" }
        if ($summary.SampleCount -lt 60) { throw "Telemetry sample count $($summary.SampleCount) < 60" }
        if ($summary.DaemonPrivateBytesOlsSteady.Slope -gt 0.50) {
            throw "Daemon PrivateBytes OLS steady slope $($summary.DaemonPrivateBytesOlsSteady.Slope) MiB/min > +0.50 MiB/min"
        }
        if ($summary.DeltaDaemonHandles -gt 32) {
            throw "Daemon HandleCount delta $($summary.DeltaDaemonHandles) > 32"
        }
        if ($summary.DeltaDaemonGdiObjects -gt 4 -or $summary.DeltaDaemonUserObjects -gt 4 -or $summary.DeltaDaemonThreads -gt 4) {
            throw "Daemon resource delta exceeded <= 4 budget: GDI=$($summary.DeltaDaemonGdiObjects) USR=$($summary.DeltaDaemonUserObjects) Thr=$($summary.DeltaDaemonThreads)"
        }
        if ($summary.GuiWorkingSetPrivateMaxMiB -gt 384.0 -or $summary.GuiGdiObjectsMax -gt 64 -or $summary.GuiUserObjectsMax -gt 96 -or $summary.GuiHandleCountMax -gt 1024) {
            throw "GUI resource ceiling exceeded: WSPrivMax=$($summary.GuiWorkingSetPrivateMaxMiB)MiB GDI=$($summary.GuiGdiObjectsMax) USR=$($summary.GuiUserObjectsMax) Hnd=$($summary.GuiHandleCountMax)"
        }
        if ($summary.CategoriesCovered.Count -lt 9 -or $summary.ThemesCovered.Count -lt 5 -or $summary.LibraryTabsCovered.Count -lt 5 -or $summary.ResizeTargetsCovered.Count -lt 3) {
            throw "Incomplete axis coverage: cats=$($summary.CategoriesCovered.Count)/9 themes=$($summary.ThemesCovered.Count)/5 tabs=$($summary.LibraryTabsCovered.Count)/5 resizes=$($summary.ResizeTargetsCovered.Count)/3"
        }
        if ($summary.FxStormClicksPerSec -lt 5.0) {
            throw "FX storm rate $($summary.FxStormClicksPerSec) clk/s < 5.0 clk/s"
        }
        if (-not [string]::IsNullOrWhiteSpace($summary.DaemonStderrTail)) {
            throw "Non-empty daemon stderr detected: $($summary.DaemonStderrTail)"
        }
    } elseif ($summary.GuiCleanCloses -lt 1) {
        throw "Smoke run completed 0 GUI clean open/close cycles"
    }
}
