<#
.SYNOPSIS
    Deterministic live Win32 GUI click-through & keyboard automation harness for Rastra.
.DESCRIPTION
    Launches an isolated Rastra test daemon (--foreground, --no-restore, --socket, --duration,
    RASTRA_TEST_OFFSCREEN_HOST=1) and live Win32 Rastra GUI window (RASTRA_UI_TEST_INSPECT_FILE,
    isolated APPDATA/LOCALAPPDATA/USERPROFILE/HOME/TEMP/TMP, stripped inherited RASTRA_* env vars)
    without ever touching any pre-existing user daemon or %APPDATA%\Rastra\config.json.
    Drives real Win32 mouse clicks, keyboard shortcuts, and window resizes via SendInput / SetWindowPos
    and verifies every state transition, screenshot non-blackness, and hit-rect invariant.
.NOTES
    Drives the real desktop cursor and foreground focus via SendInput; run unattended.
#>
[CmdletBinding()]
param(
    [ValidateSet('blade')]
    [string]$Suite = 'blade',
    [string]$BinaryPath = 'target\release\rastra.exe',
    [string]$ScreenshotDir = '',
    [switch]$KeepArtifacts,
    [ValidateRange(30, 3600)]
    [int]$DaemonDurationSec = 300
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$exePath = if ([System.IO.Path]::IsPathRooted($BinaryPath)) {
    [System.IO.Path]::GetFullPath($BinaryPath)
} else {
    [System.IO.Path]::GetFullPath((Join-Path $repoRoot $BinaryPath))
}
if (-not (Test-Path -LiteralPath $exePath -PathType Leaf)) {
    throw "Rastra binary not found at '$exePath'. Run 'cargo build --release -p bp-app' first."
}

# Load Win32 DPI-aware automation helper once per PowerShell session (Per-Monitor V2 matching bp_ui_win_window.c).
Add-Type -AssemblyName System.Drawing
if (-not ('RastraWin32Driver' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Threading.Tasks;

public sealed class IsolatedProcessHandle : IDisposable
{
    public Process Process { get; private set; }
    public string OutLogPath { get; private set; }
    public string ErrLogPath { get; private set; }
    private readonly FileStream _outFs;
    private readonly FileStream _errFs;
    private readonly Task _outPump;
    private readonly Task _errPump;

    public IsolatedProcessHandle(Process proc, string outLog, string errLog)
    {
        Process = proc;
        OutLogPath = outLog;
        ErrLogPath = errLog;
        _outFs = new FileStream(outLog, FileMode.Create, FileAccess.Write, FileShare.ReadWrite);
        _errFs = new FileStream(errLog, FileMode.Create, FileAccess.Write, FileShare.ReadWrite);
        _outPump = proc.StandardOutput.BaseStream.CopyToAsync(_outFs);
        _errPump = proc.StandardError.BaseStream.CopyToAsync(_errFs);
    }

    public string ReadStderrTail()
    {
        try
        {
            _errPump.Wait(500);
            _errFs.Flush();
        }
        catch { }
        try
        {
            using (var fs = new FileStream(ErrLogPath, FileMode.Open, FileAccess.Read, FileShare.ReadWrite | FileShare.Delete))
            using (var sr = new StreamReader(fs, Encoding.UTF8))
            {
                return sr.ReadToEnd();
            }
        }
        catch (Exception ex)
        {
            return "<failed to read stderr log: " + ex.Message + ">";
        }
    }

    public void Dispose()
    {
        try { _outPump.Wait(500); } catch { }
        try { _errPump.Wait(500); } catch { }
        try { _outFs.Dispose(); } catch { }
        try { _errFs.Dispose(); } catch { }
        try { Process.Dispose(); } catch { }
    }
}

public static class RastraWin32Driver
{
    private const int SW_RESTORE = 9;
    private const uint SWP_NOZORDER = 0x0004;
    private const uint SWP_NOSENDCHANGING = 0x0400;
    private const uint WS_OVERLAPPEDWINDOW = 0x00CF0000;
    private const uint PW_RENDERFULLCONTENT = 0x00000002;

    private const int SM_XVIRTUALSCREEN = 76;
    private const int SM_YVIRTUALSCREEN = 77;
    private const int SM_CXVIRTUALSCREEN = 78;
    private const int SM_CYVIRTUALSCREEN = 79;

    private const uint INPUT_MOUSE = 0;
    private const uint INPUT_KEYBOARD = 1;
    private const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
    private const uint MOUSEEVENTF_LEFTUP = 0x0004;
    private const uint KEYEVENTF_KEYUP = 0x0002;
    private const uint KEYEVENTF_UNICODE = 0x0004;

    private const uint WM_CLOSE = 0x0010;
    private const ushort VK_SHIFT = 0x10;
    private const ushort VK_CONTROL = 0x11;
    private const ushort VK_MENU = 0x12;
    private const ushort VK_LWIN = 0x5B;
    private const ushort VK_RWIN = 0x5C;

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct POINT
    {
        public int X;
        public int Y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct INPUT
    {
        public uint type;
        public InputUnion u;
    }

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
        public int dx;
        public int dy;
        public uint mouseData;
        public uint dwFlags;
        public uint time;
        public UIntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct KEYBDINPUT
    {
        public ushort wVk;
        public ushort wScan;
        public uint dwFlags;
        public uint time;
        public UIntPtr dwExtraInfo;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct HARDWAREINPUT
    {
        public uint uMsg;
        public ushort wParamL;
        public ushort wParamH;
    }

    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern bool SetProcessDpiAwarenessContext(IntPtr value);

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
    private static extern bool GetWindowRect(IntPtr hWnd, out RECT lpRect);

    [DllImport("user32.dll")]
    private static extern uint GetDpiForWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern int GetSystemMetrics(int nIndex);

    [DllImport("user32.dll")]
    private static extern bool AdjustWindowRectExForDpi(ref RECT lpRect, uint dwStyle, bool bMenu, uint dwExStyle, uint dpi);

    [DllImport("user32.dll")]
    private static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);

    [DllImport("user32.dll")]
    private static extern bool SetCursorPos(int X, int Y);

    [DllImport("user32.dll")]
    private static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

    [DllImport("user32.dll")]
    private static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll")]
    private static extern bool PrintWindow(IntPtr hwnd, IntPtr hdcBlt, uint nFlags);

    public static void InitDpi()
    {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
    }

    public static IsolatedProcessHandle StartIsolatedProcess(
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
        // Strip inherited RASTRA_* overrides/secrets so test runs are strictly isolated.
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
        return new IsolatedProcessHandle(proc, outLogPath, errLogPath);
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
        for (int attempt = 0; attempt < 4; attempt++)
        {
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
            if (GetForegroundWindow() == hwnd)
                return true;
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
            throw new InvalidOperationException("SendInput key failed (vk=0x" + vk.ToString("X") + ", flags=0x" + flags.ToString("X") + ")");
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
            throw new InvalidOperationException("Target click point (" + pt.X + "," + pt.Y + ") lies outside virtual screen (" + vx + "," + vy + "," + vw + "x" + vh + ")");
        if (!SetCursorPos(pt.X, pt.Y))
            throw new InvalidOperationException("SetCursorPos failed at (" + pt.X + "," + pt.Y + ")");
        Thread.Sleep(25);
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
            Thread.Sleep(35);
            SendOneMouse(MOUSEEVENTF_LEFTUP);
            leftDown = false;
            Thread.Sleep(35);
        }
        finally
        {
            if (leftDown)
            {
                try { SendOneMouse(MOUSEEVENTF_LEFTUP); } catch { }
            }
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
                Thread.Sleep(20);
            }
            SendOneKey(vk, 0);
            keyDown = true;
            Thread.Sleep(25);
            SendOneKey(vk, KEYEVENTF_KEYUP);
            keyDown = false;
            Thread.Sleep(20);
            if (ctrl)
            {
                SendOneKey(VK_CONTROL, KEYEVENTF_KEYUP);
                ctrlDown = false;
                Thread.Sleep(20);
            }
        }
        finally
        {
            if (keyDown)
            {
                try { SendOneKey(vk, KEYEVENTF_KEYUP); } catch { }
            }
            if (ctrlDown)
            {
                try { SendOneKey(VK_CONTROL, KEYEVENTF_KEYUP); } catch { }
            }
        }
    }

    public static void SendUnicodeChar(IntPtr hwnd, char ch)
    {
        EnsureFocused(hwnd, "SendUnicodeChar");
        int sz = Marshal.SizeOf(typeof(INPUT));
        INPUT[] pair = new INPUT[2];
        pair[0].type = INPUT_KEYBOARD;
        pair[0].u.ki.wScan = (ushort)ch;
        pair[0].u.ki.dwFlags = KEYEVENTF_UNICODE;
        pair[1].type = INPUT_KEYBOARD;
        pair[1].u.ki.wScan = (ushort)ch;
        pair[1].u.ki.dwFlags = KEYEVENTF_UNICODE | KEYEVENTF_KEYUP;
        if (SendInput(2, pair, sz) != 2)
            throw new InvalidOperationException("SendInput UNICODE failed");
        Thread.Sleep(25);
    }

    public static int[] ResizeClientLogical(IntPtr hwnd, int widthPt, int heightPt, bool bypassClamp)
    {
        uint dpi = GetDpiForWindow(hwnd);
        if (dpi == 0) dpi = 96;
        int clientW = (int)Math.Round(widthPt * (dpi / 96.0));
        int clientH = (int)Math.Round(heightPt * (dpi / 96.0));
        RECT r = new RECT { Left = 0, Top = 0, Right = clientW, Bottom = clientH };
        AdjustWindowRectExForDpi(ref r, WS_OVERLAPPEDWINDOW, false, 0, dpi);
        int outerW = r.Right - r.Left;
        int outerH = r.Bottom - r.Top;
        int posX = bypassClamp ? 0 : 60;
        int posY = bypassClamp ? 0 : 12;
        uint flags = SWP_NOZORDER | (bypassClamp ? SWP_NOSENDCHANGING : 0u);
        if (!SetWindowPos(hwnd, IntPtr.Zero, posX, posY, outerW, outerH, flags))
            throw new InvalidOperationException("SetWindowPos failed for " + widthPt + "x" + heightPt);
        Thread.Sleep(60);
        RECT actual;
        if (!GetClientRect(hwnd, out actual))
            throw new InvalidOperationException("GetClientRect failed after resize");
        return new int[] { actual.Right - actual.Left, actual.Bottom - actual.Top, (int)dpi };
    }

    public static void CaptureWindowPng(IntPtr hwnd, string outPath)
    {
        RECT wr;
        if (!GetWindowRect(hwnd, out wr))
            throw new InvalidOperationException("GetWindowRect failed");
        int w = Math.Max(1, wr.Right - wr.Left);
        int h = Math.Max(1, wr.Bottom - wr.Top);
        using (var bmp = new Bitmap(w, h, PixelFormat.Format32bppArgb))
        {
            using (var g = Graphics.FromImage(bmp))
            {
                IntPtr hdc = g.GetHdc();
                try
                {
                    if (!PrintWindow(hwnd, hdc, PW_RENDERFULLCONTENT))
                        throw new InvalidOperationException("PrintWindow failed");
                }
                finally
                {
                    g.ReleaseHdc(hdc);
                }
            }
            // Verify captured client area is not a solid-black/empty frame.
            int distinctColors = 0;
            int firstRgb = -1;
            int yStart = Math.Min(h - 1, Math.Max(48, h / 10));
            int yEnd = Math.Max(yStart + 1, h - 16);
            int xStart = Math.Min(w - 1, 16);
            int xEnd = Math.Max(xStart + 1, w - 16);
            int stepX = Math.Max(1, (xEnd - xStart) / 16);
            int stepY = Math.Max(1, (yEnd - yStart) / 12);
            for (int y = yStart; y < yEnd; y += stepY)
            {
                for (int x = xStart; x < xEnd; x += stepX)
                {
                    int rgb = bmp.GetPixel(x, y).ToArgb() & 0x00FFFFFF;
                    if (firstRgb == -1) firstRgb = rgb;
                    else if (rgb != firstRgb) distinctColors++;
                }
            }
            if (distinctColors < 3)
                throw new InvalidOperationException("Captured screenshot appears blank/uniform (distinct samples=" + distinctColors + ")");
            bmp.Save(outPath, ImageFormat.Png);
        }
    }

    public static void RequestClose(IntPtr hwnd)
    {
        PostMessageW(hwnd, WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
    }
}
'@ -ReferencedAssemblies System.Drawing
}

[RastraWin32Driver]::InitDpi()

$preExistingRastraPids = @(Get-Process rastra -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
$runId = [Guid]::NewGuid().ToString('N').Substring(0, 10)
$tempRoot = [System.IO.Path]::GetFullPath((Join-Path ([System.IO.Path]::GetTempPath()) "rastra-ui-click-$runId"))
$testAppData = Join-Path $tempRoot 'appdata'
$testLocalAppData = Join-Path $tempRoot 'localappdata'
$testProfile = Join-Path $tempRoot 'profile'
$testTemp = Join-Path $tempRoot 'tmp'
$inspectFile = Join-Path $tempRoot 'inspect.json'
$shotDir = if ([string]::IsNullOrWhiteSpace($ScreenshotDir)) {
    Join-Path $tempRoot 'shots'
} elseif ([System.IO.Path]::IsPathRooted($ScreenshotDir)) {
    [System.IO.Path]::GetFullPath($ScreenshotDir)
} else {
    [System.IO.Path]::GetFullPath((Join-Path $PWD.Path $ScreenshotDir))
}
$pipePath = "\\.\pipe\rastra-ui-test-$PID-$runId"

[void][System.IO.Directory]::CreateDirectory($testAppData)
[void][System.IO.Directory]::CreateDirectory($testLocalAppData)
[void][System.IO.Directory]::CreateDirectory($testProfile)
[void][System.IO.Directory]::CreateDirectory($testTemp)
[void][System.IO.Directory]::CreateDirectory($shotDir)

$daemonHandle = $null
$guiHandle = $null
$daemonProc = $null
$guiProc = $null
$daemonPid = 0
$guiPid = 0
$guiHwnd = [IntPtr]::Zero
$lastReadInspectErr = ''
$results = New-Object System.Collections.Generic.List[string]

function Record-Pass([string]$msg) {
    $results.Add("PASS: $msg")
    Write-Host "[PASS] $msg" -ForegroundColor Green
}

function Start-IsolatedProcess([string]$name, [string]$filePath, [string]$arguments, [hashtable]$extraEnv) {
    $envDict = New-Object 'System.Collections.Generic.Dictionary[string,string]'
    $envDict['APPDATA'] = $testAppData
    $envDict['LOCALAPPDATA'] = $testLocalAppData
    $envDict['USERPROFILE'] = $testProfile
    $envDict['HOME'] = $testProfile
    $envDict['TEMP'] = $testTemp
    $envDict['TMP'] = $testTemp
    $envDict['RASTRA_TEST_OFFSCREEN_HOST'] = '1'
    foreach ($k in $extraEnv.Keys) {
        $envDict[[string]$k] = [string]$extraEnv[$k]
    }
    $outLog = Join-Path $tempRoot "$name.out.log"
    $errLog = Join-Path $tempRoot "$name.err.log"
    return [RastraWin32Driver]::StartIsolatedProcess($filePath, $arguments, $repoRoot, $envDict, $outLog, $errLog)
}

function Read-InspectJson {
    $script:lastReadInspectErr = ''
    for ($i = 0; $i -lt 15; $i++) {
        if (-not [System.IO.File]::Exists($inspectFile)) {
            $script:lastReadInspectErr = "inspect file not yet created ($inspectFile)"
            Start-Sleep -Milliseconds 15
            continue
        }
        try {
            $fs = [System.IO.File]::Open(
                $inspectFile,
                [System.IO.FileMode]::Open,
                [System.IO.FileAccess]::Read,
                ([System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete)
            )
            try {
                $sr = New-Object System.IO.StreamReader($fs, [System.Text.Encoding]::UTF8)
                $raw = $sr.ReadToEnd()
            } finally {
                $fs.Dispose()
            }
            if (-not [string]::IsNullOrWhiteSpace($raw)) {
                return ($raw | ConvertFrom-Json)
            }
            $script:lastReadInspectErr = 'inspect file was empty'
        } catch {
            $script:lastReadInspectErr = $_.Exception.Message
            Start-Sleep -Milliseconds 15
        }
    }
    return $null
}

function Wait-InspectCondition([string]$label, [scriptblock]$predicate, [int]$timeoutMs = 8000) {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $last = $null
    while ($sw.ElapsedMilliseconds -lt $timeoutMs) {
        if ($null -ne $guiProc -and $guiProc.HasExited) {
            $gErr = if ($null -ne $guiHandle) { $guiHandle.ReadStderrTail() } else { '' }
            throw "GUI process exited unexpectedly (code $($guiProc.ExitCode)) while waiting for: $label. stderr: $gErr"
        }
        $snap = Read-InspectJson
        if ($null -ne $snap) {
            $last = $snap
            if (& $predicate $snap) {
                return $snap
            }
        }
        Start-Sleep -Milliseconds 25
    }
    $diag = if ($null -ne $last) {
        "present_id=$($last.present_id) view=$($last.view) theme=$($last.theme_id) ipc_busy=$($last.ipc_busy) selected=$($last.selected_id) applied=$($last.applied_id) status_vis=$($last.status_visible) status='$($last.status)' daemon_run=$($last.daemon_running) paused=$($last.daemon_paused) search=$($last.search_open) query='$($last.query)' drawer=$($last.studio_drawer_open) vp=$($last.viewport_w)x$($last.viewport_h)"
    } else {
        "no inspect JSON available (last_err='$script:lastReadInspectErr')"
    }
    throw "Timed out ($timeoutMs ms) waiting for '$label'. Last state: $diag"
}

function Get-HitRect($snap, [string]$actionName) {
    $hitMatches = @($snap.hits | Where-Object { $_.action -eq $actionName })
    if ($hitMatches.Count -eq 0) {
        $avail = ($snap.hits | Select-Object -ExpandProperty action) -join ', '
        throw "Hit action '$actionName' not found in frame $($snap.frame_id) (view=$($snap.view)). Available: $avail"
    }
    return $hitMatches[$hitMatches.Count - 1]
}

function Rects-Overlap($a, $b) {
    $eps = 0.5
    return ($a.x -lt ($b.x + $b.w - $eps)) -and
           ($b.x -lt ($a.x + $a.w - $eps)) -and
           ($a.y -lt ($b.y + $b.h - $eps)) -and
           ($b.y -lt ($a.y + $a.h - $eps))
}

function Assert-CommandBladeAndLayout($snap, [string]$label) {
    $vw = [double]$snap.viewport_w
    $vh = [double]$snap.viewport_h
    $bladeActions = @(
        'TabLibrary', 'TabStudio', 'TabDisplays',
        'TogglePause', 'Apply',
        'ThemeSwatch:0', 'ThemeSwatch:1', 'ThemeSwatch:2', 'ThemeSwatch:3', 'ThemeSwatch:4'
    )
    $bladeHits = @()
    foreach ($act in $bladeActions) {
        $h = Get-HitRect $snap $act
        if ($h.w -le 0 -or $h.h -le 0) {
            throw "[$label] Hit '$act' has non-positive size ($($h.w)x$($h.h))"
        }
        if ($h.x -lt 0 -or $h.y -lt 0 -or ($h.x + $h.w) -gt ($vw + 0.5) -or ($h.y + $h.h) -gt ($vh + 0.5)) {
            throw "[$label] Hit '$act' clipped outside viewport ${vw}x${vh}: ($($h.x),$($h.y),$($h.w),$($h.h))"
        }
        $bladeHits += $h
    }
    for ($i = 0; $i -lt $bladeHits.Count; $i++) {
        for ($j = $i + 1; $j -lt $bladeHits.Count; $j++) {
            if (Rects-Overlap $bladeHits[$i] $bladeHits[$j]) {
                throw "[$label] Command Blade hit overlap: $($bladeHits[$i].action) vs $($bladeHits[$j].action)"
            }
        }
    }
    $bladeBlock = @($snap.hits | Where-Object { $_.action -eq 'Block' -and [Math]::Abs($_.y - 24.0) -lt 1.0 -and [Math]::Abs($_.h - 40.0) -lt 1.0 }) | Select-Object -Last 1
    if ($null -eq $bladeBlock) {
        throw "[$label] Command Blade Block rect not found"
    }
    $leftMargin = [double]$bladeBlock.x
    $rightMargin = $vw - ([double]$bladeBlock.x + [double]$bladeBlock.w)
    if ($vw -ge 1024.0) {
        if ($rightMargin -lt 136.0 - 0.5) {
            throw "[$label] Command Blade right margin $rightMargin pt < 136pt Win11 caption clearance at ${vw}x${vh}"
        }
        if ($leftMargin -lt 76.0 - 0.5) {
            throw "[$label] Command Blade left margin $leftMargin pt < 76pt at ${vw}x${vh}"
        }
    }
    foreach ($h in $snap.hits) {
        if ($h.action -eq 'Block') { continue }
        if ($h.action -match '^(SelectAsset|ApplyAsset|OpenAssetStudio):') { continue }
        if ($h.w -le 0 -or $h.h -le 0) {
            throw "[$label] Interactive hit '$($h.action)' has zero/negative size"
        }
        if ($h.x -lt -1.0 -or $h.y -lt -1.0 -or ($h.x + $h.w) -gt ($vw + 1.5) -or ($h.y + $h.h) -gt ($vh + 1.5)) {
            throw "[$label] Interactive hit '$($h.action)' clipped outside ${vw}x${vh}: ($($h.x),$($h.y),$($h.w),$($h.h))"
        }
    }
}

function Click-Action($snap, [string]$actionName) {
    $h = Get-HitRect $snap $actionName
    $cx = [double]$h.x + ([double]$h.w * 0.5)
    $cy = [double]$h.y + ([double]$h.h * 0.5)
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, $cx, $cy, [double]$snap.ui_scale)
    return $h
}

function Save-Shot([string]$fileName) {
    $dest = Join-Path $shotDir $fileName
    [RastraWin32Driver]::CaptureWindowPng($guiHwnd, $dest)
    $len = (Get-Item -LiteralPath $dest).Length
    if ($len -le 1024) {
        throw "Captured screenshot '$dest' is unexpectedly small ($len bytes)"
    }
    return $dest
}

try {
    Write-Host "=== Rastra Live Win32 Click-Through Harness (Suite=$Suite) ===" -ForegroundColor Cyan
    Write-Host "Binary: $exePath"
    Write-Host "Isolated pipe: $pipePath"
    Write-Host "Pre-existing rastra PIDs (protected): $($preExistingRastraPids -join ', ')"

    # 1. Start isolated foreground test daemon with --no-restore, --duration, and RASTRA_TEST_OFFSCREEN_HOST=1.
    $daemonHandle = Start-IsolatedProcess 'daemon' $exePath "daemon --foreground --no-restore --socket `"$pipePath`" --duration $DaemonDurationSec" @{}
    $daemonProc = $daemonHandle.Process
    $daemonPid = [int]$daemonProc.Id
    Start-Sleep -Milliseconds 600
    if ($daemonProc.HasExited) {
        $dErr = $daemonHandle.ReadStderrTail()
        throw "Isolated test daemon exited prematurely (code $($daemonProc.ExitCode)): $dErr"
    }
    Record-Pass "Isolated test daemon started (PID=$($daemonProc.Id), --foreground --no-restore --duration $DaemonDurationSec, offscreen host)"

    # 2. Launch live Win32 GUI pointing strictly at isolated pipe + temp APPDATA + inspect file.
    $guiHandle = Start-IsolatedProcess 'gui' $exePath "gui --socket `"$pipePath`" --view library --theme twilight_slate" @{
        'RASTRA_UI_TEST_INSPECT_FILE' = $inspectFile
    }
    $guiProc = $guiHandle.Process
    $guiPid = [int]$guiProc.Id

    $swWin = [System.Diagnostics.Stopwatch]::StartNew()
    while ($swWin.ElapsedMilliseconds -lt 10000) {
        if ($guiProc.HasExited) {
            $gErr = $guiHandle.ReadStderrTail()
            throw "Test GUI exited prematurely (code $($guiProc.ExitCode)): $gErr"
        }
        $guiHwnd = [RastraWin32Driver]::FindRastraWindow($guiProc.Id)
        if ($guiHwnd -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 40
    }
    if ($guiHwnd -eq [IntPtr]::Zero) {
        throw "Could not find visible RastraUiWindow for PID $($guiProc.Id)"
    }

    $snap = Wait-InspectCondition "initial present + daemon telemetry + catalog hydration" {
        param($s)
        ($s.present_id -ge 1) -and $s.daemon_running -and ($s.items_count -gt 0) -and ($null -ne $s.selected_id)
    } 12000
    Assert-CommandBladeAndLayout $snap "startup-library"
    [RastraWin32Driver]::EnsureFocused($guiHwnd, "startup")
    Start-Sleep -Milliseconds 150
    $shot1 = Save-Shot "01_library_twilight.png"
    Record-Pass "Live GUI opened & hydrated (PID=$($guiProc.Id), present=$($snap.present_id), vp=$($snap.viewport_w)x$($snap.viewport_h)@$($snap.ui_scale)x, items=$($snap.items_count), shot=$shot1)"

    # 3. Command Blade navigation clicks: LIBRARY -> STUDIO -> DISPLAYS -> LIBRARY.
    [void](Click-Action $snap 'TabStudio')
    $snap = Wait-InspectCondition "TabStudio click -> view=studio" { param($s) $s.view -eq 'studio' }
    Assert-CommandBladeAndLayout $snap "studio-twilight"
    Start-Sleep -Milliseconds 350
    [void](Save-Shot "02_studio_twilight.png")

    [void](Click-Action $snap 'TabDisplays')
    $snap = Wait-InspectCondition "TabDisplays click -> view=displays" { param($s) $s.view -eq 'displays' }
    Assert-CommandBladeAndLayout $snap "displays-twilight"
    Start-Sleep -Milliseconds 250
    [void](Save-Shot "03_displays_twilight.png")

    [void](Click-Action $snap 'TabLibrary')
    $snap = Wait-InspectCondition "TabLibrary click -> view=library" { param($s) $s.view -eq 'library' }
    Assert-CommandBladeAndLayout $snap "library-return"
    Record-Pass "Command Blade nav clicks LIBRARY -> STUDIO -> DISPLAYS -> LIBRARY (0 clipping/overlap)"

    # 4. All 5 Theme Swatches (0..4) + dark/light screenshots.
    $themeOrder = @(
        @{ idx = 1; id = 'morning_mist' },
        @{ idx = 2; id = 'limestone_braun' },
        @{ idx = 3; id = 'blueprint_fog' },
        @{ idx = 4; id = 'celadon_sage' },
        @{ idx = 0; id = 'twilight_slate' }
    )
    foreach ($t in $themeOrder) {
        [void](Click-Action $snap "ThemeSwatch:$($t.idx)")
        $expectedId = $t.id
        $snap = Wait-InspectCondition "ThemeSwatch:$($t.idx) -> $expectedId" { param($s) $s.theme_id -eq $expectedId }
        Assert-CommandBladeAndLayout $snap "theme-$expectedId"
        if ($expectedId -eq 'limestone_braun') {
            Start-Sleep -Milliseconds 260
            [void](Save-Shot "04_library_limestone.png")
        } elseif ($expectedId -eq 'celadon_sage') {
            Start-Sleep -Milliseconds 260
            [void](Save-Shot "05_library_celadon.png")
        }
    }
    [void](Click-Action $snap 'TabStudio')
    $snap = Wait-InspectCondition "Studio for Limestone capture" { param($s) $s.view -eq 'studio' }
    [void](Click-Action $snap 'ThemeSwatch:2')
    $snap = Wait-InspectCondition "Studio Limestone theme" { param($s) $s.theme_id -eq 'limestone_braun' }
    Start-Sleep -Milliseconds 350
    [void](Save-Shot "06_studio_limestone.png")
    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore Twilight Slate" { param($s) $s.theme_id -eq 'twilight_slate' }
    Start-Sleep -Milliseconds 260
    Record-Pass "All 5 Theme Swatches (0..4) verified + dark/light screenshots captured"

    # 5. [ APPLY ] -> SAVING -> APPLIED + zero Command Blade shift + toast dismiss via [ x ] click AND Esc.
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "clear pre-apply toast" { param($s) -not $s.status_visible }
    }
    $applyBefore = Get-HitRect $snap 'Apply'
    $pauseBefore = Get-HitRect $snap 'TogglePause'
    $targetSel = $snap.selected_id

    [void](Click-Action $snap 'Apply')
    $sawSaving = $false
    $swApply = [System.Diagnostics.Stopwatch]::StartNew()
    while ($swApply.ElapsedMilliseconds -lt 10000) {
        $cur = Read-InspectJson
        if ($null -ne $cur) {
            $snap = $cur
            $curApply = Get-HitRect $cur 'Apply'
            $curPause = Get-HitRect $cur 'TogglePause'
            if ([Math]::Abs($curApply.x - $applyBefore.x) -gt 0.01 -or
                [Math]::Abs($curApply.w - $applyBefore.w) -gt 0.01 -or
                [Math]::Abs($curPause.x - $pauseBefore.x) -gt 0.01) {
                throw "Command Blade shifted during APPLY transition! before=($($applyBefore.x),$($applyBefore.w)) now=($($curApply.x),$($curApply.w))"
            }
            if ($cur.ipc_busy) {
                $sawSaving = $true
            }
            if ((-not $cur.ipc_busy) -and (-not $cur.applied_dirty) -and ($cur.applied_id -eq $targetSel) -and $cur.status_visible) {
                break
            }
        }
        Start-Sleep -Milliseconds 12
    }
    if ($snap.ipc_busy -or $snap.applied_dirty -or ($snap.applied_id -ne $targetSel) -or (-not $snap.status_visible)) {
        throw "APPLY did not reach APPLIED state cleanly (ipc_busy=$($snap.ipc_busy), dirty=$($snap.applied_dirty), applied=$($snap.applied_id), target=$targetSel, status_vis=$($snap.status_visible), status='$($snap.status)')"
    }
    $toastRect = Get-HitRect $snap 'DismissStatus'
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, ([double]$toastRect.x + [double]$toastRect.w - 12.0), ([double]$toastRect.y + [double]$toastRect.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Toast dismiss via [ x ] click" { param($s) -not $s.status_visible }

    [void](Click-Action $snap 'ThemeSwatch:1')
    $snap = Wait-InspectCondition "Toast visible after ThemeSwatch:1" { param($s) $s.theme_id -eq 'morning_mist' -and $s.status_visible }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Toast dismiss via Esc" { param($s) -not $s.status_visible }
    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore Twilight Slate after toast test" { param($s) $s.theme_id -eq 'twilight_slate' }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Clear restore toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "APPLY -> SAVING (observed=$sawSaving) -> APPLIED with 0.00px blade shift + toast dismissed on [ x ] click AND Esc"

    # 6. Pause / Resume button [ || ] / [ > ].
    $initPaused = [bool]$snap.daemon_paused
    [void](Click-Action $snap 'TogglePause')
    $snap = Wait-InspectCondition "TogglePause click 1" { param($s) ([bool]$s.daemon_paused) -ne $initPaused }
    $afterClick1 = [bool]$snap.daemon_paused
    [void](Click-Action $snap 'TogglePause')
    $snap = Wait-InspectCondition "TogglePause click 2" { param($s) ([bool]$s.daemon_paused) -eq $initPaused }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Clear pause toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "Pause/Resume button toggled daemon cleanly ($initPaused -> $afterClick1 -> $initPaused)"

    # 7. Keyboard shortcuts: Ctrl+1/2/3/F, FILTERS+Ctrl+F, search Space/[ isolation, Esc, Space pause, '[' Studio drawer.
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'3')
    $snap = Wait-InspectCondition "Ctrl+3 -> displays" { param($s) $s.view -eq 'displays' }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'1')
    $snap = Wait-InspectCondition "Ctrl+1 -> library" { param($s) $s.view -eq 'library' }

    [void](Click-Action $snap 'ToggleFilters')
    $snap = Wait-InspectCondition "ToggleFilters opens popover" { param($s) $s.filters_open }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'F')
    $snap = Wait-InspectCondition "Ctrl+F closes FILTERS and focuses Search" { param($s) ($s.view -eq 'library') -and $s.search_open -and (-not $s.filters_open) }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Esc closes Search before cross-view Ctrl+F test" { param($s) -not $s.search_open }

    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'2')
    $snap = Wait-InspectCondition "Ctrl+2 -> studio" { param($s) $s.view -eq 'studio' }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'F')
    $snap = Wait-InspectCondition "Ctrl+F -> library + search_open" { param($s) ($s.view -eq 'library') -and $s.search_open }

    $pausedBeforeType = [bool]$snap.daemon_paused
    $drawerBeforeType = [bool]$snap.studio_drawer_open
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, 'a')
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x20) # real VK_SPACE
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, '[')
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, 'b')
    $snap = Wait-InspectCondition "Typing 'a [b' into focused search" { param($s) $s.query -like '*a `[b*' }
    if (([bool]$snap.daemon_paused) -ne $pausedBeforeType) {
        throw "BUG: Space triggered daemon pause while Search input was focused!"
    }
    if (([bool]$snap.studio_drawer_open) -ne $drawerBeforeType) {
        throw "BUG: '[' triggered Studio drawer while Search input was focused!"
    }

    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Esc closes Search input" { param($s) -not $s.search_open }

    $pausedBeforeSpace = [bool]$snap.daemon_paused
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x20)
    $snap = Wait-InspectCondition "Space toggles daemon pause ON" { param($s) ([bool]$s.daemon_paused) -ne $pausedBeforeSpace }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x20)
    $snap = Wait-InspectCondition "Space toggles daemon pause OFF" { param($s) ([bool]$s.daemon_paused) -eq $pausedBeforeSpace }

    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'2')
    $snap = Wait-InspectCondition "Ctrl+2 -> studio for drawer test" { param($s) $s.view -eq 'studio' }
    if ($snap.studio_drawer_open) {
        throw "Expected Studio Saved drawer collapsed initially"
    }
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, '[')
    $snap = Wait-InspectCondition "'[' opens Studio Saved drawer" { param($s) $s.studio_drawer_open }
    Assert-CommandBladeAndLayout $snap "studio-drawer-open"
    Start-Sleep -Milliseconds 250
    [void](Save-Shot "07_studio_drawer_open.png")
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, '[')
    $snap = Wait-InspectCondition "'[' closes Studio Saved drawer" { param($s) -not $s.studio_drawer_open }
    Record-Pass "Keyboard shortcuts Ctrl+1/2/3/F, FILTERS+Ctrl+F, search Space/[ isolation, Esc, Space pause, and '[' Studio drawer verified"

    # 8. Window resize across 1120x680, 1280x760, 1600x900 across views.
    $sizes = @(
        @{ w = 1120; h = 680; bypass = $false },
        @{ w = 1280; h = 760; bypass = $false },
        @{ w = 1600; h = 900; bypass = $true }
    )
    foreach ($sz in $sizes) {
        $targetW = $sz.w
        $targetH = $sz.h
        $actualPx = [RastraWin32Driver]::ResizeClientLogical($guiHwnd, $targetW, $targetH, $sz.bypass)
        $snap = Wait-InspectCondition "Resize to ${targetW}x${targetH}" {
            param($s)
            ([Math]::Abs([double]$s.viewport_w - $targetW) -le 6.0) -and
            ([Math]::Abs([double]$s.viewport_h - $targetH) -le 6.0)
        } 4000
        foreach ($v in @('TabLibrary', 'TabStudio', 'TabDisplays')) {
            [void](Click-Action $snap $v)
            $wantView = $v.Substring(3).ToLowerInvariant()
            $snap = Wait-InspectCondition "Resize ${targetW}x${targetH} -> $wantView" { param($s) $s.view -eq $wantView }
            Assert-CommandBladeAndLayout $snap "resize-${targetW}x${targetH}-$wantView"
        }
        Record-Pass "Resize ${targetW}x${targetH} verified across Library/Studio/Displays (actual=$($snap.viewport_w)x$($snap.viewport_h), px=$($actualPx[0])x$($actualPx[1])@dpi=$($actualPx[2]))"
    }

    # Clean graceful exit via WM_CLOSE.
    [RastraWin32Driver]::RequestClose($guiHwnd)
    if (-not $guiProc.WaitForExit(5000)) {
        throw "GUI did not exit cleanly within 5s after WM_CLOSE"
    }
    if ($guiProc.ExitCode -ne 0) {
        $gErr = $guiHandle.ReadStderrTail()
        throw "GUI exited with non-zero code $($guiProc.ExitCode): $gErr"
    }
    Record-Pass "Graceful WM_CLOSE exit (exit code 0)"

    Write-Host "`n=== ALL $($results.Count) CHECKS PASSED ===" -ForegroundColor Cyan
    Write-Host "Screenshots saved in: $shotDir"
}
finally {
    try { [RastraWin32Driver]::ReleaseAllModifiersAndMouse() } catch { Write-Warning "Modifier release error: $($_.Exception.Message)" }

    if ($null -ne $guiProc -and -not $guiProc.HasExited) {
        try {
            if ($guiHwnd -ne [IntPtr]::Zero) { [RastraWin32Driver]::RequestClose($guiHwnd) }
            if (-not $guiProc.WaitForExit(2000)) {
                $guiProc.Kill()
                [void]$guiProc.WaitForExit(3000)
            }
        } catch {
            Write-Warning "GUI teardown error: $($_.Exception.Message)"
        }
    }
    if ($null -ne $daemonProc -and -not $daemonProc.HasExited) {
        try {
            $daemonProc.Kill()
            [void]$daemonProc.WaitForExit(3000)
        } catch {
            Write-Warning "Daemon teardown error: $($_.Exception.Message)"
        }
    }
    if ($null -ne $guiHandle) { $guiHandle.Dispose() }
    if ($null -ne $daemonHandle) { $daemonHandle.Dispose() }

    if (-not $KeepArtifacts -and [System.IO.Directory]::Exists($tempRoot)) {
        try {
            [System.IO.Directory]::Delete($tempRoot, $true)
        } catch {
            Write-Warning "Failed to clean temp dir '$tempRoot': $($_.Exception.Message)"
        }
    }

    # Verify ZERO leaked rastra processes from THIS run (using pre-Dispose PIDs + pipe/runId so concurrent worktrees never false-positive).
    $ownedPids = @()
    if ($guiPid -gt 0) { $ownedPids += $guiPid }
    if ($daemonPid -gt 0) { $ownedPids += $daemonPid }
    $leaked = @(
        Get-CimInstance Win32_Process -Filter "Name='rastra.exe'" -ErrorAction SilentlyContinue |
            Where-Object {
                ($preExistingRastraPids -notcontains [int]$_.ProcessId) -and (
                    ($ownedPids -contains [int]$_.ProcessId) -or
                    ($ownedPids -contains [int]$_.ParentProcessId) -or
                    ($_.CommandLine -and ($_.CommandLine.Contains($pipePath) -or $_.CommandLine.Contains($runId)))
                )
            } |
            Select-Object -ExpandProperty ProcessId
    )
    if ($leaked.Count -gt 0) {
        throw "Leaked rastra PIDs from this run detected after teardown: $($leaked -join ', ')"
    }
}
