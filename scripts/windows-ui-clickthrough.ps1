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
    [ValidateSet('blade', 'library', 'filters', 'studio-saved', 'studio-fx', 'displays')]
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

    [DllImport("user32.dll")]
    private static extern bool OpenClipboard(IntPtr hWndNewOwner);

    [DllImport("user32.dll")]
    private static extern bool CloseClipboard();

    [DllImport("user32.dll")]
    private static extern bool EmptyClipboard();

    [DllImport("user32.dll")]
    private static extern IntPtr SetClipboardData(uint uFormat, IntPtr hMem);

    [DllImport("kernel32.dll")]
    private static extern IntPtr GlobalAlloc(uint uFlags, UIntPtr dwBytes);

    [DllImport("kernel32.dll")]
    private static extern IntPtr GlobalLock(IntPtr hMem);

    [DllImport("kernel32.dll")]
    private static extern bool GlobalUnlock(IntPtr hMem);

    [DllImport("kernel32.dll")]
    private static extern IntPtr GlobalFree(IntPtr hMem);

    private const uint CF_UNICODETEXT = 13;
    private const uint GMEM_MOVEABLE_DDESHARE = 0x2002;

    public static void SetClipboardText(string text)
    {
        for (int attempt = 0; attempt < 10; attempt++)
        {
            if (OpenClipboard(IntPtr.Zero))
            {
                try
                {
                    EmptyClipboard();
                    if (!string.IsNullOrEmpty(text))
                    {
                        byte[] bytes = Encoding.Unicode.GetBytes(text + "\0");
                        IntPtr hGlobal = GlobalAlloc(GMEM_MOVEABLE_DDESHARE, (UIntPtr)bytes.Length);
                        if (hGlobal == IntPtr.Zero)
                            throw new InvalidOperationException("GlobalAlloc failed for clipboard");
                        bool transferred = false;
                        try
                        {
                            IntPtr locked = GlobalLock(hGlobal);
                            if (locked == IntPtr.Zero)
                                throw new InvalidOperationException("GlobalLock failed for clipboard");
                            try
                            {
                                Marshal.Copy(bytes, 0, locked, bytes.Length);
                            }
                            finally
                            {
                                GlobalUnlock(hGlobal);
                            }
                            if (SetClipboardData(CF_UNICODETEXT, hGlobal) == IntPtr.Zero)
                                throw new InvalidOperationException("SetClipboardData failed");
                            transferred = true;
                        }
                        finally
                        {
                            if (!transferred)
                                GlobalFree(hGlobal);
                        }
                    }
                    return;
                }
                finally
                {
                    CloseClipboard();
                }
            }
            Thread.Sleep(25);
        }
        throw new InvalidOperationException("Failed to open Win32 clipboard after retries");
    }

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

    public static void FastClickClientLogical(IntPtr hwnd, double lx, double ly, double uiScale, int holdMs, int postMs)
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
            throw new InvalidOperationException("Target fast-click point (" + pt.X + "," + pt.Y + ") lies outside virtual screen");
        if (!SetCursorPos(pt.X, pt.Y))
            throw new InvalidOperationException("SetCursorPos failed");
        Thread.Sleep(10);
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
            if (leftDown)
            {
                try { SendOneMouse(MOUSEEVENTF_LEFTUP); } catch { }
            }
        }
    }

    public static void DragClientLogical(IntPtr hwnd, double x1, double y1, double x2, double y2, double uiScale, int steps, bool allowOutsideWindow)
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
            Thread.Sleep(25);
            for (int i = 1; i <= nSteps; i++)
            {
                double t = (double)i / (double)nSteps;
                double lx = x1 + (x2 - x1) * t;
                double ly = y1 + (y2 - y1) * t;
                POINT pt = new POINT
                {
                    X = (int)Math.Round(lx * uiScale),
                    Y = (int)Math.Round(ly * uiScale)
                };
                if (!ClientToScreen(hwnd, ref pt))
                    throw new InvalidOperationException("ClientToScreen failed during drag");
                if (allowOutsideWindow)
                {
                    pt.X = Math.Max(vx + 2, Math.Min(vx + vw - 3, pt.X));
                    pt.Y = Math.Max(vy + 2, Math.Min(vy + vh - 3, pt.Y));
                }
                else if (pt.X < vx || pt.X >= vx + vw || pt.Y < vy || pt.Y >= vy + vh)
                {
                    throw new InvalidOperationException("Drag point (" + pt.X + "," + pt.Y + ") lies outside virtual screen");
                }
                SetCursorPos(pt.X, pt.Y);
                Thread.Sleep(16);
            }
            Thread.Sleep(25);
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

    public static void WriteSolidPng(string path, int width, int height, int r, int g, int b)
    {
        using (var bmp = new Bitmap(width, height, PixelFormat.Format32bppArgb))
        {
            using (var gr = Graphics.FromImage(bmp))
            using (var brush = new System.Drawing.Drawing2D.LinearGradientBrush(
                new Rectangle(0, 0, width, height),
                Color.FromArgb(255, Math.Max(0, Math.Min(255, r)), Math.Max(0, Math.Min(255, g)), Math.Max(0, Math.Min(255, b))),
                Color.FromArgb(255, Math.Max(0, Math.Min(255, r / 3 + 28)), Math.Max(0, Math.Min(255, g / 3 + 32)), Math.Max(0, Math.Min(255, b / 3 + 42))),
                35f))
            {
                gr.FillRectangle(brush, 0, 0, width, height);
                using (var pen = new Pen(Color.FromArgb(220, 240, 242, 246), 3f))
                {
                    gr.DrawRectangle(pen, 24, 24, width - 48, height - 48);
                    gr.DrawLine(pen, 24, height / 2, width - 24, height / 2);
                }
            }
            bmp.Save(path, ImageFormat.Png);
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

    public static void SendUnicodeText(IntPtr hwnd, string text)
    {
        if (string.IsNullOrEmpty(text)) return;
        foreach (char ch in text)
        {
            SendUnicodeChar(hwnd, ch);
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
        Thread.Sleep(40);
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
$runRegSubKey = 'Software\Microsoft\Windows\CurrentVersion\Run'
$runRegValueName = 'Rastra'
$preRunSnapshotTaken = $false
$preRunValExisted = $false
$preRunValData = $null
$preRunValKind = [Microsoft.Win32.RegistryValueKind]::String
if ($Suite -eq 'displays') {
    $rkPre = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($runRegSubKey, $false)
    if ($null -ne $rkPre) {
        try {
            $rawPre = $rkPre.GetValue($runRegValueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            if ($null -ne $rawPre) {
                $preRunValExisted = $true
                $preRunValData = $rawPre
                $preRunValKind = $rkPre.GetValueKind($runRegValueName)
            }
        } finally {
            $rkPre.Dispose()
        }
    }
    $preRunSnapshotTaken = $true
}

function Read-HkcuRunRastra {
    $rk = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($runRegSubKey, $false)
    if ($null -eq $rk) { return $null }
    try {
        return $rk.GetValue($runRegValueName, $null, [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    } finally {
        $rk.Dispose()
    }
}

function Restore-HkcuRunRastra {
    if (-not $preRunSnapshotTaken) { return }
    $rk = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($runRegSubKey, $true)
    if ($null -eq $rk) {
        if ($preRunValExisted) {
            $rk = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($runRegSubKey, $true)
        } else {
            return
        }
    }
    try {
        if ($preRunValExisted) {
            $rk.SetValue($runRegValueName, $preRunValData, $preRunValKind)
        } else {
            $rk.DeleteValue($runRegValueName, $false)
        }
    } finally {
        $rk.Dispose()
    }
}

function Assert-HkcuRunRestored {
    if (-not $preRunSnapshotTaken) { return }
    $curVal = Read-HkcuRunRastra
    if ($preRunValExisted) {
        if ($null -eq $curVal -or ([string]$curVal -ne [string]$preRunValData)) {
            throw "HKCU Run\\Rastra mismatch after restore! expected='$preRunValData' actual='$curVal'"
        }
    } else {
        if ($null -ne $curVal) {
            throw "HKCU Run\\Rastra was absent pre-run but exists after restore: '$curVal'"
        }
    }
}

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
        "present_id=$($last.present_id) view=$($last.view) theme=$($last.theme_id) filter=$($last.filter) purity=$($last.purity) filters=$($last.filters_open) filtered=$($last.filtered_count) scroll=$($last.scroll_y)/$($last.max_scroll_y) topic=$($last.wallhaven_topic) hov=$($last.hovered_asset_id) ipc_busy=$($last.ipc_busy) selected=$($last.selected_id) applied=$($last.applied_id) status_vis=$($last.status_visible) status='$($last.status)' daemon_run=$($last.daemon_running) paused=$($last.daemon_paused) search=$($last.search_open) query='$($last.query)' drawer=$($last.studio_drawer_open) vp=$($last.viewport_w)x$($last.viewport_h)"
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

function Assert-LibraryLayout($snap, [string]$label) {
    Assert-CommandBladeAndLayout $snap $label
    $vw = [double]$snap.viewport_w
    $vh = [double]$snap.viewport_h
    $tabActions = @(
        'SetFilter:0', 'SetFilter:1', 'SetFilter:2', 'SetFilter:3',
        'SetFilter:5', 'SetFilter:6', 'SetFilter:7',
        'ToggleFilters', 'ToggleSearch', 'ToggleImport'
    )
    $barHits = @()
    foreach ($act in $tabActions) {
        $h = Get-HitRect $snap $act
        if ($h.w -le 0 -or $h.h -le 0) {
            throw "[$label] Library hit '$act' has non-positive size ($($h.w)x$($h.h))"
        }
        if ($h.x -lt 0 -or $h.y -lt 0 -or ($h.x + $h.w) -gt ($vw + 0.5) -or ($h.y + $h.h) -gt ($vh + 0.5)) {
            throw "[$label] Library hit '$act' clipped outside ${vw}x${vh}: ($($h.x),$($h.y),$($h.w),$($h.h))"
        }
        $barHits += $h
    }
    $purHits = @($snap.hits | Where-Object { $_.action -match '^SetContentPurity:' })
    if ($purHits.Count -eq 0) {
        throw "[$label] Missing ContentPurity pill hit"
    }
    $barHits += $purHits[0]
    for ($i = 0; $i -lt $barHits.Count; $i++) {
        for ($j = $i + 1; $j -lt $barHits.Count; $j++) {
            if (Rects-Overlap $barHits[$i] $barHits[$j]) {
                throw "[$label] Filter Blade overlap: $($barHits[$i].action) vs $($barHits[$j].action)"
            }
        }
    }
    if ($snap.filter -eq 'wallhaven') {
        $topicHits = @()
        for ($ti = 0; $ti -lt 9; $ti++) {
            $th = Get-HitRect $snap "SetWallhavenTopic:$ti"
            if ($th.w -le 0 -or $th.h -le 0) {
                throw "[$label] Topic chip $ti has non-positive size"
            }
            if ($th.x -lt 0 -or $th.y -lt 0 -or ($th.x + $th.w) -gt ($vw + 0.5) -or ($th.y + $th.h) -gt ($vh + 0.5)) {
                throw "[$label] Topic chip $ti clipped outside ${vw}x${vh}"
            }
            $topicHits += $th
        }
        for ($i = 0; $i -lt $topicHits.Count; $i++) {
            for ($j = $i + 1; $j -lt $topicHits.Count; $j++) {
                if (Rects-Overlap $topicHits[$i] $topicHits[$j]) {
                    throw "[$label] Topic chip overlap: $($topicHits[$i].action) vs $($topicHits[$j].action)"
                }
            }
        }
    }
}

function Find-SafeCardHit($snap, [string]$excludeAssetId = '') {
    $vw = [double]$snap.viewport_w
    $vh = [double]$snap.viewport_h
    $safeTop = 96.0
    if ($snap.status_visible) { $safeTop = 114.0 }
    $safeBot = $vh - 76.0
    if ($snap.filter -eq 'wallhaven') { $safeBot -= 36.0 }
    if ($snap.search_open -or $snap.import_open) { $safeBot -= 50.0 }
    $cards = @($snap.hits | Where-Object { $_.action -match '^SelectAsset:([0-9a-f]{16})$' })
    $best = $null
    $bestArea = -1.0
    foreach ($c in $cards) {
        $aid = $c.action.Substring('SelectAsset:'.Length)
        if (-not [string]::IsNullOrEmpty($excludeAssetId) -and $aid -eq $excludeAssetId) { continue }
        $visTop = [Math]::Max([double]$c.y, $safeTop)
        $visBot = [Math]::Min([double]$c.y + [double]$c.h, $safeBot)
        $visLeft = [Math]::Max([double]$c.x, 8.0)
        $visRight = [Math]::Min([double]$c.x + [double]$c.w, $vw - 8.0)
        $visH = $visBot - $visTop
        $visW = $visRight - $visLeft
        if ($visH -ge 110.0 -and $visW -ge 120.0) {
            $area = $visH * $visW
            if ($area -gt $bestArea) {
                $bestArea = $area
                $best = [pscustomobject]@{
                    asset_id = $aid
                    hit = $c
                    cx = ($visLeft + $visRight) * 0.5
                    cy = ($visTop + $visBot) * 0.5
                    vis_top = $visTop
                    vis_bot = $visBot
                }
            }
        }
    }
    if ($null -eq $best) {
        throw "No safely visible library card found (filter=$($snap.filter), count=$($cards.Count), safeY=$safeTop..$safeBot)"
    }
    return $best
}

function Assert-CardHoverOverlay($snap, [string]$assetId, [string]$label) {
    $vw = [double]$snap.viewport_w
    $vh = [double]$snap.viewport_h
    $app = Get-HitRect $snap "ApplyAsset:$assetId"
    $fx = Get-HitRect $snap "OpenAssetStudio:$assetId"
    if ($app.w -lt 40.0 -or $app.h -lt 36.0 -or $fx.w -lt 24.0 -or $fx.h -lt 36.0) {
        throw "[$label] Hover badge too small: apply=$($app.w)x$($app.h) fx=$($fx.w)x$($fx.h)"
    }
    if (Rects-Overlap $app $fx) {
        throw "[$label] Hover badge APPLY and FX rects overlap!"
    }
    foreach ($r in @($app, $fx)) {
        if ($r.x -lt 0 -or $r.y -lt 0 -or ($r.x + $r.w) -gt ($vw + 0.5) -or ($r.y + $r.h) -gt ($vh + 0.5)) {
            throw "[$label] Hover badge clipped outside ${vw}x${vh}: ($($r.x),$($r.y),$($r.w),$($r.h))"
        }
    }
    return @{ apply = $app; fx = $fx }
}

function Assert-FiltersPopoverLayout($snap, [string]$label) {
    Assert-LibraryLayout $snap $label
    if (-not $snap.filters_open) {
        throw "[$label] Expected filters_open=true"
    }
    $vw = [double]$snap.viewport_w
    $vh = [double]$snap.viewport_h
    $popBlock = @($snap.hits | Where-Object { $_.action -eq 'Block' -and [double]$_.h -ge 190.0 -and [double]$_.w -ge 290.0 }) | Select-Object -Last 1
    if ($null -eq $popBlock) {
        throw "[$label] FILTERS popover Block rect not found"
    }
    $px = [double]$popBlock.x
    $py = [double]$popBlock.y
    $pw = [double]$popBlock.w
    $ph = [double]$popBlock.h
    if ($px -lt 20.0 -or ($px + $pw) -gt ($vw - 20.0 + 0.5)) {
        throw "[$label] Popover X clipped outside ${vw}x${vh}: ($px,$py,${pw}x${ph})"
    }
    $cmdBottom = 64.0
    if ($py -lt ($cmdBottom + 8.0)) {
        throw "[$label] Popover top ($py) collides with Command Blade ($cmdBottom)"
    }
    $bladeTop = $vh - 24.0 - 40.0
    $maxBot = if ($snap.filter -eq 'wallhaven') { $bladeTop - 8.0 - 26.0 - 6.0 } else { $bladeTop - 6.0 }
    if (($py + $ph) -gt ($maxBot + 1.0)) {
        throw "[$label] Popover bottom ($($py + $ph)) collides with Filter Blade/Topic Strip ($maxBot) at ${vw}x${vh}"
    }
    $rst = Get-HitRect $snap 'ResetFilters'
    $popCloseHits = @($snap.hits | Where-Object { $_.action -eq 'ToggleFilters' -and [double]$_.y -lt $bladeTop })
    if ($popCloseHits.Count -eq 0) {
        throw "[$label] Missing popover header [x] close button"
    }
    $popClose = $popCloseHits[$popCloseHits.Count - 1]
    if (Rects-Overlap $rst $popClose) {
        throw "[$label] Popover RESET overlaps header [x] close button"
    }
    $requiredInPop = @(
        'ResetFilters',
        'SetResolutionFilter:0', 'SetResolutionFilter:1', 'SetResolutionFilter:2', 'SetResolutionFilter:3',
        'SetAspectFilter:0', 'SetAspectFilter:1', 'SetAspectFilter:2', 'SetAspectFilter:3',
        'SetWallhavenCategory:0', 'SetWallhavenCategory:1', 'SetWallhavenCategory:2', 'SetWallhavenCategory:3',
        'SetWallhavenSorting:0', 'SetWallhavenSorting:1', 'SetWallhavenSorting:2', 'SetWallhavenSorting:3', 'SetWallhavenSorting:4', 'SetWallhavenSorting:5',
        'SetColorFilter:none',
        'ToggleKonachanEnabled'
    )
    foreach ($act in $requiredInPop) {
        $h = Get-HitRect $snap $act
        if ($h.x -lt ($px - 1.0) -or $h.y -lt ($py - 1.0) -or ($h.x + $h.w) -gt ($px + $pw + 1.0) -or ($h.y + $h.h) -gt ($py + $ph + 1.0)) {
            throw "[$label] Popover control '$act' spilled outside popover ($px,$py,${pw}x${ph}): ($($h.x),$($h.y),$($h.w),$($h.h))"
        }
    }
    # Verify NO duplicated 3-way CONTENT: purity row inside popover (SFW / SKETCHY / NSFW)!
    $dupPurityInPop = @($snap.hits | Where-Object { $_.action -match '^SetContentPurity:' -and [double]$_.y -lt $bladeTop })
    if ($dupPurityInPop.Count -gt 0) {
        throw "[$label] Duplicated SetContentPurity hit leaked inside FILTERS popover: $($dupPurityInPop[0].action)"
    }
    $nsfwOnlyHits = @($snap.hits | Where-Object { $_.action -match '^SetNsfwOnly:' })
    if ($snap.purity -eq 'nsfw') {
        if ($nsfwOnlyHits.Count -ne 2) {
            throw "[$label] Expected FEED: ALL | ONLY NSFW (2 SetNsfwOnly hits) inside popover when purity=nsfw, got $($nsfwOnlyHits.Count)"
        }
    } else {
        if ($nsfwOnlyHits.Count -ne 0) {
            throw "[$label] Expected ZERO SetNsfwOnly hits inside popover when purity=$($snap.purity), got $($nsfwOnlyHits.Count)"
        }
    }
    return $popBlock
}

function Get-FilterBladeToggleHit($snap) {
    $bladeTop = [double]$snap.viewport_h - 65.0
    $matches = @($snap.hits | Where-Object { $_.action -eq 'ToggleFilters' -and [double]$_.y -ge $bladeTop })
    if ($matches.Count -eq 0) {
        throw "Bottom Filter Blade ToggleFilters hit not found"
    }
    return $matches[$matches.Count - 1]
}

function Get-PopoverCloseHit($snap) {
    $bladeTop = [double]$snap.viewport_h - 65.0
    $matches = @($snap.hits | Where-Object { $_.action -eq 'ToggleFilters' -and [double]$_.y -lt $bladeTop })
    if ($matches.Count -eq 0) {
        throw "Popover header [x] ToggleFilters hit not found"
    }
    return $matches[$matches.Count - 1]
}

function Get-PurityHitInBand($snap, [int]$code, [bool]$inPopover) {
    $bladeTop = [double]$snap.viewport_h - 65.0
    $matches = @($snap.hits | Where-Object {
        $_.action -eq "SetContentPurity:$code" -and (
            ($inPopover -and [double]$_.y -lt $bladeTop) -or
            ((-not $inPopover) -and [double]$_.y -ge $bladeTop)
        )
    })
    if ($matches.Count -eq 0) {
        throw "SetContentPurity:$code hit not found (inPopover=$inPopover)"
    }
    return $matches[$matches.Count - 1]
}

function Click-Rect($snap, $rect) {
    $cx = [double]$rect.x + ([double]$rect.w * 0.5)
    $cy = [double]$rect.y + ([double]$rect.h * 0.5)
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, $cx, $cy, [double]$snap.ui_scale)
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

    # 3. Run selected suite ('blade' or 'library').
    if ($Suite -eq 'blade') {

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

    } elseif ($Suite -eq 'library') {

    # L1. Resize to 1280x800 and verify ALL 7 source tabs + empty/prompt states.
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Resize to 1280x800" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    Assert-LibraryLayout $snap "lib-all-1280"
    Start-Sleep -Milliseconds 300
    [void](Save-Shot "lib_01_all_1280.png")

    $tabChecks = @(
        @{ code = 1; name = 'curated'; shot = 'lib_02_gallery_1280.png'; minItems = 1 },
        @{ code = 2; name = 'wallhaven'; shot = 'lib_03_wallhaven_1280.png'; minItems = 0 },
        @{ code = 3; name = 'space'; shot = 'lib_04_webb_eso_1280.png'; minItems = 0 },
        @{ code = 5; name = 'konachan'; shot = 'lib_05_anime_1280.png'; minItems = 0 },
        @{ code = 6; name = 'alphacoders'; shot = 'lib_06_alpha_prompt_1280.png'; minItems = 0 },
        @{ code = 7; name = 'shaders'; shot = 'lib_07_shaders_1280.png'; minItems = 10 },
        @{ code = 0; name = 'all'; shot = ''; minItems = 10 }
    )
    foreach ($tc in $tabChecks) {
        [void](Click-Action $snap "SetFilter:$($tc.code)")
        $wantFilter = $tc.name
        $snap = Wait-InspectCondition "Tab SetFilter:$($tc.code) -> $wantFilter" {
            param($s) $s.filter -eq $wantFilter
        } 5000
        if ($wantFilter -eq 'alphacoders') {
            # Without API key, ALPHA must display a clean actionable empty-state prompt (NOT an error toast and NOT force-covering it with the FILTERS popover).
            if ($snap.status_visible -and $snap.status_is_error) {
                throw "ALPHA tab without key triggered error toast: '$($snap.status)'"
            }
            if ($snap.filters_open) {
                throw "ALPHA tab without key force-opened FILTERS popover covering the empty-state prompt!"
            }
            [void](Get-HitRect $snap 'FocusAlphaCodersKey')
        }
        if ($tc.minItems -gt 0 -and ([int]$snap.filtered_count) -lt $tc.minItems) {
            throw "Tab '$wantFilter' expected >= $($tc.minItems) cards, got $($snap.filtered_count)"
        }
        Assert-LibraryLayout $snap "lib-tab-$wantFilter-1280"
        if (-not [string]::IsNullOrEmpty($tc.shot)) {
            Start-Sleep -Milliseconds 350
            [void](Save-Shot $tc.shot)
        }
    }
    Record-Pass "All 7 Source Tabs verified at 1280x800 (ALL/GALLERY/WALLHAVEN/WEBB-ESO/ANIME/ALPHA/SHADERS)"

    # Verify compact-ish 1120x720 across key tabs (ALL, WALLHAVEN with topic strip, ALPHA, SHADERS).
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1120, 720, $false)
    $snap = Wait-InspectCondition "Resize to 1120x720" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1120.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 720.0) -le 6.0)
    } 4000
    foreach ($tc2 in @(
        @{ code = 0; name = 'all' },
        @{ code = 2; name = 'wallhaven' },
        @{ code = 6; name = 'alphacoders' },
        @{ code = 7; name = 'shaders' }
    )) {
        [void](Click-Action $snap "SetFilter:$($tc2.code)")
        $wantFilter = $tc2.name
        $snap = Wait-InspectCondition "1120x720 tab -> $wantFilter" { param($s) $s.filter -eq $wantFilter }
        Assert-LibraryLayout $snap "lib-tab-$wantFilter-1120"
        if ($wantFilter -eq 'wallhaven') {
            Start-Sleep -Milliseconds 250
            [void](Save-Shot "lib_08_wallhaven_1120.png")
        }
    }
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Restore 1280x800" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'SetFilter:0')
    $snap = Wait-InspectCondition "Return to ALL tab" { param($s) $s.filter -eq 'all' }
    Record-Pass "Library 1120x720 responsive layout verified across ALL/WALLHAVEN/ALPHA/SHADERS (0 clipping/overlap)"

    # L2. Search Bar: Ctrl+F, English queries, Enter, [X] clear button, Backspace, Russian Cyrillic query, gibberish empty state + reset, Esc.
    $allBaselineCount = [int]$snap.filtered_count
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'F')
    $snap = Wait-InspectCondition "Ctrl+F opens search bar" { param($s) $s.search_open }
    Assert-LibraryLayout $snap "lib-search-open"

    [RastraWin32Driver]::SendUnicodeText($guiHwnd, 'aurora')
    $snap = Wait-InspectCondition "Search 'aurora' filters results" {
        param($s) ($s.query -eq 'aurora') -and ([int]$s.filtered_count -gt 0) -and ([int]$s.filtered_count -lt $allBaselineCount)
    }
    $appliedBeforeEnter = $snap.applied_id
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x0D) # VK_RETURN
    Start-Sleep -Milliseconds 150
    $snap = Wait-InspectCondition "Enter submits search without closing or applying" {
        param($s) $s.search_open -and ($s.query -eq 'aurora') -and (-not $s.ipc_busy)
    }
    if ($snap.applied_id -ne $appliedBeforeEnter) {
        throw "BUG: Pressing Enter in Search applied a wallpaper!"
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "lib_09_search_aurora.png")

    # Click Search [X] clear button (SetFilter:254) -> clears query while preserving search focus.
    $auroraCount = [int]$snap.filtered_count
    [void](Click-Action $snap 'SetFilter:254')
    $snap = Wait-InspectCondition "Search [X] clears query and keeps search focused" {
        param($s) $s.search_open -and ($s.query -eq '') -and ([int]$s.filtered_count -gt $auroraCount) -and ([int]$s.filtered_count -ge 50)
    }

    # Type 'space', Backspace twice -> 'spa'.
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, 'space')
    $snap = Wait-InspectCondition "Type 'space'" { param($s) $s.query -eq 'space' }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x08) # VK_BACK
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x08) # VK_BACK
    $snap = Wait-InspectCondition "Backspace twice -> 'spa'" { param($s) $s.query -eq 'spa' }
    [void](Click-Action $snap 'SetFilter:254')
    $snap = Wait-InspectCondition "Clear 'spa' via [X]" { param($s) $s.query -eq '' -and $s.search_open }

    # Russian query: "архитектура" (pure ASCII codepoint construction for PS 5.1 safety).
    $ruQuery = -join [char[]]@(0x0430,0x0440,0x0445,0x0438,0x0442,0x0435,0x043A,0x0442,0x0443,0x0440,0x0430)
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, $ruQuery)
    $snap = Wait-InspectCondition "Russian Cyrillic search query filters catalog" {
        param($s) ($s.query -eq $ruQuery) -and ([int]$s.filtered_count -gt 0)
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "lib_10_search_ru.png")

    # Gibberish query -> empty search state with actionable CLEAR SEARCH CTA.
    [void](Click-Action $snap 'SetFilter:254')
    $snap = Wait-InspectCondition "Clear RU query via [X]" { param($s) $s.query -eq '' -and $s.search_open }
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, 'zzznomatch999')
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x0D) # flush debounce immediately
    $snap = Wait-InspectCondition "Gibberish query -> 0 matches and settled NO MATCHING WALLPAPERS" {
        param($s) ($s.query -eq 'zzznomatch999') -and ([int]$s.filtered_count -eq 0) -and (-not $s.wallhaven_searching)
    } 10000
    $emptyClearHits = @($snap.hits | Where-Object { $_.action -eq 'SetFilter:254' -and [double]$_.y -lt ([double]$snap.viewport_h * 0.65) })
    if ($emptyClearHits.Count -eq 0) {
        throw "Empty search state missing centered CLEAR SEARCH CTA (SetFilter:254)"
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "lib_11_search_empty.png")

    # Click centered CLEAR SEARCH CTA on empty search state -> restores full grid AND preserves search focus, then Esc closes cleanly.
    $ctaHit = $emptyClearHits[$emptyClearHits.Count - 1]
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, ([double]$ctaHit.x + [double]$ctaHit.w * 0.5), ([double]$ctaHit.y + [double]$ctaHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "CLEAR SEARCH CTA clears gibberish query, restores cards, keeps search focused" {
        param($s) ($s.query -eq '') -and ([int]$s.filtered_count -gt 0) -and $s.search_open
    }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Esc closes search bar cleanly" { param($s) -not $s.search_open }
    Record-Pass "Search Bar verified (Ctrl+F, EN 'aurora', Enter isolation, [X] clear, Backspace, RU Cyrillic, gibberish empty state + reset, Esc)"

    # L3. Topic Chips / Quick Filters on WALLHAVEN tab: toggle multiple chips + click active chip to toggle OFF.
    [void](Click-Action $snap 'SetFilter:2')
    $snap = Wait-InspectCondition "Switch to WALLHAVEN for topic chips" { param($s) $s.filter -eq 'wallhaven' }
    Assert-LibraryLayout $snap "lib-wallhaven-topics-init"
    [void](Click-Action $snap 'SetWallhavenTopic:2') # SPACE
    $snap = Wait-InspectCondition "Topic chip SPACE active" { param($s) $s.wallhaven_topic -eq 'SPACE' }
    Assert-LibraryLayout $snap "lib-topic-space"
    Start-Sleep -Milliseconds 250
    [void](Save-Shot "lib_12_topic_space.png")

    [void](Click-Action $snap 'SetWallhavenTopic:3') # CYBERPUNK
    $snap = Wait-InspectCondition "Topic chip CYBERPUNK active" { param($s) $s.wallhaven_topic -eq 'CYBERPUNK' }
    # Click already-active CYBERPUNK chip again -> toggles OFF back to ALL!
    [void](Click-Action $snap 'SetWallhavenTopic:3')
    $snap = Wait-InspectCondition "Clicking active topic chip toggles OFF -> ALL" { param($s) $s.wallhaven_topic -eq 'ALL' }

    # Also verify FILTERS popover opens cleanly and closes cleanly via Esc.
    [void](Click-Action $snap 'ToggleFilters')
    $snap = Wait-InspectCondition "FILTERS popover opens" { param($s) $s.filters_open }
    Assert-LibraryLayout $snap "lib-filters-popover"
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "lib_13_filters_popover.png")
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Esc closes FILTERS popover" { param($s) -not $s.filters_open }
    Record-Pass "Wallhaven Topic Chips (SPACE, CYBERPUNK, toggle-off -> ALL) and FILTERS popover verified"

    # L4. Card Hover Overlay ([ > APPLY | FX ]), Calm Apply, and FX -> Studio across GALLERY & SHADERS.
    # Gallery hover + calm apply:
    [void](Click-Action $snap 'SetFilter:1')
    $snap = Wait-InspectCondition "Switch to GALLERY for hover & apply" { param($s) $s.filter -eq 'curated' -and [int]$s.filtered_count -gt 0 }
    Start-Sleep -Milliseconds 250
    $galCard = Find-SafeCardHit $snap
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, $galCard.cx, $galCard.cy, [double]$snap.ui_scale)
    $targetGalId = $galCard.asset_id
    $snap = Wait-InspectCondition "Hover GALLERY card reveals APPLY | FX" {
        param($s) $s.hovered_asset_id -eq $targetGalId
    }
    $galOverlay = Assert-CardHoverOverlay $snap $targetGalId "hover-gallery"
    # Move specifically over APPLY half to verify crisp sub-button hover feedback before screenshot.
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$galOverlay.apply.x + [double]$galOverlay.apply.w * 0.5), ([double]$galOverlay.apply.y + [double]$galOverlay.apply.h * 0.5), [double]$snap.ui_scale)
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "lib_14_card_hover_gallery.png")

    # Click APPLY on GALLERY card -> calm apply, no error toast, applied_id updates.
    [void](Click-Action $snap "ApplyAsset:$targetGalId")
    $snap = Wait-InspectCondition "Calm apply on GALLERY card completes" {
        param($s) (-not $s.ipc_busy) -and (-not $s.applied_dirty) -and ($s.applied_id -eq $targetGalId)
    } 12000
    if ($snap.status_visible -and $snap.status_is_error) {
        throw "Calm apply on GALLERY card produced error toast: '$($snap.status)'"
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "lib_15_card_applied_gallery.png")

    # Shaders hover + FX -> Studio transition:
    [void](Click-Action $snap 'SetFilter:7')
    $snap = Wait-InspectCondition "Switch to SHADERS for hover & FX -> Studio" { param($s) $s.filter -eq 'shaders' -and [int]$s.filtered_count -ge 10 }
    Start-Sleep -Milliseconds 250
    $shdCard = Find-SafeCardHit $snap $targetGalId
    $targetShdId = $shdCard.asset_id
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, $shdCard.cx, $shdCard.cy, [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover SHADER card reveals APPLY | FX" {
        param($s) $s.hovered_asset_id -eq $targetShdId
    }
    $shdOverlay = Assert-CardHoverOverlay $snap $targetShdId "hover-shaders"
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$shdOverlay.fx.x + [double]$shdOverlay.fx.w * 0.5), ([double]$shdOverlay.fx.y + [double]$shdOverlay.fx.h * 0.5), [double]$snap.ui_scale)
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "lib_16_card_hover_shaders.png")

    [void](Click-Action $snap "OpenAssetStudio:$targetShdId")
    $snap = Wait-InspectCondition "Click FX -> transitions to STUDIO with exact shader" {
        param($s) ($s.view -eq 'studio') -and ($s.selected_id -eq $targetShdId)
    } 6000
    Start-Sleep -Milliseconds 300
    [void](Save-Shot "lib_17_fx_to_studio.png")

    [void](Click-Action $snap 'TabLibrary')
    $snap = Wait-InspectCondition "Return to LIBRARY after FX -> Studio" { param($s) $s.view -eq 'library' }
    Record-Pass "Card Hover Overlay ([ > APPLY | FX ]), Calm Apply (GALLERY), and FX -> Studio (SHADERS) verified"

    # L5. Scroll & Virtualized Grid Pagination (mouse wheel down/up, clamping, hover alignment after scroll).
    [void](Click-Action $snap 'SetFilter:7')
    $snap = Wait-InspectCondition "SHADERS tab for scroll test" { param($s) $s.filter -eq 'shaders' -and [double]$s.max_scroll_y -gt 200.0 }
    $midX = [double]$snap.viewport_w * 0.5
    $midY = [double]$snap.viewport_h * 0.5
    for ($step = 0; $step -lt 5; $step++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $midX, $midY, [double]$snap.ui_scale, -240)
    }
    $snap = Wait-InspectCondition "Mouse wheel scroll down moves scroll_y > 0" {
        param($s) ([double]$s.scroll_y -gt 40.0) -and ([double]$s.scroll_y -le ([double]$s.max_scroll_y + 0.5))
    }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "lib_18_scrolled_mid.png")

    # Verify hover target stays pixel-aligned after scroll.
    $scrolledCard = Find-SafeCardHit $snap
    $scrolledId = $scrolledCard.asset_id
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, $scrolledCard.cx, $scrolledCard.cy, [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Post-scroll hover aligns with card under cursor" {
        param($s) $s.hovered_asset_id -eq $scrolledId
    }
    [void](Assert-CardHoverOverlay $snap $scrolledId "hover-after-scroll")

    # Scroll far down -> must clamp cleanly at max_scroll_y (never overscroll into void).
    $stepsDown = [Math]::Max(32, [int][Math]::Ceiling(([double]$snap.max_scroll_y / 240.0) + 6))
    for ($step = 0; $step -lt $stepsDown; $step++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $midX, $midY, [double]$snap.ui_scale, -1200)
    }
    $snap = Wait-InspectCondition "Scroll bottom clamps at max_scroll_y" {
        param($s) ([double]$s.scroll_y -ge ([double]$s.max_scroll_y - 2.0)) -and ([double]$s.scroll_y -le ([double]$s.max_scroll_y + 0.5))
    }
    if (@($snap.hits | Where-Object { $_.action -match '^SelectAsset:' }).Count -eq 0) {
        throw "BUG: Scrolled to bottom into empty void — zero visible cards!"
    }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "lib_19_scrolled_bottom.png")

    # Scroll all the way back up -> clamps cleanly at 0.0 (never negative).
    $stepsUp = $stepsDown + 4
    for ($step = 0; $step -lt $stepsUp; $step++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $midX, $midY, [double]$snap.ui_scale, 1200)
    }
    $snap = Wait-InspectCondition "Scroll top clamps at 0.0" {
        param($s) ([double]$s.scroll_y -ge -0.01) -and ([double]$s.scroll_y -le 0.5)
    }
    Record-Pass "Mouse-wheel virtualized grid scroll, clamping (0..max_scroll_y), bottom row visibility, and post-scroll hover alignment verified"

    # L6. [ + IMPORT ] button hit rect & hover state (do NOT click modal OS dialog in unattended automation).
    $impHit = Get-HitRect $snap 'ToggleImport'
    if ($impHit.w -lt 48.0 -or $impHit.h -lt 32.0) {
        throw "ToggleImport hit rect unexpectedly small: $($impHit.w)x$($impHit.h)"
    }
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$impHit.x + [double]$impHit.w * 0.5), ([double]$impHit.y + [double]$impHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "ToggleImport hover state active" {
        param($s) $s.hovered_hit -eq 'ToggleImport'
    }
    Start-Sleep -Milliseconds 150
    [void](Save-Shot "lib_20_import_hover.png")
    Record-Pass "[ + IMPORT ] hit target ($($impHit.w)x$($impHit.h)) & hover feedback verified without blocking OS modal"

    } elseif ($Suite -eq 'filters') {

    $testWhKey = 'test_wh_key_1234567890'
    $testAcKey = 'test_ac_key_9876543210'
    $cfgPath = Join-Path $testAppData 'Rastra\config.json'

    # F1. Resize to 1280x800 and verify Global Purity Pill (SFW -> SKETCHY -> NSFW -> SFW) + Wallhaven 18+ hint + instant downgrade purge.
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Resize to 1280x800 for filters suite" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    Assert-LibraryLayout $snap "flt-init-1280"
    if ($snap.purity -ne 'sfw') {
        throw "Expected safe-by-default purity='sfw', got '$($snap.purity)'"
    }

    # Click Filter Blade purity pill: SFW -> SKETCHY.
    Click-Rect $snap (Get-PurityHitInBand $snap 1 $false)
    $snap = Wait-InspectCondition "Blade Purity pill -> SKETCHY" {
        param($s) ($s.purity -eq 'sketchy') -and $s.status_visible -and (-not $s.status_is_error)
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "flt_01_purity_sketchy.png")

    # Click Filter Blade purity pill: SKETCHY -> NSFW (keyless -> must show actionable Wallhaven 18+ hint + ADD KEY CTA).
    Click-Rect $snap (Get-PurityHitInBand $snap 2 $false)
    $snap = Wait-InspectCondition "Blade Purity pill -> NSFW + keyless hint" {
        param($s) ($s.purity -eq 'nsfw') -and $s.status_visible -and (-not $s.status_is_error)
    }
    $hintHit = Get-HitRect $snap 'FocusWallhavenKey'
    if ($hintHit.w -lt 120.0 -or $hintHit.h -lt 18.0) {
        throw "Keyless NSFW Wallhaven hint rect unexpectedly small: $($hintHit.w)x$($hintHit.h)"
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "flt_02_purity_nsfw_hint.png")

    # Clicking [ ADD KEY ] on the floating NSFW hint opens FILTERS popover and focuses WH KEY cleanly!
    Click-Rect $snap $hintHit
    $snap = Wait-InspectCondition "Floating ADD KEY hint opens FILTERS and focuses WH KEY" {
        param($s) $s.filters_open -and $s.wh_key_editing
    }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B) # Esc 1 -> cancels WH key edit, keeps popover open
    $snap = Wait-InspectCondition "First Esc cancels WH key edit while keeping popover open" {
        param($s) $s.filters_open -and (-not $s.wh_key_editing)
    }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B) # Esc 2 -> closes popover
    $snap = Wait-InspectCondition "Second Esc closes FILTERS popover" {
        param($s) -not $s.filters_open
    }

    # Click Filter Blade purity pill: NSFW -> SFW (instant downgrade purge!).
    Click-Rect $snap (Get-PurityHitInBand $snap 0 $false)
    $snap = Wait-InspectCondition "Blade Purity pill downgrade NSFW -> SFW purges non-SFW items" {
        param($s) ($s.purity -eq 'sfw') -and ([int]$s.non_sfw_items_count -eq 0) -and $s.status_visible -and (-not $s.status_is_error)
    }
    if (@($snap.hits | Where-Object { $_.action -eq 'FocusWallhavenKey' }).Count -gt 0) {
        throw "Keyless NSFW hint lingered after downgrading back to SFW!"
    }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "flt_03_purity_sfw.png")
    Record-Pass "Global Purity Pill (SFW -> SKETCHY -> NSFW + ADD KEY hint -> SFW instant purge) verified"

    # F2. Open/Close FILTERS Popover (1280x800 & 1120x720), Dismissal (Esc / [x] / FILTERS toggle / outside click), and Click-Through Blocking.
    Click-Rect $snap (Get-FilterBladeToggleHit $snap)
    $snap = Wait-InspectCondition "Open FILTERS popover at 1280x800" { param($s) $s.filters_open }
    $popRect = Assert-FiltersPopoverLayout $snap "flt-pop-1280"
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "flt_04_popover_twilight_1280.png")

    # Click-through isolation: hover & click empty header title area INSIDE popover (Block at z=17).
    $selBeforeBlock = $snap.selected_id
    $appBeforeBlock = $snap.applied_id
    $insideEmptyX = [double]$popRect.x + 36.0
    $insideEmptyY = [double]$popRect.y + 16.0
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, $insideEmptyX, $insideEmptyY, [double]$snap.ui_scale)
    Start-Sleep -Milliseconds 100
    $snap = Read-InspectJson
    if ($null -ne $snap.hovered_asset_id) {
        throw "BUG: Hovering inside FILTERS popover leaked hover to underlying Library card ($($snap.hovered_asset_id))!"
    }
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, $insideEmptyX, $insideEmptyY, [double]$snap.ui_scale)
    Start-Sleep -Milliseconds 180
    $snap = Read-InspectJson
    if (-not $snap.filters_open) {
        throw "BUG: Clicking empty space INSIDE FILTERS popover closed the popover!"
    }
    if ($snap.selected_id -ne $selBeforeBlock -or $snap.applied_id -ne $appBeforeBlock -or $snap.view -ne 'library') {
        throw "BUG: Click inside FILTERS popover bled through to underlying Library card!"
    }

    # Close via popover header [x] button.
    Click-Rect $snap (Get-PopoverCloseHit $snap)
    $snap = Wait-InspectCondition "Popover header [x] closes FILTERS" { param($s) -not $s.filters_open }

    # Re-open then close by clicking bottom Filter Blade FILTERS toggle button again.
    Click-Rect $snap (Get-FilterBladeToggleHit $snap)
    $snap = Wait-InspectCondition "Re-open FILTERS popover" { param($s) $s.filters_open }
    Click-Rect $snap (Get-FilterBladeToggleHit $snap)
    $snap = Wait-InspectCondition "Clicking Filter Blade FILTERS button toggles closed" { param($s) -not $s.filters_open }

    # Re-open then close via Esc.
    Click-Rect $snap (Get-FilterBladeToggleHit $snap)
    $snap = Wait-InspectCondition "Re-open FILTERS for Esc close" { param($s) $s.filters_open }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Esc closes FILTERS popover" { param($s) -not $s.filters_open }

    # Re-open then click OUTSIDE popover (over Library grid to the left of popover) -> must close popover WITHOUT triggering card!
    Click-Rect $snap (Get-FilterBladeToggleHit $snap)
    $snap = Wait-InspectCondition "Re-open FILTERS for outside-click dismissal" { param($s) $s.filters_open }
    $popRect2 = Assert-FiltersPopoverLayout $snap "flt-pop-outside-check"
    $selBeforeOut = $snap.selected_id
    $appBeforeOut = $snap.applied_id
    $outsideX = [Math]::Max(24.0, [double]$popRect2.x * 0.5)
    $outsideY = [double]$popRect2.y + ([double]$popRect2.h * 0.5)
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, $outsideX, $outsideY, [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Outside click closes FILTERS popover cleanly" { param($s) -not $s.filters_open }
    if ($snap.applied_id -ne $appBeforeOut -or $snap.view -ne 'library' -or $snap.selected_id -ne $selBeforeOut) {
        throw "BUG: Outside click dismissing FILTERS popover accidentally triggered an underlying Library card!"
    }

    # Verify crisp placement at 1120x720 on WALLHAVEN tab (with Topic Strip active!).
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1120, 720, $false)
    $snap = Wait-InspectCondition "Resize to 1120x720" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1120.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 720.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'SetFilter:2')
    $snap = Wait-InspectCondition "Switch to WALLHAVEN at 1120x720" { param($s) $s.filter -eq 'wallhaven' }
    Click-Rect $snap (Get-FilterBladeToggleHit $snap)
    $snap = Wait-InspectCondition "Open FILTERS at 1120x720 over WALLHAVEN + Topic Strip" { param($s) $s.filters_open }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-wallhaven-1120")
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "flt_05_popover_wallhaven_1120.png")

    # Restore 1280x800 and return to ALL tab with popover open.
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Restore 1280x800" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'SetFilter:0')
    $snap = Wait-InspectCondition "Return to ALL tab with popover open" { param($s) $s.filter -eq 'all' -and $s.filters_open }
    Record-Pass "FILTERS popover placement (1280x800 & 1120x720), click-through blocking, and all 4 close paths ([x]/toggle/Esc/outside) verified"

    # F3. Click EVERY filter chip inside FILTERS popover + FEED: ALL | ONLY NSFW (ONLY in NSFW) + live effect + RESET.
    $baselineCount = [int]$snap.filtered_count

    # Verify ZERO SetContentPurity or SetNsfwOnly inside popover for SFW & SKETCHY; then switch to NSFW via bottom-right pill!
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-sfw-decluttered")
    Click-Rect $snap (Get-PurityHitInBand $snap 1 $false)
    $snap = Wait-InspectCondition "Blade Purity pill -> SKETCHY with popover open" { param($s) ($s.purity -eq 'sketchy') -and (-not [bool]$s.nsfw_only) }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-sketchy-decluttered")
    Click-Rect $snap (Get-PurityHitInBand $snap 2 $false)
    $snap = Wait-InspectCondition "Blade Purity pill -> NSFW reveals FEED: ALL | ONLY NSFW inside popover" {
        param($s) ($s.purity -eq 'nsfw') -and (-not [bool]$s.nsfw_only) -and (@($s.hits | Where-Object { $_.action -eq 'SetNsfwOnly:true' }).Count -eq 1)
    }
    [void](Get-HitRect $snap 'FocusWallhavenKey')
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-nsfw-hint-1280")
    [void](Click-Action $snap 'SetNsfwOnly:true')
    $snap = Wait-InspectCondition "FEED -> ONLY NSFW enables nsfw_only=true" {
        param($s) [bool]$s.nsfw_only -and ([int]$s.active_popover_filter_count -ge 1)
    }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "flt_06_popover_nsfw_hint.png")
    [void](Click-Action $snap 'SetNsfwOnly:false')
    $snap = Wait-InspectCondition "FEED -> ALL resets nsfw_only=false" {
        param($s) (-not [bool]$s.nsfw_only) -and ($s.purity -eq 'nsfw')
    }
    [void](Click-Action $snap 'SetNsfwOnly:true')
    $snap = Wait-InspectCondition "Re-enable ONLY NSFW before step-down auto-reset check" { param($s) [bool]$s.nsfw_only }
    Click-Rect $snap (Get-PurityHitInBand $snap 0 $false)
    $snap = Wait-InspectCondition "Blade Purity pill downgrade NSFW -> SFW auto-resets nsfw_only=false and purges non-SFW" {
        param($s) ($s.purity -eq 'sfw') -and (-not [bool]$s.nsfw_only) -and ([int]$s.non_sfw_items_count -eq 0)
    }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-sfw-after-stepdown")

    # RES row: 1080P+ -> 2K+ -> 4K+ -> ANY.
    foreach ($rc in @(
        @{ code = 1; name = '1080p' },
        @{ code = 2; name = '2k' },
        @{ code = 3; name = '4k' },
        @{ code = 0; name = 'any' }
    )) {
        [void](Click-Action $snap "SetResolutionFilter:$($rc.code)")
        $want = $rc.name
        $snap = Wait-InspectCondition "RES -> $want" { param($s) $s.res_filter -eq $want }
        if ($want -eq '4k' -and [int]$snap.filtered_count -ge $baselineCount) {
            throw "RES 4K+ filter did not narrow Library results (4k=$($snap.filtered_count), baseline=$baselineCount)"
        }
    }

    # ASPECT row: 16:9 -> 16:10 -> 21:9 -> ANY.
    foreach ($ac in @(
        @{ code = 1; name = '16x9' },
        @{ code = 2; name = '16x10' },
        @{ code = 3; name = '21x9' },
        @{ code = 0; name = 'any' }
    )) {
        [void](Click-Action $snap "SetAspectFilter:$($ac.code)")
        $want = $ac.name
        $snap = Wait-InspectCondition "ASPECT -> $want" { param($s) $s.aspect_filter -eq $want }
        if ($want -eq '21x9' -and [int]$snap.filtered_count -ge $baselineCount) {
            throw "ASPECT 21:9 filter did not narrow Library results (21x9=$($snap.filtered_count), baseline=$baselineCount)"
        }
    }

    # WH CAT row: GEN -> ANIME -> PPL -> ALL.
    foreach ($cc in @(
        @{ code = 1; name = 'general' },
        @{ code = 2; name = 'anime' },
        @{ code = 3; name = 'people' },
        @{ code = 0; name = 'all' }
    )) {
        [void](Click-Action $snap "SetWallhavenCategory:$($cc.code)")
        $want = $cc.name
        $snap = Wait-InspectCondition "WH CAT -> $want" { param($s) $s.wallhaven_category -eq $want }
    }

    # SORT row: HOT/NEW/FAV/RND/REL (RANGE disabled) -> TOP (RANGE enabled).
    foreach ($sc in @(
        @{ code = 1; name = 'hot' },
        @{ code = 2; name = 'new' },
        @{ code = 3; name = 'fav' },
        @{ code = 4; name = 'rnd' },
        @{ code = 5; name = 'rel' }
    )) {
        [void](Click-Action $snap "SetWallhavenSorting:$($sc.code)")
        $want = $sc.name
        $snap = Wait-InspectCondition "SORT -> $want" { param($s) $s.wallhaven_sorting -eq $want }
        if (@($snap.hits | Where-Object { $_.action -match '^SetWallhavenTopRange:' }).Count -ne 0) {
            throw "RANGE hits should be disabled when SORT=$want"
        }
    }
    [void](Click-Action $snap 'SetWallhavenSorting:0')
    $snap = Wait-InspectCondition "SORT -> top re-enables RANGE" { param($s) $s.wallhaven_sorting -eq 'top' }

    # RANGE row: 1D -> 1W -> 6M -> 1Y -> 1M.
    foreach ($rg in @(
        @{ code = 0; name = '1d' },
        @{ code = 1; name = '1w' },
        @{ code = 3; name = '6m' },
        @{ code = 4; name = '1y' },
        @{ code = 2; name = '1m' }
    )) {
        [void](Click-Action $snap "SetWallhavenTopRange:$($rg.code)")
        $want = $rg.name
        $snap = Wait-InspectCondition "RANGE -> $want" { param($s) $s.wallhaven_top_range -eq $want }
    }

    # COLOR row: click swatch -> active -> click same swatch toggles OFF -> click another -> click ANY clears.
    [void](Click-Action $snap 'SetColorFilter:cc3333')
    $snap = Wait-InspectCondition "COLOR -> cc3333" { param($s) $s.color_filter -eq 'cc3333' }
    [void](Click-Action $snap 'SetColorFilter:cc3333')
    $snap = Wait-InspectCondition "COLOR cc3333 toggle-off -> null" { param($s) $null -eq $s.color_filter }
    [void](Click-Action $snap 'SetColorFilter:0066cc')
    $snap = Wait-InspectCondition "COLOR -> 0066cc" { param($s) $s.color_filter -eq '0066cc' }
    [void](Click-Action $snap 'SetColorFilter:none')
    $snap = Wait-InspectCondition "COLOR ANY -> null" { param($s) $null -eq $s.color_filter }

    # ANIME Konachan toggle ON -> OFF.
    [void](Click-Action $snap 'ToggleKonachanEnabled')
    $snap = Wait-InspectCondition "ANIME Konachan toggle ON" { param($s) [bool]$s.konachan_enabled }
    [void](Click-Action $snap 'ToggleKonachanEnabled')
    $snap = Wait-InspectCondition "ANIME Konachan toggle OFF" { param($s) -not [bool]$s.konachan_enabled }

    # Multi-filter + RESET clears every filter and downgrades SKETCHY -> SFW cleanly.
    [void](Click-Action $snap 'SetResolutionFilter:3')
    [void](Click-Action $snap 'SetAspectFilter:1')
    [void](Click-Action $snap 'SetWallhavenSorting:1')
    Click-Rect $snap (Get-PurityHitInBand $snap 1 $false)
    $snap = Wait-InspectCondition "Multi-filter state active before RESET" {
        param($s) ($s.res_filter -eq '4k') -and ($s.aspect_filter -eq '16x9') -and ($s.wallhaven_sorting -eq 'hot') -and ($s.purity -eq 'sketchy') -and ([int]$s.active_popover_filter_count -ge 3)
    }
    $narrowedCount = [int]$snap.filtered_count
    [void](Click-Action $snap 'ResetFilters')
    $snap = Wait-InspectCondition "RESET clears all filters and restores SFW" {
        param($s) ($s.res_filter -eq 'any') -and ($s.aspect_filter -eq 'any') -and ($s.wallhaven_sorting -eq 'top') -and ($s.purity -eq 'sfw') -and ([int]$s.active_popover_filter_count -eq 0) -and ([int]$s.non_sfw_items_count -eq 0) -and ([int]$s.filtered_count -gt $narrowedCount) -and ([int]$s.filtered_count -ge 50)
    }
    Record-Pass "Every FILTERS popover control (FEED ONLY NSFW/RES/ASPECT/WH CAT/SORT/RANGE/COLOR/ANIME/RESET) verified live"

    # F4. API Key Inputs (Wallhaven & AlphaCoders): Type, Backspace, Draft vs Esc-Cancel, Ctrl+V Paste, SAVE/Enter Commit, Persistence, CLR, & Zero Secret Leak.
    # --- Wallhaven API key ---
    [void](Click-Action $snap 'ToggleWallhavenKeyEdit')
    $snap = Wait-InspectCondition "WH KEY input focused" { param($s) $s.wh_key_editing -and (-not $s.has_wallhaven_key) }
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, 'ab')
    $snap = Wait-InspectCondition "WH KEY draft accepts typing" { param($s) $s.wh_key_draft_nonempty -and (-not $s.has_wallhaven_key) }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x08) # Backspace
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x08) # Backspace
    $snap = Wait-InspectCondition "WH KEY Backspace empties draft" { param($s) (-not $s.wh_key_draft_nonempty) -and (-not $s.has_wallhaven_key) }
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, $testWhKey)
    $snap = Wait-InspectCondition "WH KEY typed dummy key stays uncommitted draft" { param($s) $s.wh_key_draft_nonempty -and (-not $s.has_wallhaven_key) }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "flt_07_wh_key_draft_masked.png")

    # Esc cancels draft without committing or closing popover.
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Esc cancels WH KEY draft and keeps popover open" {
        param($s) (-not $s.wh_key_editing) -and (-not $s.has_wallhaven_key) -and (-not $s.wh_key_draft_nonempty) -and $s.filters_open
    }
    if ((Test-Path -LiteralPath $cfgPath) -and ([System.IO.File]::ReadAllText($cfgPath).Contains($testWhKey))) {
        throw "SECURITY BUG: Uncommitted WH KEY leaked to config.json after Esc cancel!"
    }

    # Re-focus, paste via Win32 clipboard + Ctrl+V, clear clipboard, click [ SAVE ] button.
    [void](Click-Action $snap 'ToggleWallhavenKeyEdit')
    $snap = Wait-InspectCondition "Re-focus WH KEY for Ctrl+V paste" { param($s) $s.wh_key_editing }
    [RastraWin32Driver]::SetClipboardText($testWhKey)
    try {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'V')
        $snap = Wait-InspectCondition "Ctrl+V pasted WH KEY into draft" { param($s) $s.wh_key_draft_nonempty -and (-not $s.has_wallhaven_key) }
    } finally {
        try { [RastraWin32Driver]::SetClipboardText('') } catch { Write-Warning "Clipboard cleanup warning: $($_.Exception.Message)" }
    }
    # Click [ SAVE ] button (while editing, input box is FocusWallhavenKey and SAVE button is ToggleWallhavenKeyEdit).
    [void](Click-Action $snap 'ToggleWallhavenKeyEdit')
    $snap = Wait-InspectCondition "SAVE commits WH KEY cleanly" {
        param($s) (-not $s.wh_key_editing) -and $s.has_wallhaven_key -and (-not $s.wh_key_draft_nonempty) -and $s.status_visible -and (-not $s.status_is_error)
    }
    if ($snap.status.Contains($testWhKey)) {
        throw "SECURITY BUG: Raw WH API key leaked in status toast!"
    }
    $rawInspect1 = [System.IO.File]::ReadAllText($inspectFile)
    if ($rawInspect1.Contains($testWhKey)) {
        throw "SECURITY BUG: Raw WH API key leaked in RASTRA_UI_TEST_INSPECT_FILE!"
    }
    if (-not (Test-Path -LiteralPath $cfgPath) -or -not ([System.IO.File]::ReadAllText($cfgPath).Contains($testWhKey))) {
        throw "WH API key was not persisted to isolated temp config.json ($cfgPath)"
    }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "flt_08_wh_key_saved_masked.png")

    # Clear WH KEY via [ CLR ] -> removes from state and temp config.json.
    [void](Click-Action $snap 'ClearWallhavenKey')
    $snap = Wait-InspectCondition "CLR removes WH KEY" {
        param($s) (-not $s.has_wallhaven_key) -and (-not $s.wh_key_editing) -and $s.status_visible -and (-not $s.status_is_error)
    }
    if ([System.IO.File]::ReadAllText($cfgPath).Contains($testWhKey)) {
        throw "WH API key remained in temp config.json after CLR!"
    }

    # --- AlphaCoders API key ---
    [void](Click-Action $snap 'ToggleAlphaCodersKeyEdit')
    $snap = Wait-InspectCondition "AC KEY input focused" { param($s) $s.ac_key_editing -and (-not $s.has_alphacoders_key) }
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, $testAcKey)
    $snap = Wait-InspectCondition "AC KEY typed dummy key stays uncommitted draft" { param($s) $s.ac_key_draft_nonempty -and (-not $s.has_alphacoders_key) }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x08) # Backspace
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B) # Esc cancel
    $snap = Wait-InspectCondition "Esc cancels AC KEY draft and keeps popover open" {
        param($s) (-not $s.ac_key_editing) -and (-not $s.has_alphacoders_key) -and (-not $s.ac_key_draft_nonempty) -and $s.filters_open
    }

    # Re-focus, paste via Ctrl+V, commit via Enter, verify persistence + redaction, then CLR.
    [void](Click-Action $snap 'ToggleAlphaCodersKeyEdit')
    $snap = Wait-InspectCondition "Re-focus AC KEY for Ctrl+V paste" { param($s) $s.ac_key_editing }
    [RastraWin32Driver]::SetClipboardText($testAcKey)
    try {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $true, [uint16][char]'V')
        $snap = Wait-InspectCondition "Ctrl+V pasted AC KEY into draft" { param($s) $s.ac_key_draft_nonempty -and (-not $s.has_alphacoders_key) }
    } finally {
        try { [RastraWin32Driver]::SetClipboardText('') } catch { Write-Warning "Clipboard cleanup warning: $($_.Exception.Message)" }
    }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x0D) # Enter commits
    $snap = Wait-InspectCondition "Enter commits AC KEY cleanly" {
        param($s) (-not $s.ac_key_editing) -and $s.has_alphacoders_key -and (-not $s.ac_key_draft_nonempty)
    }
    if ($snap.status.Contains($testAcKey)) {
        throw "SECURITY BUG: Raw AC API key leaked in status toast!"
    }
    $rawInspect2 = [System.IO.File]::ReadAllText($inspectFile)
    if ($rawInspect2.Contains($testAcKey)) {
        throw "SECURITY BUG: Raw AC API key leaked in RASTRA_UI_TEST_INSPECT_FILE!"
    }
    if (-not ([System.IO.File]::ReadAllText($cfgPath).Contains($testAcKey))) {
        throw "AC API key was not persisted to isolated temp config.json ($cfgPath)"
    }
    [void](Click-Action $snap 'ClearAlphaCodersKey')
    $snap = Wait-InspectCondition "CLR removes AC KEY" {
        param($s) (-not $s.has_alphacoders_key) -and (-not $s.ac_key_editing)
    }
    if ([System.IO.File]::ReadAllText($cfgPath).Contains($testAcKey)) {
        throw "AC API key remained in temp config.json after CLR!"
    }

    # Verify ZERO raw secrets in GUI or daemon stdout/stderr logs!
    foreach ($logName in @('gui.out.log', 'gui.err.log', 'daemon.out.log', 'daemon.err.log')) {
        $lp = Join-Path $tempRoot $logName
        if (Test-Path -LiteralPath $lp) {
            $fsLog = [System.IO.File]::Open($lp, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, ([System.IO.FileShare]::ReadWrite -bor [System.IO.FileShare]::Delete))
            try {
                $srLog = New-Object System.IO.StreamReader($fsLog, [System.Text.Encoding]::UTF8)
                $logBody = $srLog.ReadToEnd()
            } finally {
                $fsLog.Dispose()
            }
            if ($logBody.Contains($testWhKey) -or $logBody.Contains($testAcKey)) {
                throw "SECURITY BUG: Raw API key leaked into $logName!"
            }
        }
    }
    Record-Pass "API Key inputs (WH & AC: Type, Backspace, Esc cancel, Ctrl+V paste, SAVE/Enter commit, config persist, CLR, zero leaks in inspect/toast/logs) verified"

    # F5. All 5 themes contrast & readability screenshots (TWILIGHT SLATE already captured in flt_04, plus MORNING MIST, LIMESTONE BRAUN, BLUEPRINT FOG, CELADON SAGE).
    [void](Click-Action $snap 'ThemeSwatch:1')
    $snap = Wait-InspectCondition "Switch to MORNING MIST with open FILTERS popover" {
        param($s) ($s.theme_id -eq 'morning_mist') -and $s.filters_open
    }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-morning-mist")
    Start-Sleep -Milliseconds 260
    [void](Save-Shot "flt_09_popover_morning_mist.png")

    [void](Click-Action $snap 'ThemeSwatch:2')
    $snap = Wait-InspectCondition "Switch to LIMESTONE BRAUN with open FILTERS popover" {
        param($s) ($s.theme_id -eq 'limestone_braun') -and $s.filters_open
    }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-limestone")
    Start-Sleep -Milliseconds 260
    [void](Save-Shot "flt_10_popover_limestone.png")

    [void](Click-Action $snap 'ThemeSwatch:3')
    $snap = Wait-InspectCondition "Switch to BLUEPRINT FOG with open FILTERS popover" {
        param($s) ($s.theme_id -eq 'blueprint_fog') -and $s.filters_open
    }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-blueprint")
    Start-Sleep -Milliseconds 260
    [void](Save-Shot "flt_11_popover_blueprint.png")

    [void](Click-Action $snap 'ThemeSwatch:4')
    $snap = Wait-InspectCondition "Switch to CELADON SAGE with open FILTERS popover" {
        param($s) ($s.theme_id -eq 'celadon_sage') -and $s.filters_open
    }
    [void](Assert-FiltersPopoverLayout $snap "flt-pop-celadon")
    Start-Sleep -Milliseconds 260
    [void](Save-Shot "flt_12_popover_celadon.png")

    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore TWILIGHT SLATE" { param($s) $s.theme_id -eq 'twilight_slate' }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Close FILTERS popover via Esc" { param($s) -not $s.filters_open }
    Record-Pass "FILTERS popover 5-theme contrast (TWILIGHT SLATE, MORNING MIST, LIMESTONE BRAUN, BLUEPRINT FOG, CELADON SAGE) verified"

    } elseif ($Suite -eq 'studio-saved') {

    function Get-StudioDrawerBlock($s) {
        $matches = @($s.hits | Where-Object {
            $_.action -eq 'Block' -and [Math]::Abs([double]$_.x - 24.0) -lt 1.5 -and [Math]::Abs([double]$_.y - 84.0) -lt 1.5
        })
        if ($matches.Count -eq 0) { return $null }
        return $matches[$matches.Count - 1]
    }

    function Get-FxSlabBlock($s) {
        $matches = @($s.hits | Where-Object {
            $_.action -eq 'Block' -and [double]$_.w -ge 310.0 -and [double]$_.h -ge 200.0 -and ([double]$_.x + [double]$_.w) -ge ([double]$s.viewport_w - 40.0)
        })
        if ($matches.Count -eq 0) {
            throw "FX Slab Block rect not found at view=$($s.view) vp=$($s.viewport_w)x$($s.viewport_h)"
        }
        return $matches[$matches.Count - 1]
    }

    function Assert-StudioLayout($s, [string]$label) {
        Assert-CommandBladeAndLayout $s $label
        $drw = Get-StudioDrawerBlock $s
        $fx = Get-FxSlabBlock $s
        if ($null -eq $drw) {
            throw "[$label] SAVED drawer Block rect missing"
        }
        if (Rects-Overlap $drw $fx) {
            throw "[$label] SAVED drawer overlaps FX slab: drw=($($drw.x),$($drw.y),$($drw.w)x$($drw.h)) fx=($($fx.x),$($fx.y),$($fx.w)x$($fx.h))"
        }
        if ($s.status_visible) {
            $toast = Get-HitRect $s 'DismissStatus'
            if (Rects-Overlap $drw $toast) {
                throw "[$label] Status toast overlaps SAVED drawer: drw=($($drw.x),$($drw.y),$($drw.w)x$($drw.h)) toast=($($toast.x),$($toast.y),$($toast.w)x$($toast.h))"
            }
            if (Rects-Overlap $fx $toast) {
                throw "[$label] Status toast overlaps FX slab: fx=($($fx.x),$($fx.y),$($fx.w)x$($fx.h)) toast=($($toast.x),$($toast.y),$($toast.w)x$($toast.h))"
            }
        }
        if ($s.split_enabled) {
            $badgeHits = @($s.hits | Where-Object { $_.action -eq 'DragSplitWipe' -and [Math]::Abs([double]$_.w - 152.0) -lt 1.5 -and [Math]::Abs([double]$_.h - 24.0) -lt 1.5 })
            if ($badgeHits.Count -eq 0) {
                throw "[$label] A/B split badge DragSplitWipe hit missing while split_enabled=true"
            }
            $badge = $badgeHits[$badgeHits.Count - 1]
            if (Rects-Overlap $drw $badge) {
                throw "[$label] A/B split badge overlaps SAVED drawer: drw=($($drw.x),$($drw.y),$($drw.w)x$($drw.h)) badge=($($badge.x),$($badge.y),$($badge.w)x$($badge.h))"
            }
            if ($s.status_visible) {
                $toast = Get-HitRect $s 'DismissStatus'
                if (Rects-Overlap $badge $toast) {
                    throw "[$label] A/B split badge overlaps status toast"
                }
            }
        }
    }

    # S1. Resize to 1280x800, enter STUDIO, verify Empty SAVED Drawer + Swiss Index mutual exclusion + open/close paths (toggle, [x], '[' shortcut, Esc priority).
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Resize to 1280x800 for studio-saved" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'TabStudio')
    $snap = Wait-InspectCondition "Enter STUDIO view" { param($s) $s.view -eq 'studio' }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss startup toast" { param($s) -not $s.status_visible }
    }
    Assert-StudioLayout $snap "stu-init-1280"
    if ($snap.studio_drawer_open) {
        throw "Expected SAVED drawer collapsed initially"
    }
    if (@($snap.hits | Where-Object { $_.action -match '^SelectItem:[0-4]$' }).Count -lt 3) {
        throw "Expected Swiss Index rows visible when SAVED drawer is collapsed"
    }

    # Open empty SAVED drawer via collapsed pill click.
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Open empty SAVED drawer" {
        param($s) $s.studio_drawer_open -and ([int]$s.saved_count -eq 0)
    }
    if (@($snap.hits | Where-Object { $_.action -match '^SelectItem:\d+$' }).Count -ne 0) {
        throw "BUG: Swiss Index remained clickable while SAVED drawer was expanded!"
    }
    Assert-StudioLayout $snap "stu-saved-empty-1280"
    Start-Sleep -Milliseconds 220
    [void](Save-Shot "stu_01_saved_empty_1280.png")

    # Close via header [x] button -> Swiss Index reappears.
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Close SAVED drawer via header [x]" { param($s) -not $s.studio_drawer_open }
    if (@($snap.hits | Where-Object { $_.action -match '^SelectItem:[0-4]$' }).Count -lt 3) {
        throw "Swiss Index did not reappear after closing SAVED drawer"
    }

    # Open via '[' shortcut, verify Esc priority (toast first, then drawer).
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, '[')
    $snap = Wait-InspectCondition "'[' opens SAVED drawer" { param($s) $s.studio_drawer_open }
    [void](Click-Action $snap 'ThemeSwatch:1')
    $snap = Wait-InspectCondition "ThemeSwatch:1 toast visible with drawer open" {
        param($s) ($s.theme_id -eq 'morning_mist') -and $s.studio_drawer_open -and $s.status_visible
    }
    Assert-StudioLayout $snap "stu-saved-empty-toast-light"
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "1st Esc dismisses toast while keeping SAVED drawer open" {
        param($s) (-not $s.status_visible) -and $s.studio_drawer_open
    }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "2nd Esc closes SAVED drawer" { param($s) -not $s.studio_drawer_open }
    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore Twilight Slate" { param($s) $s.theme_id -eq 'twilight_slate' }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss theme restore toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "SAVED drawer empty state, toggle/[x]/'[' shortcut, Esc priority (toast -> drawer), and Swiss Index mutual exclusion verified"

    # S2. Populated SAVED Drawer (14 local cached PNGs), wheel scroll, hover, click load onto Studio canvas, [>] quick-apply + toast non-overlap, and 1120x720 layout.
    $resolvedDir = Join-Path $testLocalAppData 'Rastra\catalog\resolved'
    [void][System.IO.Directory]::CreateDirectory($resolvedDir)
    $paletteSpecs = @(
        @{ name = 'alpine_ridge'; r = 56; g = 104; b = 162 },
        @{ name = 'vermilion_grid'; r = 198; g = 74; b = 52 },
        @{ name = 'celadon_mist'; r = 114; g = 152; b = 128 },
        @{ name = 'limestone_arch'; r = 208; g = 194; b = 172 },
        @{ name = 'cobalt_blueprint'; r = 38; g = 88; b = 174 },
        @{ name = 'obsidian_monolith'; r = 44; g = 48; b = 58 },
        @{ name = 'ochre_dunes'; r = 186; g = 132; b = 64 },
        @{ name = 'aurora_valley'; r = 48; g = 148; b = 138 },
        @{ name = 'concrete_studio'; r = 136; g = 140; b = 146 },
        @{ name = 'terrace_dawn'; r = 192; g = 118; b = 96 },
        @{ name = 'slate_horizon'; r = 68; g = 84; b = 104 },
        @{ name = 'brass_pavilion'; r = 156; g = 132; b = 58 },
        @{ name = 'nordic_fjord'; r = 52; g = 116; b = 142 },
        @{ name = 'bauhaus_atelier'; r = 168; g = 62; b = 68 }
    )
    $baseUtc = [DateTime]::UtcNow.AddMinutes(-20)
    for ($si = 0; $si -lt $paletteSpecs.Count; $si++) {
        $ps = $paletteSpecs[$si]
        $pngPath = Join-Path $resolvedDir ("{0}_{1:d2}.png" -f $ps.name, $si)
        [RastraWin32Driver]::WriteSolidPng($pngPath, 640, 360, $ps.r, $ps.g, $ps.b)
        [System.IO.File]::SetLastWriteTimeUtc($pngPath, $baseUtc.AddSeconds($si * 30))
    }

    # Clicking SAVED pill refreshes from disk and displays all 14 cached wallpapers newest-first.
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Populated SAVED drawer discovers all 14 PNGs" {
        param($s) $s.studio_drawer_open -and ([int]$s.saved_count -ge 14) -and ([double]$s.studio_drawer_max_scroll_y -gt 40.0)
    } 6000
    Assert-StudioLayout $snap "stu-saved-populated-1280"
    Start-Sleep -Milliseconds 300

    # Hover a saved row and verify hover feedback before capturing populated screenshot.
    $savedSelHits = @($snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })
    if ($savedSelHits.Count -lt 4) {
        throw "Expected >= 4 visible SelectSavedAsset rows, got $($savedSelHits.Count)"
    }
    $hoverRow = $savedSelHits[1]
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$hoverRow.x + [double]$hoverRow.w * 0.45), ([double]$hoverRow.y + [double]$hoverRow.h * 0.5), [double]$snap.ui_scale)
    $wantHoverAction = $hoverRow.action
    $snap = Wait-InspectCondition "Hover saved row registers hovered_hit" { param($s) $s.hovered_hit -eq $wantHoverAction }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "stu_02_saved_populated_1280.png")

    # Scroll SAVED drawer down & up via real mouse wheel.
    $drwRect = Get-StudioDrawerBlock $snap
    $drwMidX = [double]$drwRect.x + [double]$drwRect.w * 0.5
    $drwMidY = [double]$drwRect.y + [double]$drwRect.h * 0.5
    for ($ws = 0; $ws -lt 5; $ws++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $drwMidX, $drwMidY, [double]$snap.ui_scale, -240)
    }
    $snap = Wait-InspectCondition "SAVED drawer wheel scroll down" {
        param($s) ([double]$s.studio_drawer_scroll_y -gt 20.0) -and ([double]$s.studio_drawer_scroll_y -le ([double]$s.studio_drawer_max_scroll_y + 0.5))
    }
    for ($ws = 0; $ws -lt 10; $ws++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $drwMidX, $drwMidY, [double]$snap.ui_scale, 240)
    }
    $snap = Wait-InspectCondition "SAVED drawer wheel scroll clamps back to 0.0" {
        param($s) ([double]$s.studio_drawer_scroll_y -ge -0.01) -and ([double]$s.studio_drawer_scroll_y -le 0.5)
    }

    # Click saved item #2 to load onto Studio canvas.
    $pickSaved = @($snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })[1]
    $pickSavedId = $pickSaved.action.Substring('SelectSavedAsset:'.Length)
    Click-Rect $snap $pickSaved
    $snap = Wait-InspectCondition "Clicking saved item loads onto Studio canvas" {
        param($s) ($s.selected_id -eq $pickSavedId) -and (-not $s.selected_is_shader) -and ([int]$s.hero_image_id -gt 0)
    } 6000

    # Click quick-apply [>] on saved item #0 -> applies to daemon, toast visible with ZERO drawer overlap!
    $quickApp = @($snap.hits | Where-Object { $_.action -match '^ApplySavedAsset:[0-9a-f]{16}$' })[0]
    $quickAppId = $quickApp.action.Substring('ApplySavedAsset:'.Length)
    Click-Rect $snap $quickApp
    $snap = Wait-InspectCondition "Quick-apply [>] from SAVED drawer completes cleanly" {
        param($s) (-not $s.ipc_busy) -and ($s.applied_id -eq $quickAppId) -and $s.status_visible -and (-not $s.status_is_error)
    } 12000
    Assert-StudioLayout $snap "stu-saved-apply-toast-1280"
    Start-Sleep -Milliseconds 220
    [void](Save-Shot "stu_03_saved_apply_toast_1280.png")

    # Verify SAVED drawer + status toast + FX slab at compact 1120x720.
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1120, 720, $false)
    $snap = Wait-InspectCondition "Resize to 1120x720 with SAVED drawer open" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1120.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 720.0) -le 6.0)
    } 4000
    Assert-StudioLayout $snap "stu-saved-open-1120"
    Start-Sleep -Milliseconds 220
    [void](Save-Shot "stu_04_saved_1120.png")

    # Close SAVED drawer and restore 1280x800.
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Close SAVED drawer" { param($s) -not $s.studio_drawer_open }
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Restore 1280x800" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss quick-apply toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "Populated SAVED drawer (14 items, wheel scroll, hover, click load, [>] quick-apply, toast non-overlap at 1280x800 & 1120x720) verified"

    # S3. Swiss Index vertical rail: wheel scroll, hover, row click, Down/Up keyboard nav.
    $swissRows = @($snap.hits | Where-Object { $_.action -match '^SelectItem:\d+$' })
    if ($swissRows.Count -lt 5) {
        throw "Expected 5 visible Swiss Index rows, got $($swissRows.Count)"
    }
    $swissMidX = [double]$swissRows[2].x + [double]$swissRows[2].w * 0.5
    $swissMidY = [double]$swissRows[2].y + [double]$swissRows[2].h * 0.5
    for ($sw = 0; $sw -lt 4; $sw++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $swissMidX, $swissMidY, [double]$snap.ui_scale, -240)
    }
    $snap = Wait-InspectCondition "Swiss Index mouse wheel scrolls down" {
        param($s) ([double]$s.scroll_y -gt 20.0) -and ([double]$s.scroll_y -le ([double]$s.studio_max_scroll_y + 0.5))
    }
    for ($sw = 0; $sw -lt 8; $sw++) {
        [RastraWin32Driver]::SendMouseWheel($guiHwnd, $swissMidX, $swissMidY, [double]$snap.ui_scale, 240)
    }
    $snap = Wait-InspectCondition "Swiss Index mouse wheel scrolls back to 0" {
        param($s) ([double]$s.scroll_y -ge -0.01) -and ([double]$s.scroll_y -le 0.5)
    }
    $row2 = Get-HitRect $snap 'SelectItem:2'
    $selBeforeSwiss = $snap.selected_id
    Click-Rect $snap $row2
    $snap = Wait-InspectCondition "Click Swiss Index row 2 updates selection" { param($s) $s.selected_id -ne $selBeforeSwiss }
    $selAfterRow2 = $snap.selected_id
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x28) # VK_DOWN
    $snap = Wait-InspectCondition "Down arrow steps Swiss Index forward" { param($s) $s.selected_id -ne $selAfterRow2 }
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x26) # VK_UP
    $snap = Wait-InspectCondition "Up arrow steps Swiss Index back" { param($s) $s.selected_id -eq $selAfterRow2 }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "stu_05_swiss_index_1280.png")
    Record-Pass "Swiss Index vertical rail (wheel scroll/clamp, row click, Down/Up keyboard nav) verified"

    # S4. 50-Click Rapid FX Switching Stress Storm across ALL 9 categories (GRID/PRINT/GEO/GLASS/LIGHT/PAINT/GLITCH/WARP/LIVE) at 50-70ms cadence!
    # Re-select our crisp saved photo so FX rendering works on a real high-contrast image.
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Open SAVED drawer to pick photo for FX storm" { param($s) $s.studio_drawer_open }
    $stormPhoto = @($snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })[0]
    $stormPhotoId = $stormPhoto.action.Substring('SelectSavedAsset:'.Length)
    Click-Rect $snap $stormPhoto
    $snap = Wait-InspectCondition "Select saved photo for FX storm" { param($s) $s.selected_id -eq $stormPhotoId }
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Collapse SAVED drawer before FX storm" { param($s) -not $s.studio_drawer_open }

    [RastraWin32Driver]::EnsureFocused($guiHwnd, "50-click-fx-storm")
    $stormClicks = 0
    $lastClickedKind = ''
    $lastClickedCode = -1
    $swStorm = [System.Diagnostics.Stopwatch]::StartNew()
    $catSequence = @(0, 1, 2, 3, 4, 5, 6, 7, 8, 0, 1, 2, 3, 4, 5, 6, 7)
    $catIdx = 0
    while ($stormClicks -lt 50) {
        $catCode = $catSequence[$catIdx % $catSequence.Count]
        $catIdx++
        $catHit = Get-HitRect $snap "SetFxCategory:$catCode"
        [RastraWin32Driver]::FastClickClientLogical(
            $guiHwnd,
            ([double]$catHit.x + [double]$catHit.w * 0.5),
            ([double]$catHit.y + [double]$catHit.h * 0.5),
            [double]$snap.ui_scale,
            18,
            24
        )
        $catLabels = @('GRID','PRINT','GEO','GLASS','LIGHT','PAINT','GLITCH','WARP','LIVE','ALL')
        $wantCat = $catLabels[$catCode]
        $snap = Wait-InspectCondition "FX storm category -> $wantCat" { param($s) $s.fx_category -eq $wantCat } 3000
        $fxHits = if ($catCode -eq 8) {
            @($snap.hits | Where-Object { $_.action -match '^SelectLiveFx:\d+$' })
        } else {
            @($snap.hits | Where-Object { $_.action -match '^SelectStudioFx:\d+$' -and $_.action -ne 'SelectStudioFx:0' })
        }
        $picksThisCat = [Math]::Min(3, [Math]::Min($fxHits.Count, 50 - $stormClicks))
        for ($pi = 0; $pi -lt $picksThisCat; $pi++) {
            $fh = $fxHits[($stormClicks + $pi) % $fxHits.Count]
            [RastraWin32Driver]::FastClickClientLogical(
                $guiHwnd,
                ([double]$fh.x + [double]$fh.w * 0.5),
                ([double]$fh.y + [double]$fh.h * 0.5),
                [double]$snap.ui_scale,
                16,
                40
            )
            $stormClicks++
            if ($fh.action.StartsWith('SelectLiveFx:')) {
                $lastClickedKind = 'live'
                $lastClickedCode = [int]$fh.action.Substring('SelectLiveFx:'.Length)
            } else {
                $lastClickedKind = 'studio'
                $lastClickedCode = [int]$fh.action.Substring('SelectStudioFx:'.Length)
            }
        }
        $curSnap = Read-InspectJson
        if ($null -ne $curSnap) { $snap = $curSnap }
    }
    $swStorm.Stop()

    # Verify 1-click latest-wins: final FX matches click #50, settles (preview_pending=false), zero freeze/crash/toast spam!
    $snap = Wait-InspectCondition "50-click FX storm settles on click #50 (${lastClickedKind}:$lastClickedCode)" {
        param($s)
        if ($s.preview_pending) { return $false }
        if ($lastClickedKind -eq 'studio') {
            return ([int]$s.selected_fx_id -eq $lastClickedCode) -and ($null -eq $s.live_fx)
        } else {
            return ($null -ne $s.live_fx)
        }
    } 10000
    $presAfterStorm = [long]$snap.present_id
    if ($snap.status_visible -and $snap.status_is_error) {
        throw "BUG: 50-click rapid FX storm produced an error toast: '$($snap.status)'"
    }
    # Confirm UI did not freeze and latest-wins sticks across 250ms settle window (no stale worker overwriting click #50).
    Start-Sleep -Milliseconds 250
    $snapCheck = Read-InspectJson
    if ($lastClickedKind -eq 'studio' -and [int]$snapCheck.selected_fx_id -ne $lastClickedCode) {
        throw "BUG: Stale FX overwrote click #50! expected=$lastClickedCode got=$($snapCheck.selected_fx_id)"
    }
    $snap = $snapCheck
    [void](Save-Shot "stu_06_after_50click_storm.png")

    # Verify FX switching ALSO compiles & settles cleanly while desktop daemon is paused (Bug 9 regression check)!
    [void](Click-Action $snap 'TogglePause')
    $snap = Wait-InspectCondition "Pause daemon for paused-FX test" { param($s) [bool]$s.daemon_paused }
    [void](Click-Action $snap 'SetFxCategory:1') # PRINT
    $snap = Wait-InspectCondition "PRINT category while paused" { param($s) $s.fx_category -eq 'PRINT' }
    [void](Click-Action $snap 'SelectStudioFx:16') # HALFTONE
    $snap = Wait-InspectCondition "HALFTONE compiles & settles while daemon paused" {
        param($s) ([int]$s.selected_fx_id -eq 16) -and (-not $s.preview_pending)
    } 8000
    [void](Click-Action $snap 'TogglePause')
    $snap = Wait-InspectCondition "Resume daemon after paused-FX test" { param($s) -not [bool]$s.daemon_paused }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Clear pause toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "50-Click Rapid FX Switching Storm ($stormClicks clicks in $($swStorm.ElapsedMilliseconds)ms across 9 categories, latest-wins=${lastClickedKind}:$lastClickedCode, 0 freeze/toast spam, + paused-daemon compile verified)"

    # S5. A/B Split-Wipe: Toggle ON, drag 0.12 -> 0.50 magnetic detent -> 0.88, drag OUTSIDE window + release (zero stuck drag), toggle OFF.
    [void](Click-Action $snap 'ToggleSplit')
    $snap = Wait-InspectCondition "A/B Split toggle ON" {
        param($s) $s.split_enabled -and ([Math]::Abs([double]$s.split_pos - 0.50) -le 0.01)
    }
    Assert-StudioLayout $snap "stu-split-init"

    $vw = [double]$snap.viewport_w
    $vh = [double]$snap.viewport_h
    $dragY = $vh * 0.42
    # Drag left to ~0.12 -> verify non-overlap with SAVED pill!
    [RastraWin32Driver]::DragClientLogical($guiHwnd, $vw * 0.50, $dragY, $vw * 0.12, $dragY, [double]$snap.ui_scale, 12, $false)
    $snap = Wait-InspectCondition "A/B Split drag left to ~0.12" {
        param($s) ($s.active_drag -eq 'none') -and ([double]$s.split_pos -ge 0.07) -and ([double]$s.split_pos -le 0.18)
    }
    Assert-StudioLayout $snap "stu-split-left-012"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "stu_07_split_left.png")

    # Drag back toward center (0.492 -> inside 0.025 magnetic detent radius!) -> MUST snap to EXACT 0.500!
    [RastraWin32Driver]::DragClientLogical($guiHwnd, $vw * [double]$snap.split_pos, $dragY, $vw * 0.492, $dragY, [double]$snap.ui_scale, 14, $false)
    $snap = Wait-InspectCondition "A/B Split magnetic center detent snaps to 0.500" {
        param($s) ($s.active_drag -eq 'none') -and ([Math]::Abs([double]$s.split_pos - 0.50) -le 0.002) -and ([Math]::Abs([double]$s.split_visual_pos - 0.50) -le 0.002)
    }
    Assert-StudioLayout $snap "stu-split-detent-050"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "stu_08_split_center_detent.png")

    # Drag right to ~0.88.
    [RastraWin32Driver]::DragClientLogical($guiHwnd, $vw * 0.50, $dragY, $vw * 0.88, $dragY, [double]$snap.ui_scale, 14, $false)
    $snap = Wait-InspectCondition "A/B Split drag right to ~0.88" {
        param($s) ($s.active_drag -eq 'none') -and ([double]$s.split_pos -ge 0.82) -and ([double]$s.split_pos -le 0.94)
    }

    # Drag OUTSIDE window bounds (past top-right outside client area) and release mouse-up -> ZERO stuck drag!
    [RastraWin32Driver]::DragClientLogical($guiHwnd, $vw * [double]$snap.split_pos, $dragY, $vw + 65.0, -45.0, [double]$snap.ui_scale, 12, $true)
    $snap = Wait-InspectCondition "A/B Split mouse-up outside window clears active_drag" {
        param($s) $s.active_drag -eq 'none'
    }
    $posAfterOutsideRelease = [double]$snap.split_pos
    # Move cursor back across canvas without pressing button -> split_pos MUST NOT move!
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, $vw * 0.35, $dragY, [double]$snap.ui_scale)
    Start-Sleep -Milliseconds 120
    $snap = Read-InspectJson
    if ([Math]::Abs([double]$snap.split_pos - $posAfterOutsideRelease) -gt 0.005 -or $snap.active_drag -ne 'none') {
        throw "BUG: Split drag stuck after outside-window mouse-up! before=$posAfterOutsideRelease now=$($snap.split_pos) drag=$($snap.active_drag)"
    }

    # Toggle A/B Split OFF cleanly.
    [void](Click-Action $snap 'ToggleSplit')
    $snap = Wait-InspectCondition "A/B Split toggle OFF" {
        param($s) (-not $s.split_enabled) -and (@($s.hits | Where-Object { $_.action -eq 'DragSplitWipe' }).Count -eq 0)
    }
    Record-Pass "A/B Split-Wipe (toggle ON, drag 0.12/0.50/0.88, exact 0.500 magnetic detent, zero SAVED overlap, outside-window release, toggle OFF) verified"

    # S6. [ RESET ] button: modify FX mode + sliders + palette + grain + split, then click [ RESET ] -> 1-click full CLEAN reset!
    [void](Click-Action $snap 'SetFxCategory:1') # PRINT
    $snap = Wait-InspectCondition "PRINT tab for RESET test" { param($s) $s.fx_category -eq 'PRINT' }
    [void](Click-Action $snap 'SelectStudioFx:17') # BAYER DITHER (has SCALE, LEVELS, GRAIN, PALETTE, BAYER)
    $snap = Wait-InspectCondition "Select BAYER DITHER" { param($s) [int]$s.selected_fx_id -eq 17 }
    [void](Click-Action $snap 'SetFxPalette:2') # GB
    $snap = Wait-InspectCondition "Set palette GB" { param($s) $s.fx_palette -eq 'GB' }
    $scaleHit = Get-HitRect $snap 'DragScale'
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, ([double]$scaleHit.x + [double]$scaleHit.w * 0.85), ([double]$scaleHit.y + [double]$scaleHit.h * 0.5), [double]$snap.ui_scale)
    $grainHit = Get-HitRect $snap 'DragGrain'
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, ([double]$grainHit.x + [double]$grainHit.w * 0.65), ([double]$grainHit.y + [double]$grainHit.h * 0.5), [double]$snap.ui_scale)
    [void](Click-Action $snap 'ToggleSplit')
    $snap = Wait-InspectCondition "Modified FX state ready before RESET" {
        param($s) $s.fx_is_modified -and $s.split_enabled -and $s.post_grain -and ([double]$s.fx_grain -gt 5.0) -and ([double]$s.fx_scale -gt 1.2) -and ($s.fx_palette -eq 'GB')
    }
    [RastraWin32Driver]::DragClientLogical($guiHwnd, $vw * [double]$snap.split_pos, $dragY, $vw * 0.78, $dragY, [double]$snap.ui_scale, 8, $false)
    $snap = Wait-InspectCondition "Split dragged to ~0.78 before RESET" { param($s) [double]$s.split_pos -gt 0.70 }

    [void](Click-Action $snap 'SetFxMode:255') # [ RESET ]
    $snap = Wait-InspectCondition "[ RESET ] restores every Studio FX param to CLEAR defaults" {
        param($s)
        ($s.selected_fx -eq 'CLEAR') -and
        ($s.fx_mode -eq 'CLEAN') -and
        ($null -eq $s.live_fx) -and
        ($s.fx_palette -eq 'ORIG') -and
        ([Math]::Abs([double]$s.fx_scale - 0.75) -le 0.01) -and
        ([Math]::Abs([double]$s.fx_density - 64.0) -le 0.5) -and
        ([Math]::Abs([double]$s.fx_speed - 1.0) -le 0.01) -and
        ([double]$s.fx_grain -le 0.01) -and
        (-not $s.post_grain) -and
        (-not $s.post_crt) -and
        (-not $s.post_chroma) -and
        (-not $s.split_enabled) -and
        ([Math]::Abs([double]$s.split_pos - 0.50) -le 0.005) -and
        (-not $s.depth_ai_enabled) -and
        (-not $s.fx_is_active) -and
        (-not $s.fx_is_modified) -and
        $s.status_visible -and (-not $s.status_is_error)
    } 5000
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "stu_09_after_reset.png")
    [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
    $snap = Wait-InspectCondition "Dismiss reset toast" { param($s) -not $s.status_visible }
    Record-Pass "[ RESET ] button reset FX mode, sliders, grain, palette, split_enabled, split_pos (0.50), and depth_ai to CLEAN in 1 click"

    # S7. Depth AI Control UX: LIVE tab -> verify honest feedback (NotInstalled -> GET 50 MB -> Downloading/Ready/Error, or Ready toggle on photo + PHOTOS ONLY on shader).
    [void](Click-Action $snap 'SetFxCategory:8') # LIVE
    $snap = Wait-InspectCondition "Switch to LIVE category for Depth AI check" { param($s) $s.fx_category -eq 'LIVE' }
    [void](Click-Action $snap 'SelectLiveFx:25') # LIVING PHOTO
    $snap = Wait-InspectCondition "Select LIVING PHOTO" { param($s) $s.live_fx -eq 'LIVING' }
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "stu_10_depth_ai_live.png")

    if ($snap.depth_model_state -eq 'not_installed' -or $snap.depth_model_state -eq 'error') {
        $depthHit = Get-HitRect $snap 'InstallDepthModel'
        Click-Rect $snap $depthHit
        $snap = Wait-InspectCondition "Depth AI GET (50 MB) produces immediate honest feedback" {
            param($s) ($s.depth_model_state -like 'downloading:*') -or ($s.depth_model_state -eq 'ready') -or ($s.depth_model_state -eq 'error' -and $s.status_visible)
        } 8000
        if ($snap.depth_model_state -like 'downloading:*') {
            # Clicking again while downloading must show honest "ALREADY IN PROGRESS" toast (zero silent no-op).
            $dlHit = Get-HitRect $snap 'InstallDepthModel'
            Click-Rect $snap $dlHit
            $snap = Wait-InspectCondition "Clicking Depth AI during download shows honest status" {
                param($s) $s.status_visible -and (-not [string]::IsNullOrWhiteSpace($s.status))
            } 3000
        }
    } elseif ($snap.depth_model_state -eq 'ready') {
        [void](Click-Action $snap 'ToggleDepthAi')
        $snap = Wait-InspectCondition "Depth AI toggles ON on photo" { param($s) $s.depth_ai_enabled -and $s.status_visible }
        [void](Click-Action $snap 'ToggleDepthAi')
        $snap = Wait-InspectCondition "Depth AI toggles OFF on photo" { param($s) (-not $s.depth_ai_enabled) -and $s.status_visible }
    }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss Depth AI toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "Depth AI control verified (state=$($snap.depth_model_state), honest status feedback, zero silent no-op)"

    # S8. All 5 Themes Visual Craft Pass in Studio with SAVED drawer open + active FX + A/B split!
    [void](Click-Action $snap 'SetFxCategory:0') # GRID
    $snap = Wait-InspectCondition "GRID tab for 5-theme pass" { param($s) $s.fx_category -eq 'GRID' }
    [void](Click-Action $snap 'SelectStudioFx:1') # ASCII MATRIX
    $snap = Wait-InspectCondition "ASCII MATRIX active" { param($s) ([int]$s.selected_fx_id -eq 1) -and (-not $s.preview_pending) } 6000
    [void](Click-Action $snap 'ToggleSplit')
    $snap = Wait-InspectCondition "Split ON for 5-theme pass" { param($s) $s.split_enabled }
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "SAVED drawer open for 5-theme pass" { param($s) $s.studio_drawer_open }

    $studioThemes = @(
        @{ idx = 0; id = 'twilight_slate'; shot = 'stu_11_theme_twilight.png' },
        @{ idx = 1; id = 'morning_mist'; shot = 'stu_12_theme_morning_mist.png' },
        @{ idx = 2; id = 'limestone_braun'; shot = 'stu_13_theme_limestone.png' },
        @{ idx = 3; id = 'blueprint_fog'; shot = 'stu_14_theme_blueprint.png' },
        @{ idx = 4; id = 'celadon_sage'; shot = 'stu_15_theme_celadon.png' }
    )
    foreach ($st in $studioThemes) {
        [void](Click-Action $snap "ThemeSwatch:$($st.idx)")
        $wantTid = $st.id
        $snap = Wait-InspectCondition "Studio theme -> $wantTid" { param($s) $s.theme_id -eq $wantTid }
        Assert-StudioLayout $snap "stu-theme-$wantTid"
        Start-Sleep -Milliseconds 260
        [void](Save-Shot $st.shot)
    }
    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore Twilight Slate" { param($s) $s.theme_id -eq 'twilight_slate' }
    Record-Pass "Studio 5-theme readability (TWILIGHT SLATE, MORNING MIST, LIMESTONE BRAUN, BLUEPRINT FOG, CELADON SAGE) with SAVED drawer + FX + A/B split verified"

    } elseif ($Suite -eq 'studio-fx') {

    function Get-StudioDrawerBlockFx($s) {
        $matches = @($s.hits | Where-Object {
            $_.action -eq 'Block' -and [Math]::Abs([double]$_.x - 24.0) -lt 1.5 -and [Math]::Abs([double]$_.y - 84.0) -lt 1.5
        })
        if ($matches.Count -eq 0) { return $null }
        return $matches[$matches.Count - 1]
    }

    function Get-FxSlabBlockFx($s) {
        $matches = @($s.hits | Where-Object {
            $_.action -eq 'Block' -and [double]$_.w -ge 310.0 -and [double]$_.h -ge 200.0 -and ([double]$_.x + [double]$_.w) -ge ([double]$s.viewport_w - 40.0)
        })
        if ($matches.Count -eq 0) {
            throw "FX Slab Block rect not found at view=$($s.view) vp=$($s.viewport_w)x$($s.viewport_h)"
        }
        return $matches[$matches.Count - 1]
    }

    function Assert-FxSlabLayout($s, [string]$label) {
        Assert-CommandBladeAndLayout $s $label
        $fx = Get-FxSlabBlockFx $s
        $drw = Get-StudioDrawerBlockFx $s
        if ($null -ne $drw -and (Rects-Overlap $drw $fx)) {
            throw "[$label] FX Slab overlaps SAVED drawer"
        }
        if ([double]$fx.y -lt 70.0) {
            throw "[$label] FX Slab collided with Command Blade: fx.y=$($fx.y)"
        }
        if (([double]$fx.x + [double]$fx.w) -gt ([double]$s.viewport_w + 1.0) -or ([double]$fx.y + [double]$fx.h) -gt ([double]$s.viewport_h + 1.0)) {
            throw "[$label] FX Slab overflows viewport $($s.viewport_w)x$($s.viewport_h): ($($fx.x),$($fx.y),$($fx.w)x$($fx.h))"
        }
        # Verify zero residual removed bottom CRT/CHROMA/GRAIN toggle clutter.
        $legacyPostHits = @($s.hits | Where-Object { $_.action -in @('TogglePostCrt','TogglePostChroma','TogglePostGrain','DragCrt','DragChroma') })
        if ($legacyPostHits.Count -gt 0) {
            throw "[$label] Removed legacy post-FX toggle/slider leaked into hits: $($legacyPostHits[0].action)"
        }
        # Verify Swiss Index never overlaps FX Slab when drawer is collapsed.
        if (-not $s.studio_drawer_open) {
            foreach ($idxHit in @($s.hits | Where-Object { $_.action -match '^SelectItem:\d+$' })) {
                if (Rects-Overlap $idxHit $fx) {
                    throw "[$label] Swiss Index row $($idxHit.action) overlaps FX Slab"
                }
            }
        }
        # Verify all 10 FX category tabs sit cleanly inside FX Slab with zero mutual overlap.
        $catHits = @($s.hits | Where-Object { $_.action -match '^SetFxCategory:[0-9]$' })
        if ($catHits.Count -ne 10) {
            throw "[$label] Expected 10 SetFxCategory tabs, got $($catHits.Count)"
        }
        for ($i = 0; $i -lt $catHits.Count; $i++) {
            for ($j = $i + 1; $j -lt $catHits.Count; $j++) {
                if (Rects-Overlap $catHits[$i] $catHits[$j]) {
                    throw "[$label] Overlapping FX category tabs $($catHits[$i].action) and $($catHits[$j].action)"
                }
            }
        }
        # Verify contextual palette segments (when present) do not overlap each other and stay inside FX Slab.
        $palHits = @($s.hits | Where-Object { $_.action -match '^SetFxPalette:[0-4]$' })
        if ($palHits.Count -gt 0) {
            if ($palHits.Count -ne 5) {
                throw "[$label] Expected 5 palette segments when visible, got $($palHits.Count)"
            }
            for ($i = 0; $i -lt $palHits.Count; $i++) {
                if ([double]$palHits[$i].w -lt 55.0) {
                    throw "[$label] Palette segment $($palHits[$i].action) too narrow ($($palHits[$i].w)pt)"
                }
                for ($j = $i + 1; $j -lt $palHits.Count; $j++) {
                    if (Rects-Overlap $palHits[$i] $palHits[$j]) {
                        throw "[$label] Palette segments $($palHits[$i].action) and $($palHits[$j].action) overlap"
                    }
                }
            }
        }
        if ($s.status_visible) {
            $toast = Get-HitRect $s 'DismissStatus'
            if (Rects-Overlap $fx $toast) {
                throw "[$label] Status toast overlaps FX Slab"
            }
        }
    }

    # FX1. Seed a crisp local high-contrast PNG into isolated resolved cache, enter STUDIO at 1280x800, and select it.
    $resolvedDir = Join-Path $testLocalAppData 'Rastra\catalog\resolved'
    [void][System.IO.Directory]::CreateDirectory($resolvedDir)
    $studioPhotoPath = Join-Path $resolvedDir 'bauhaus_atelier_fx_01.png'
    [RastraWin32Driver]::WriteSolidPng($studioPhotoPath, 1280, 720, 184, 88, 62)

    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Resize to 1280x800 for studio-fx" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'TabStudio')
    $snap = Wait-InspectCondition "Enter STUDIO view" { param($s) $s.view -eq 'studio' }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss startup toast" { param($s) -not $s.status_visible }
    }

    # Load seeded local photo via SAVED drawer so FX slab exercises static-photo slider visibility (zero no-op SPEED!).
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Open SAVED drawer with seeded photo" {
        param($s) $s.studio_drawer_open -and ([int]$s.saved_count -ge 1)
    } 5000
    $seedRow = @($snap.hits | Where-Object { $_.action -match '^SelectSavedAsset:[0-9a-f]{16}$' })[0]
    $seedAssetId = $seedRow.action.Substring('SelectSavedAsset:'.Length)
    Click-Rect $snap $seedRow
    $snap = Wait-InspectCondition "Select seeded photo onto Studio canvas" {
        param($s) ($s.selected_id -eq $seedAssetId) -and (-not $s.selected_is_shader) -and ([int]$s.hero_image_id -gt 0)
    } 6000
    [void](Click-Action $snap 'ToggleStudioDrawer')
    $snap = Wait-InspectCondition "Collapse SAVED drawer" { param($s) -not $s.studio_drawer_open }
    Assert-FxSlabLayout $snap "fx-init-1280"
    Record-Pass "Studio FX Slab baseline geometry at 1280x800 with seeded photo (zero clutter, 10 category tabs)"

    # FX2. Walk ALL 10 categories (GRID, PRINT, GEO, GLASS, LIGHT, PAINT, GLITCH, WARP, LIVE, ALL), verify 1-click cold ASCII, CLEAR on every page, chip scroll & sample chips + param_labels 1:1.
    # --- GRID (0): CLEAR (zero no-op sliders), 1-click COLD ASCII (NO 2nd click!), LEGO (modular), scroll -> LED GRID (row 4) ---
    [void](Click-Action $snap 'SetFxCategory:0')
    $snap = Wait-InspectCondition "Category GRID" { param($s) $s.fx_category -eq 'GRID' }
    [void](Click-Action $snap 'SelectStudioFx:0') # CLEAR
    $snap = Wait-InspectCondition "CLEAR selected with zero no-op sliders" {
        param($s)
        ([int]$s.selected_fx_id -eq 0) -and ($s.selected_fx -eq 'CLEAR') -and (-not $s.fx_is_active) -and
        (@($s.hits | Where-Object { $_.action -in @('DragScale','DragDensity','DragSpeed','ToggleSplit') }).Count -eq 0) -and
        (@($s.hits | Where-Object { $_.action -eq 'DragGrain' }).Count -eq 1)
    }
    Start-Sleep -Milliseconds 160
    $cleanPngPath = Save-Shot "fx_00a_clean_before_ascii.png"
    # Fix 1 regression check: click COLD ASCII ONCE from Clean image wallpaper and verify preview settles AND renders ASCII pixels WITHOUT a 2nd click!
    [void](Click-Action $snap 'SelectStudioFx:1') # ASCII (cold 1st click!)
    $snap = Wait-InspectCondition "1-click cold ASCII transitions preview_pending -> false automatically" {
        param($s) ([int]$s.selected_fx_id -eq 1) -and $s.fx_is_active -and (-not $s.preview_pending)
    } 8000
    Start-Sleep -Milliseconds 220
    $asciiPngPath = Save-Shot "fx_00b_ascii_1click.png"
    # Compare left canvas area pixels (x=80..520, y=140..560) between clean & 1-click ASCII: MUST differ significantly!
    $bmpA = New-Object System.Drawing.Bitmap($cleanPngPath)
    $bmpB = New-Object System.Drawing.Bitmap($asciiPngPath)
    try {
        $diffSum = 0.0
        $diffSamples = 0
        $xMax = [Math]::Min([Math]::Min($bmpA.Width, $bmpB.Width) - 1, 700)
        $yMax = [Math]::Min([Math]::Min($bmpA.Height, $bmpB.Height) - 1, 700)
        for ($py = 180; $py -lt $yMax; $py += 12) {
            for ($px = 120; $px -lt $xMax; $px += 12) {
                $ca = $bmpA.GetPixel($px, $py)
                $cb = $bmpB.GetPixel($px, $py)
                $diffSum += ([Math]::Abs([int]$ca.R - [int]$cb.R) + [Math]::Abs([int]$ca.G - [int]$cb.G) + [Math]::Abs([int]$ca.B - [int]$cb.B)) / 765.0
                $diffSamples++
            }
        }
        $asciiMae = if ($diffSamples -gt 0) { $diffSum / $diffSamples } else { 0.0 }
        if ($asciiMae -lt 0.025) {
            throw "REGRESSION (Fix 1): 1-click cold ASCII did not render onto canvas without a 2nd click (canvas MAE=$([Math]::Round($asciiMae, 4)))!"
        }
    } finally {
        $bmpA.Dispose()
        $bmpB.Dispose()
    }
    [void](Click-Action $snap 'SelectStudioFx:5') # LEGO (modular)
    $snap = Wait-InspectCondition "LEGO modular FX shows STUD/BEVEL/SHINE + MOTION + palette" {
        param($s)
        ([int]$s.selected_fx_id -eq 5) -and (-not $s.preview_pending) -and
        ($s.fx_param_labels[0] -eq 'STUD') -and ($s.fx_param_labels[1] -eq 'BEVEL') -and ($s.fx_param_labels[2] -eq 'SHINE') -and
        (@($s.hits | Where-Object { $_.action -eq 'DragFxParam:0' }).Count -eq 1) -and
        (@($s.hits | Where-Object { $_.action -eq 'DragFxParam:1' }).Count -eq 1) -and
        (@($s.hits | Where-Object { $_.action -eq 'DragFxParam:2' }).Count -eq 1) -and
        (@($s.hits | Where-Object { $_.action -eq 'DragFxMotion' }).Count -eq 1) -and
        (@($s.hits | Where-Object { $_.action -eq 'DragSpeed' }).Count -eq 0) -and
        (@($s.hits | Where-Object { $_.action -match '^SetFxPalette:[0-4]$' }).Count -eq 5)
    } 8000
    Assert-FxSlabLayout $snap "fx-grid-lego"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "fx_01_grid_lego_1280.png")

    # Scroll GRID chip viewport via DragFxChipScroll to expose row 4 chip LED MATRIX (id=15).
    $scrollTrack = Get-HitRect $snap 'DragFxChipScroll'
    [RastraWin32Driver]::DragClientLogical(
        $guiHwnd,
        ([double]$scrollTrack.x + [double]$scrollTrack.w * 0.5),
        ([double]$scrollTrack.y + 4.0),
        ([double]$scrollTrack.x + [double]$scrollTrack.w * 0.5),
        ([double]$scrollTrack.y + [double]$scrollTrack.h - 2.0),
        [double]$snap.ui_scale,
        8,
        $false
    )
    $snap = Wait-InspectCondition "GRID scrollbar drag exposes LED MATRIX (15)" {
        param($s) ([double]$s.fx_chip_scroll_y -gt 10.0) -and (@($s.hits | Where-Object { $_.action -eq 'SelectStudioFx:15' }).Count -eq 1)
    }
    [void](Click-Action $snap 'SelectStudioFx:15') # LED MATRIX
    $snap = Wait-InspectCondition "LED MATRIX selected with PITCH/BLOOM/MASK" {
        param($s) ([int]$s.selected_fx_id -eq 15) -and ($s.fx_param_labels[0] -eq 'PITCH') -and ($s.fx_param_labels[1] -eq 'BLOOM') -and ($s.fx_param_labels[2] -eq 'MASK') -and (-not $s.preview_pending)
    } 8000

    # --- PRINT (1): CLEAR at slot 0 (stays on PRINT!), BAYER DITHER (2x2/4x4/8x8 + palette) & BLUE NOISE (NO Bayer row!) & COMIC ---
    [void](Click-Action $snap 'SetFxCategory:1')
    $snap = Wait-InspectCondition "Category PRINT exposes CLEAR at slot 0" {
        param($s) ($s.fx_category -eq 'PRINT') -and (@($s.hits | Where-Object { $_.action -eq 'SelectStudioFx:0' }).Count -eq 1)
    }
    [void](Click-Action $snap 'SelectStudioFx:0') # CLEAR on PRINT must stay on PRINT!
    $snap = Wait-InspectCondition "CLEAR on PRINT clears FX without jumping back to GRID" {
        param($s) ($s.fx_category -eq 'PRINT') -and ([int]$s.selected_fx_id -eq 0) -and (-not $s.fx_is_active)
    }
    [void](Click-Action $snap 'SelectStudioFx:17') # BAYER DITHER
    $snap = Wait-InspectCondition "BAYER DITHER shows BAYER 2x2/4x4/8x8 + palette" {
        param($s)
        ([int]$s.selected_fx_id -eq 17) -and (-not $s.preview_pending) -and
        (@($s.hits | Where-Object { $_.action -match '^SetFxBayer:(2|4|8)$' }).Count -eq 3) -and
        (@($s.hits | Where-Object { $_.action -match '^SetFxPalette:[0-4]$' }).Count -eq 5)
    } 8000
    [void](Click-Action $snap 'SetFxBayer:2')
    $snap = Wait-InspectCondition "BAYER -> 2x2" { param($s) [int]$s.fx_bayer -eq 2 }
    [void](Click-Action $snap 'SetFxBayer:8')
    $snap = Wait-InspectCondition "BAYER -> 8x8" { param($s) [int]$s.fx_bayer -eq 8 }
    [void](Click-Action $snap 'SetFxBayer:4')
    $snap = Wait-InspectCondition "BAYER -> 4x4" { param($s) [int]$s.fx_bayer -eq 4 }
    Assert-FxSlabLayout $snap "fx-print-bayer"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "fx_02_print_bayer_1280.png")

    [void](Click-Action $snap 'SelectStudioFx:18') # BLUE NOISE
    $snap = Wait-InspectCondition "BLUE NOISE hides no-op BAYER row" {
        param($s) ([int]$s.selected_fx_id -eq 18) -and (@($s.hits | Where-Object { $_.action -match '^SetFxBayer:' }).Count -eq 0) -and (-not $s.preview_pending)
    } 8000
    [void](Click-Action $snap 'SelectStudioFx:21') # COMIC
    $snap = Wait-InspectCondition "COMIC modular shows INK/BANDS/DOTS" {
        param($s) ([int]$s.selected_fx_id -eq 21) -and ($s.fx_param_labels[0] -eq 'INK') -and ($s.fx_param_labels[1] -eq 'BANDS') -and ($s.fx_param_labels[2] -eq 'DOTS') -and (-not $s.preview_pending)
    } 8000

    # --- GEO (2), GLASS (3), LIGHT (4), PAINT (5), GLITCH (6), WARP (7): verify chips, param labels, and NO useless palette bar! ---
    $opticalSamples = @(
        @{ cat = 2; name = 'GEO';    fx = 36; p0 = 'HEIGHT'; p1 = 'GRID';   p2 = 'LIGHT' },
        @{ cat = 3; name = 'GLASS';  fx = 49; p0 = 'RADIUS'; p1 = 'IOR';    p2 = 'FRESNEL' },
        @{ cat = 4; name = 'LIGHT';  fx = 62; p0 = 'STREAK'; p1 = 'ANGLE';  p2 = 'GLOW' },
        @{ cat = 5; name = 'PAINT';  fx = 71; p0 = 'BRUSH';  p1 = 'RELIEF'; p2 = 'SAT' },
        @{ cat = 6; name = 'GLITCH'; fx = 78; p0 = 'BLOCK';  p1 = 'DRIFT';  p2 = 'SMEAR' },
        @{ cat = 7; name = 'WARP';   fx = 87; p0 = 'FREQ';   p1 = 'AMP';    p2 = 'PRISM' }
    )
    foreach ($os in $opticalSamples) {
        [void](Click-Action $snap "SetFxCategory:$($os.cat)")
        $wantName = $os.name
        $snap = Wait-InspectCondition "Category $wantName exposes CLEAR" {
            param($s) ($s.fx_category -eq $wantName) -and (@($s.hits | Where-Object { $_.action -eq 'SelectStudioFx:0' }).Count -eq 1)
        }
        [void](Click-Action $snap "SelectStudioFx:$($os.fx)")
        $wantFx = $os.fx
        $wp0 = $os.p0; $wp1 = $os.p1; $wp2 = $os.p2
        $snap = Wait-InspectCondition "$wantName sample FX $wantFx settles with exact params and NO palette bar" {
            param($s)
            ([int]$s.selected_fx_id -eq $wantFx) -and (-not $s.preview_pending) -and
            ($s.fx_param_labels[0] -eq $wp0) -and ($s.fx_param_labels[1] -eq $wp1) -and ($s.fx_param_labels[2] -eq $wp2) -and
            (@($s.hits | Where-Object { $_.action -match '^SetFxPalette:' }).Count -eq 0)
        } 8000
        Assert-FxSlabLayout $snap "fx-cat-$wantName"
        if ($wantName -eq 'WARP') {
            [void](Click-Action $snap 'SelectStudioFx:0') # CLEAR on WARP stays on WARP!
            $snap = Wait-InspectCondition "CLEAR on WARP clears FX without leaving WARP" {
                param($s) ($s.fx_category -eq 'WARP') -and ([int]$s.selected_fx_id -eq 0) -and (-not $s.fx_is_active)
            }
        }
    }

    # --- LIVE (8): CLEAR at slot 0 + ALL 6 LIVE chips in 2x4 grid + PARTICLES weather selector & zero palette leak on switch! ---
    [void](Click-Action $snap 'SetFxCategory:8')
    $snap = Wait-InspectCondition "Category LIVE exposes CLEAR at slot 0 + 6 LIVE chips" {
        param($s)
        ($s.fx_category -eq 'LIVE') -and
        (@($s.hits | Where-Object { $_.action -eq 'SelectStudioFx:0' }).Count -eq 1) -and
        (@($s.hits | Where-Object { $_.action -match '^SelectLiveFx:' }).Count -eq 6)
    }
    foreach ($lv in @(
        @{ code = 25; lbl = 'LIVING' },
        @{ code = 26; lbl = 'WATER' },
        @{ code = 27; lbl = 'SUNBEAMS' },
        @{ code = 28; lbl = 'BREEZE' },
        @{ code = 30; lbl = 'TWINKLE' },
        @{ code = 29; lbl = 'PARTICLES' }
    )) {
        [void](Click-Action $snap "SelectLiveFx:$($lv.code)")
        $wl = $lv.lbl
        $snap = Wait-InspectCondition "LIVE -> $wl" { param($s) ($s.live_fx -eq $wl) -and (-not $s.preview_pending) } 8000
    }
    # PARTICLES exposes weather selector (AUTO|SNOW|FLIES|RAIN|EMBER via SetFxPalette:0..4).
    [void](Click-Action $snap 'SetFxPalette:4') # EMBER
    $snap = Wait-InspectCondition "PARTICLES weather -> EMBER (PICO-8 slot)" { param($s) $s.fx_palette -eq 'PICO-8' }
    Assert-FxSlabLayout $snap "fx-live-particles"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "fx_03_live_particles_1280.png")

    # Switching from PARTICLES -> WATER MUST reset fx_palette back to ORIG (zero weather->palette leak!).
    [void](Click-Action $snap 'SelectLiveFx:26')
    $snap = Wait-InspectCondition "Leaving PARTICLES to WATER resets weather palette to ORIG" {
        param($s) ($s.live_fx -eq 'WATER') -and ($s.fx_palette -eq 'ORIG') -and (@($s.hits | Where-Object { $_.action -match '^SetFxPalette:' }).Count -eq 0)
    } 6000
    # Clicking CLEAR on LIVE clears live_fx while staying on LIVE!
    [void](Click-Action $snap 'SelectStudioFx:0')
    $snap = Wait-InspectCondition "CLEAR on LIVE clears live_fx without leaving LIVE" {
        param($s) ($s.fx_category -eq 'LIVE') -and ($null -eq $s.live_fx) -and ([int]$s.selected_fx_id -eq 0) -and (-not $s.fx_is_active)
    }
    Record-Pass "1-click cold ASCII, CLEAR on every category (GRID/PRINT/WARP/LIVE) without tab jump, all 10 FX categories, chip scrollbar, modular params, BAYER gating, and PARTICLES palette isolation verified"

    # FX3. ALL (9) category quick-search: '/' shortcut, typing filter, contextual palette INSIDE ALL for Grid/Print FX, empty state, and [x] clear.
    [RastraWin32Driver]::SendUnicodeChar($guiHwnd, '/')
    $snap = Wait-InspectCondition "'/' switches to ALL and focuses FX search" {
        param($s) ($s.fx_category -eq 'ALL') -and $s.fx_search_focused
    }
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, 'comic')
    $snap = Wait-InspectCondition "ALL search filters down to COMIC (21)" {
        param($s) ($s.fx_search -eq 'comic') -and (@($s.hits | Where-Object { $_.action -eq 'SelectStudioFx:21' }).Count -eq 1) -and (@($s.hits | Where-Object { $_.action -match '^SelectStudioFx:' }).Count -eq 1)
    }
    [void](Click-Action $snap 'SelectStudioFx:21')
    $snap = Wait-InspectCondition "Selecting COMIC inside ALL shows contextual palette bar" {
        param($s) ($s.fx_category -eq 'ALL') -and ([int]$s.selected_fx_id -eq 21) -and (@($s.hits | Where-Object { $_.action -match '^SetFxPalette:[0-4]$' }).Count -eq 5)
    } 6000
    Assert-FxSlabLayout $snap "fx-all-search-comic"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "fx_04_all_search_1280.png")

    # Type non-matching query -> empty chips -> ClearFxSearch restores all 93 chips.
    [void](Click-Action $snap 'FocusFxSearch')
    $snap = Wait-InspectCondition "Re-focus ALL search" { param($s) $s.fx_search_focused }
    [RastraWin32Driver]::SendUnicodeText($guiHwnd, 'zzzz')
    $snap = Wait-InspectCondition "Unmatched ALL search hides all chips cleanly" {
        param($s) ($s.fx_search -eq 'comiczzzz') -and (@($s.hits | Where-Object { $_.action -match '^SelectStudioFx:' }).Count -eq 0)
    }
    [void](Click-Action $snap 'ClearFxSearch')
    $snap = Wait-InspectCondition "ClearFxSearch restores all 93 chips and scrollbar" {
        param($s) ($s.fx_search -eq '') -and (-not $s.fx_search_focused) -and (@($s.hits | Where-Object { $_.action -match '^SelectStudioFx:' }).Count -ge 8) -and ([double]$s.fx_chip_max_scroll_y -gt 200.0)
    }
    Record-Pass "ALL category quick-search ('/', live filter, contextual palette inside ALL, empty match, ClearFxSearch) verified"

    # FX4. Parameter Sliders (param_a, param_b, param_c), MOTION toggle/slider, SPEED dynamic visibility, magnetic 0.50 detent, and outside-window release!
    [void](Click-Action $snap 'SetFxCategory:0')
    $snap = Wait-InspectCondition "Return to GRID for slider tests" { param($s) $s.fx_category -eq 'GRID' }
    [void](Click-Action $snap 'SelectStudioFx:5') # LEGO (static modular)
    $snap = Wait-InspectCondition "Select LEGO for slider audit" {
        param($s) ([int]$s.selected_fx_id -eq 5) -and (-not $s.preview_pending)
    } 6000

    # Drag param_a: 0.0 -> 0.50 (detent!) -> 1.0
    $p0 = Get-HitRect $snap 'DragFxParam:0'
    $p0y = [double]$p0.y + [double]$p0.h * 0.5
    [RastraWin32Driver]::DragClientLogical($guiHwnd, ([double]$p0.x + [double]$p0.w * 0.5), $p0y, ([double]$p0.x + 1.0), $p0y, [double]$snap.ui_scale, 8, $false)
    $snap = Wait-InspectCondition "param_a drags to ~0.0" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.fx_param_a -le 0.05) }
    [RastraWin32Driver]::DragClientLogical($guiHwnd, ([double]$p0.x + 2.0), $p0y, ([double]$p0.x + [double]$p0.w * 0.49), $p0y, [double]$snap.ui_scale, 10, $false)
    $snap = Wait-InspectCondition "param_a snaps to exact 0.50 detent" { param($s) ($s.active_drag -eq 'none') -and ([Math]::Abs([double]$s.fx_param_a - 0.50) -le 0.01) }
    [RastraWin32Driver]::DragClientLogical($guiHwnd, ([double]$p0.x + [double]$p0.w * 0.5), $p0y, ([double]$p0.x + [double]$p0.w - 1.0), $p0y, [double]$snap.ui_scale, 10, $false)
    $snap = Wait-InspectCondition "param_a drags to ~1.0" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.fx_param_a -ge 0.95) }

    # Drag param_b -> 0.25 and param_c -> 0.80
    $p1 = Get-HitRect $snap 'DragFxParam:1'
    $p1y = [double]$p1.y + [double]$p1.h * 0.5
    [RastraWin32Driver]::DragClientLogical($guiHwnd, ([double]$p1.x + [double]$p1.w * 0.5), $p1y, ([double]$p1.x + [double]$p1.w * 0.25), $p1y, [double]$snap.ui_scale, 8, $false)
    $snap = Wait-InspectCondition "param_b drags to ~0.25" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.fx_param_b -ge 0.18) -and ([double]$s.fx_param_b -le 0.33) }

    $p2 = Get-HitRect $snap 'DragFxParam:2'
    $p2y = [double]$p2.y + [double]$p2.h * 0.5
    [RastraWin32Driver]::DragClientLogical($guiHwnd, ([double]$p2.x + [double]$p2.w * 0.5), $p2y, ([double]$p2.x + [double]$p2.w * 0.80), $p2y, [double]$snap.ui_scale, 8, $false)
    $snap = Wait-InspectCondition "param_c drags to ~0.80" { param($s) ($s.active_drag -eq 'none') -and ([double]$s.fx_param_c -ge 0.72) -and ([double]$s.fx_param_c -le 0.88) }

    # Drag param_a OUTSIDE window bounds and release -> ZERO stuck drag!
    [RastraWin32Driver]::DragClientLogical($guiHwnd, ([double]$p0.x + [double]$p0.w * 0.8), $p0y, ([double]$snap.viewport_w + 50.0), $p0y, [double]$snap.ui_scale, 10, $true)
    $snap = Wait-InspectCondition "param_a mouse-up outside window clears active_drag" { param($s) $s.active_drag -eq 'none' }
    $paAfterOutside = [double]$snap.fx_param_a
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$p0.x + [double]$p0.w * 0.2), $p0y, [double]$snap.ui_scale)
    Start-Sleep -Milliseconds 120
    $snap = Read-InspectJson
    if ([Math]::Abs([double]$snap.fx_param_a - $paAfterOutside) -gt 0.01 -or $snap.active_drag -ne 'none') {
        throw "BUG: param_a slider stuck after outside-window mouse-up! before=$paAfterOutside now=$($snap.fx_param_a)"
    }

    # Toggle MOTION ON via ToggleFxMotion -> SPEED slider appears dynamically -> drag SPEED -> Toggle MOTION OFF -> SPEED hides!
    [void](Click-Action $snap 'ToggleFxMotion')
    $snap = Wait-InspectCondition "ToggleFxMotion ON enables motion and shows SPEED slider" {
        param($s) ([double]$s.fx_motion -ge 0.15) -and (@($s.hits | Where-Object { $_.action -eq 'DragSpeed' }).Count -eq 1)
    }
    $spdHit = Get-HitRect $snap 'DragSpeed'
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, ([double]$spdHit.x + [double]$spdHit.w * 0.80), ([double]$spdHit.y + [double]$spdHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "DragSpeed updates fx_speed > 1.3" { param($s) [double]$s.fx_speed -ge 1.30 }
    [void](Click-Action $snap 'ToggleFxMotion')
    $snap = Wait-InspectCondition "ToggleFxMotion OFF sets motion=0 and hides SPEED on static photo" {
        param($s) ([double]$s.fx_motion -le 0.001) -and (@($s.hits | Where-Object { $_.action -eq 'DragSpeed' }).Count -eq 0)
    }
    Record-Pass "Modular param_a/b/c sliders (0->0.50 detent->1.0, outside-window release) + MOTION/SPEED dynamic toggle verified"

    # FX5. Contextual Palettes (ORIG|1-BIT|GB|CGA|PICO-8), [ A/B ] Split, and Calm [ APPLY ] from Studio -> verify config.json & daemon payload!
    foreach ($pl in @(
        @{ idx = 1; lbl = '1-BIT' },
        @{ idx = 2; lbl = 'GB' },
        @{ idx = 3; lbl = 'CGA' },
        @{ idx = 4; lbl = 'PICO-8' },
        @{ idx = 0; lbl = 'ORIG' },
        @{ idx = 2; lbl = 'GB' }
    )) {
        [void](Click-Action $snap "SetFxPalette:$($pl.idx)")
        $wl = $pl.lbl
        $snap = Wait-InspectCondition "Palette -> $wl" { param($s) $s.fx_palette -eq $wl }
    }
    [void](Click-Action $snap 'ToggleSplit')
    $snap = Wait-InspectCondition "Toggle [ A/B ] ON before Studio APPLY" {
        param($s) $s.split_enabled -and $s.applied_dirty
    }
    [void](Click-Action $snap 'Apply')
    $snap = Wait-InspectCondition "Calm [ APPLY ] from Studio completes cleanly" {
        param($s) (-not $s.ipc_busy) -and (-not $s.applied_dirty) -and ($s.applied_id -eq $seedAssetId) -and $s.status_visible -and (-not $s.status_is_error)
    } 12000

    # Verify persisted config.json matches Studio FX state (mode=lego, palette=gameboy, param_a/b/c, split_enabled=true)!
    $cfgPathFx = Join-Path $testAppData 'Rastra\config.json'
    if (-not (Test-Path -LiteralPath $cfgPathFx)) {
        throw "Studio APPLY did not write isolated config.json at $cfgPathFx"
    }
    $cfgObj = [System.IO.File]::ReadAllText($cfgPathFx) | ConvertFrom-Json
    if ($cfgObj.fx.mode -ne 'lego' -or $cfgObj.fx.palette -ne 'gameboy' -or (-not [bool]$cfgObj.fx.split_enabled)) {
        throw "Persisted config.json FX mismatch! mode=$($cfgObj.fx.mode) palette=$($cfgObj.fx.palette) split=$($cfgObj.fx.split_enabled)"
    }
    if ([Math]::Abs([double]$cfgObj.fx.param_a - [double]$snap.fx_param_a) -gt 0.03 -or
        [Math]::Abs([double]$cfgObj.fx.param_b - [double]$snap.fx_param_b) -gt 0.03 -or
        [Math]::Abs([double]$cfgObj.fx.param_c - [double]$snap.fx_param_c) -gt 0.03) {
        throw "Persisted config.json param_a/b/c mismatch! cfg=($($cfgObj.fx.param_a),$($cfgObj.fx.param_b),$($cfgObj.fx.param_c)) ui=($($snap.fx_param_a),$($snap.fx_param_b),$($snap.fx_param_c))"
    }
    # Verify single-click on a slider immediately flips applied_dirty back to true!
    $p1Click = Get-HitRect $snap 'DragFxParam:1'
    [RastraWin32Driver]::ClickClientLogical($guiHwnd, ([double]$p1Click.x + [double]$p1Click.w * 0.65), ([double]$p1Click.y + [double]$p1Click.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Single-click on slider marks applied_dirty=true" {
        param($s) $s.applied_dirty -and ([double]$s.fx_param_b -ge 0.58)
    }
    Assert-FxSlabLayout $snap "fx-applied-lego-gb-1280"
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "fx_05_applied_lego_gb_1280.png")
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss apply toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "Contextual palettes (ORIG..PICO-8), [ A/B ] split, Studio [ APPLY ] -> daemon/config.json parity, and single-click applied_dirty verified"

    # FX6. Compact 1120x720 Layout (LEGO + BAYER DITHER max height) & ALL 5 Themes Visual Craft Pass at 1280x800!
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1120, 720, $false)
    $snap = Wait-InspectCondition "Resize to 1120x720 for compact FX Slab check" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1120.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 720.0) -le 6.0)
    } 4000
    Assert-FxSlabLayout $snap "fx-lego-1120"
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "fx_06_lego_1120.png")

    [void](Click-Action $snap 'SetFxCategory:1') # PRINT
    $snap = Wait-InspectCondition "PRINT at 1120x720" { param($s) $s.fx_category -eq 'PRINT' }
    [void](Click-Action $snap 'SelectStudioFx:17') # BAYER DITHER (max height: chips + 3 sliders + palette + bayer)
    $snap = Wait-InspectCondition "BAYER DITHER at 1120x720" {
        param($s) ([int]$s.selected_fx_id -eq 17) -and (-not $s.preview_pending) -and (@($s.hits | Where-Object { $_.action -match '^SetFxBayer:' }).Count -eq 3)
    } 6000
    Assert-FxSlabLayout $snap "fx-bayer-1120"
    Start-Sleep -Milliseconds 200
    [void](Save-Shot "fx_07_bayer_1120.png")

    # Restore 1280x800, switch to LEGO + MOTION ON + GB palette + A/B split, and capture ALL 5 themes!
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Restore 1280x800 for 5-theme FX Slab pass" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'SetFxCategory:0')
    $snap = Wait-InspectCondition "GRID for 5-theme pass" { param($s) $s.fx_category -eq 'GRID' }
    [void](Click-Action $snap 'SelectStudioFx:5') # LEGO
    $snap = Wait-InspectCondition "LEGO for 5-theme pass" { param($s) ([int]$s.selected_fx_id -eq 5) -and (-not $s.preview_pending) } 6000
    [void](Click-Action $snap 'ToggleFxMotion')
    $snap = Wait-InspectCondition "MOTION ON for 5-theme pass" { param($s) [double]$s.fx_motion -ge 0.15 }

    $fxThemes = @(
        @{ idx = 0; id = 'twilight_slate';  shot = 'fx_08_theme_twilight.png' },
        @{ idx = 1; id = 'morning_mist';    shot = 'fx_09_theme_morning_mist.png' },
        @{ idx = 2; id = 'limestone_braun'; shot = 'fx_10_theme_limestone.png' },
        @{ idx = 3; id = 'blueprint_fog';   shot = 'fx_11_theme_blueprint.png' },
        @{ idx = 4; id = 'celadon_sage';    shot = 'fx_12_theme_celadon.png' }
    )
    foreach ($ft in $fxThemes) {
        [void](Click-Action $snap "ThemeSwatch:$($ft.idx)")
        $wantTid = $ft.id
        $snap = Wait-InspectCondition "FX Slab theme -> $wantTid" { param($s) $s.theme_id -eq $wantTid }
        Assert-FxSlabLayout $snap "fx-theme-$wantTid"
        Start-Sleep -Milliseconds 260
        [void](Save-Shot $ft.shot)
    }
    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore Twilight Slate" { param($s) $s.theme_id -eq 'twilight_slate' }
    Record-Pass "Compact 1120x720 layout (LEGO + BAYER max height) and all 5 themes FX Slab visual craft verified"

    } elseif ($Suite -eq 'displays') {

    function Read-DaemonStatusJson {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $exePath
        $psi.Arguments = "status --socket `"$pipePath`""
        $psi.WorkingDirectory = $repoRoot
        $psi.UseShellExecute = $false
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $stripKeys = New-Object System.Collections.Generic.List[string]
        foreach ($ek in $psi.EnvironmentVariables.Keys) {
            if ($null -ne $ek -and ([string]$ek).StartsWith('RASTRA_', [System.StringComparison]::OrdinalIgnoreCase)) {
                $stripKeys.Add([string]$ek)
            }
        }
        foreach ($sk in $stripKeys) {
            [void]$psi.EnvironmentVariables.Remove($sk)
        }
        $psi.EnvironmentVariables['APPDATA'] = $testAppData
        $psi.EnvironmentVariables['LOCALAPPDATA'] = $testLocalAppData
        $psi.EnvironmentVariables['USERPROFILE'] = $testProfile
        $psi.EnvironmentVariables['HOME'] = $testProfile
        $psi.EnvironmentVariables['TEMP'] = $testTemp
        $psi.EnvironmentVariables['TMP'] = $testTemp
        $psi.EnvironmentVariables['RASTRA_TEST_OFFSCREEN_HOST'] = '1'
        $p = [System.Diagnostics.Process]::Start($psi)
        try {
            $stdout = $p.StandardOutput.ReadToEnd()
            $stderr = $p.StandardError.ReadToEnd()
            if (-not $p.WaitForExit(5000)) {
                try { $p.Kill() } catch {}
                throw "rastra status timed out after 5s"
            }
            if ($p.ExitCode -ne 0 -or [string]::IsNullOrWhiteSpace($stdout)) {
                throw "rastra status --socket $pipePath failed (exit=$($p.ExitCode)): $stderr"
            }
            return ($stdout | ConvertFrom-Json)
        } finally {
            $p.Dispose()
        }
    }

    function Read-IsolatedConfigJson {
        $cfgPath = Join-Path $testAppData 'Rastra\config.json'
        if (-not (Test-Path -LiteralPath $cfgPath)) {
            throw "Isolated config.json missing at $cfgPath"
        }
        return ([System.IO.File]::ReadAllText($cfgPath) | ConvertFrom-Json)
    }

    function Assert-DisplaysLayout($s, [string]$label) {
        Assert-CommandBladeAndLayout $s $label
        $vw = [double]$s.viewport_w
        $vh = [double]$s.viewport_h
        $slabs = @(
            $s.hits | Where-Object {
                $_.action -eq 'Block' -and [double]$_.w -ge 250.0 -and [double]$_.h -ge 240.0 -and [double]$_.y -ge 68.0
            } | Sort-Object { [double]$_.x }
        )
        if ($slabs.Count -lt 2) {
            throw "[$label] Expected 2 Displays slabs (left + right), found $($slabs.Count)"
        }
        $left = $slabs[0]
        $right = $slabs[$slabs.Count - 1]
        if (Rects-Overlap $left $right) {
            throw "[$label] Left and Right Displays slabs overlap!"
        }
        if ([Math]::Abs([double]$left.h - [double]$right.h) -gt 1.5 -or [Math]::Abs([double]$left.y - [double]$right.y) -gt 1.5) {
            throw "[$label] Displays slabs asymmetric: left=($($left.y),$($left.h)) right=($($right.y),$($right.h))"
        }
        if ([double]$left.y -lt 70.0) {
            throw "[$label] Displays slab collided with Command Blade: y=$($left.y)"
        }
        if (([double]$right.x + [double]$right.w) -gt ($vw + 0.5) -or ([double]$left.y + [double]$left.h) -gt ($vh + 0.5)) {
            throw "[$label] Displays slabs overflow viewport ${vw}x${vh}"
        }
        if ($s.status_visible) {
            $toast = Get-HitRect $s 'DismissStatus'
            if ((Rects-Overlap $left $toast) -or (Rects-Overlap $right $toast)) {
                throw "[$label] Bottom status toast overlaps Displays slabs!"
            }
        }
        $leftRequired = @(
            'SelectMonitor:0',
            'SetFit:0', 'SetFit:1', 'SetFit:2',
            'SetRenderScale:0', 'SetRenderScale:1', 'SetRenderScale:2',
            'SetFps:30', 'SetFps:60',
            'TogglePauseFs', 'TogglePauseBat',
            'SetRenderScale:254', 'SetRenderScale:255'
        )
        if ([int]$s.monitors_count -ge 2) {
            $leftRequired += 'TargetAll'
        }
        $leftCtrlHits = @()
        foreach ($act in $leftRequired) {
            $matches = @($s.hits | Where-Object { $_.action -eq $act })
            if ($matches.Count -eq 0) {
                throw "[$label] Missing Displays left-slab hit '$act'"
            }
            $h = $matches[$matches.Count - 1]
            if ([double]$h.x -lt ([double]$left.x - 1.0) -or [double]$h.y -lt ([double]$left.y - 1.0) -or
                ([double]$h.x + [double]$h.w) -gt ([double]$left.x + [double]$left.w + 1.0) -or
                ([double]$h.y + [double]$h.h) -gt ([double]$left.y + [double]$left.h + 1.0)) {
                throw "[$label] Left control '$act' spilled outside left slab: ($($h.x),$($h.y),$($h.w)x$($h.h))"
            }
            if ($act -ne 'SelectMonitor:0') {
                $leftCtrlHits += $h
            }
        }
        for ($i = 0; $i -lt $leftCtrlHits.Count; $i++) {
            for ($j = $i + 1; $j -lt $leftCtrlHits.Count; $j++) {
                if (Rects-Overlap $leftCtrlHits[$i] $leftCtrlHits[$j]) {
                    throw "[$label] Left Displays controls overlap: $($leftCtrlHits[$i].action) vs $($leftCtrlHits[$j].action)"
                }
            }
        }

        $rightCtrlHits = @()
        for ($ti = 0; $ti -lt 5; $ti++) {
            $thMatches = @($s.hits | Where-Object { $_.action -eq "ThemeSwatch:$ti" -and [double]$_.y -gt 100.0 })
            if ($thMatches.Count -eq 0) {
                throw "[$label] Missing right-slab ThemeSwatch:$ti row"
            }
            $rightCtrlHits += $thMatches[$thMatches.Count - 1]
        }
        $rightCtrlHits += (Get-HitRect $s 'SetAutoAdapt:true')
        $rightCtrlHits += (Get-HitRect $s 'SetAutoAdapt:false')
        foreach ($rh in $rightCtrlHits) {
            if ([double]$rh.x -lt ([double]$right.x - 1.0) -or [double]$rh.y -lt ([double]$right.y - 1.0) -or
                ([double]$rh.x + [double]$rh.w) -gt ([double]$right.x + [double]$right.w + 1.0) -or
                ([double]$rh.y + [double]$rh.h) -gt ([double]$right.y + [double]$right.h + 1.0)) {
                throw "[$label] Right control '$($rh.action)' spilled outside right slab"
            }
        }
        for ($i = 0; $i -lt $rightCtrlHits.Count; $i++) {
            for ($j = $i + 1; $j -lt $rightCtrlHits.Count; $j++) {
                if (Rects-Overlap $rightCtrlHits[$i] $rightCtrlHits[$j]) {
                    throw "[$label] Right Displays controls overlap: $($rightCtrlHits[$i].action) vs $($rightCtrlHits[$j].action)"
                }
            }
        }
        return @{ left = $left; right = $right }
    }

    # D1. Resize to 1280x800, apply initial wallpaper so daemon is actively rendering, then enter DISPLAYS.
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Resize to 1280x800 for displays" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000

    [void](Click-Action $snap 'Apply')
    $snap = Wait-InspectCondition "Initial wallpaper applied before Displays tests" {
        param($s) (-not $s.ipc_busy) -and (-not $s.applied_dirty) -and ($null -ne $s.applied_id) -and (-not $s.status_is_error)
    } 12000
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss initial apply toast" { param($s) -not $s.status_visible }
    }

    [void](Click-Action $snap 'TabDisplays')
    $snap = Wait-InspectCondition "Enter DISPLAYS view with detected monitors" {
        param($s) ($s.view -eq 'displays') -and ([int]$s.monitors_count -ge 1)
    } 6000
    [void](Assert-DisplaysLayout $snap "disp-init-1280")

    # Hover monitor wireframe box (lowest-y SelectMonitor:0 hit inside left slab) and click to target D1.
    $monHits = @($snap.hits | Where-Object { $_.action -eq 'SelectMonitor:0' } | Sort-Object { [double]$_.y })
    if ($monHits.Count -lt 2) {
        throw "Expected both wireframe and TARGET row SelectMonitor:0 hits, found $($monHits.Count)"
    }
    $wireBox = $monHits[0]
    $wx = [double]$wireBox.x + [double]$wireBox.w * 0.5
    $wy = [double]$wireBox.y + [double]$wireBox.h * 0.5
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, $wx, $wy, [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover wireframe D1 box sets hovered_hit=SelectMonitor:0" {
        param($s) $s.hovered_hit -eq 'SelectMonitor:0'
    } 4000
    Click-Rect $snap $wireBox
    $snap = Wait-InspectCondition "Clicking wireframe D1 targets monitor and finishes apply" {
        param($s) ($s.target_display -ne 'all') -and (-not [string]::IsNullOrWhiteSpace($s.target_display)) -and (-not $s.ipc_busy)
    } 10000
    $cfgDisp = Read-IsolatedConfigJson
    if ($cfgDisp.display_id -ne $snap.target_display) {
        throw "Persisted config.json display_id '$($cfgDisp.display_id)' != UI target_display '$($snap.target_display)'"
    }
    $stDisp = Read-DaemonStatusJson
    if ($stDisp.display -ne $snap.target_display) {
        throw "Live daemon status display '$($stDisp.display)' != UI target_display '$($snap.target_display)'"
    }
    if ([int]$snap.monitors_count -ge 2) {
        [void](Click-Action $snap 'SelectMonitor:1')
        $snap = Wait-InspectCondition "SelectMonitor:1 targets D2" {
            param($s) ($s.target_display -ne 'all') -and ($s.target_display -ne $cfgDisp.display_id) -and (-not $s.ipc_busy)
        } 10000
        [void](Click-Action $snap 'TargetAll')
        $snap = Wait-InspectCondition "TargetAll switches back to all" {
            param($s) ($s.target_display -eq 'all') -and (-not $s.ipc_busy)
        } 10000
    }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss target toast" { param($s) -not $s.status_visible }
    }
    Start-Sleep -Milliseconds 180
    [void](Save-Shot "disp_01_topology_1280.png")
    Record-Pass "DISPLAYS Topology Wireframe & Target Selection verified (monitors=$($snap.monitors_count), target=$($snap.target_display), config+daemon parity)"

    # D2. Fit Mode: FILL | FIT | STRETCH + config persistence + idempotent re-click check.
    foreach ($fm in @(
        @{ code = 1; want = 'fit' },
        @{ code = 2; want = 'stretch' },
        @{ code = 0; want = 'fill' }
    )) {
        [void](Click-Action $snap "SetFit:$($fm.code)")
        $wf = $fm.want
        $snap = Wait-InspectCondition "Fit mode -> $wf" {
            param($s) ($s.fit_mode -eq $wf) -and (-not $s.ipc_busy) -and (-not $s.status_is_error)
        } 10000
        $cfgFit = Read-IsolatedConfigJson
        if ($cfgFit.scale_mode -ne $wf) {
            throw "Persisted config.json scale_mode '$($cfgFit.scale_mode)' != '$wf'"
        }
    }
    # Idempotent re-click on already-active FILL must not enter ipc_busy or emit error.
    [void](Click-Action $snap 'SetFit:0')
    Start-Sleep -Milliseconds 140
    $snap = Read-InspectJson
    if ($snap.fit_mode -ne 'fill' -or $snap.ipc_busy -or $snap.status_is_error) {
        throw "Idempotent SetFit:0 re-click misbehaved (fit=$($snap.fit_mode), busy=$($snap.ipc_busy), err=$($snap.status_is_error))"
    }
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss fit toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "FIT Mode (FILL | FIT | STRETCH) clicked, persisted to config.json, and idempotent re-click verified"

    # D3. Render Scale (0.50 | 0.75 | 1.00) & FPS Cap (30 | 60) -> config.json + live daemon status!
    foreach ($rs in @(
        @{ code = 0; want = 0.50 },
        @{ code = 1; want = 0.75 },
        @{ code = 2; want = 1.00 }
    )) {
        [void](Click-Action $snap "SetRenderScale:$($rs.code)")
        $wrs = $rs.want
        $snap = Wait-InspectCondition "Render Scale -> $wrs" {
            param($s) ([Math]::Abs([double]$s.render_scale - $wrs) -le 0.01) -and (-not $s.status_is_error)
        } 5000
        $cfgRs = Read-IsolatedConfigJson
        if ([Math]::Abs([double]$cfgRs.render_scale - $wrs) -gt 0.02) {
            throw "Persisted config.json render_scale $($cfgRs.render_scale) != $wrs"
        }
        $swDaemonRs = [System.Diagnostics.Stopwatch]::StartNew()
        $daemonRsOk = $false
        while ($swDaemonRs.ElapsedMilliseconds -lt 4000) {
            $stRs = Read-DaemonStatusJson
            if ([Math]::Abs([double]$stRs.render_scale - $wrs) -le 0.02) {
                $daemonRsOk = $true
                break
            }
            Start-Sleep -Milliseconds 60
        }
        if (-not $daemonRsOk) {
            throw "Live daemon status render_scale did not update to $wrs"
        }
    }

    foreach ($fpsVal in @(30, 60)) {
        [void](Click-Action $snap "SetFps:$fpsVal")
        $wfps = $fpsVal
        $snap = Wait-InspectCondition "FPS Cap -> $wfps" {
            param($s) ([int]$s.fps_limit -eq $wfps) -and (-not $s.status_is_error)
        } 5000
        $cfgFps = Read-IsolatedConfigJson
        if ([int]$cfgFps.fps_limit -ne $wfps) {
            throw "Persisted config.json fps_limit $($cfgFps.fps_limit) != $wfps"
        }
        $swDaemonFps = [System.Diagnostics.Stopwatch]::StartNew()
        $daemonFpsOk = $false
        while ($swDaemonFps.ElapsedMilliseconds -lt 4000) {
            $stFps = Read-DaemonStatusJson
            if ([int]$stFps.fps -eq $wfps) {
                $daemonFpsOk = $true
                break
            }
            Start-Sleep -Milliseconds 60
        }
        if (-not $daemonFpsOk) {
            throw "Live daemon status fps did not update to $wfps"
        }
    }
    Record-Pass "RENDER SCALE (0.50 | 0.75 | 1.00) & FPS CAP (30 | 60) verified across UI, config.json, and live daemon IPC status"

    # D4. Power / Pause Toggles: PAUSE FULLSCREEN & PAUSE BATTERY (hover + toggle off/on + config persistence).
    $initPfs = [bool]$snap.pause_fullscreen
    $pfsHit = Get-HitRect $snap 'TogglePauseFs'
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$pfsHit.x + [double]$pfsHit.w * 0.5), ([double]$pfsHit.y + [double]$pfsHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover PAUSE FULLSCREEN" { param($s) $s.hovered_hit -eq 'TogglePauseFs' } 3000
    [void](Click-Action $snap 'TogglePauseFs')
    $snap = Wait-InspectCondition "PAUSE FULLSCREEN toggled 1" { param($s) ([bool]$s.pause_fullscreen) -ne $initPfs } 4000
    $cfgPfs1 = Read-IsolatedConfigJson
    if ([bool]$cfgPfs1.pause_on_fullscreen -ne [bool]$snap.pause_fullscreen) {
        throw "config.json pause_on_fullscreen mismatch after toggle 1"
    }

    $initPbat = [bool]$snap.pause_battery
    $pbatHit = Get-HitRect $snap 'TogglePauseBat'
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$pbatHit.x + [double]$pbatHit.w * 0.5), ([double]$pbatHit.y + [double]$pbatHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover PAUSE BATTERY" { param($s) $s.hovered_hit -eq 'TogglePauseBat' } 3000
    [void](Click-Action $snap 'TogglePauseBat')
    $snap = Wait-InspectCondition "PAUSE BATTERY toggled 1" { param($s) ([bool]$s.pause_battery) -ne $initPbat } 4000
    $cfgPbat1 = Read-IsolatedConfigJson
    if ([bool]$cfgPbat1.pause_on_battery -ne [bool]$snap.pause_battery) {
        throw "config.json pause_on_battery mismatch after toggle 1"
    }
    Start-Sleep -Milliseconds 160
    [void](Save-Shot "disp_02_toggles_off_1280.png")

    [void](Click-Action $snap 'TogglePauseFs')
    $snap = Wait-InspectCondition "PAUSE FULLSCREEN restored" { param($s) ([bool]$s.pause_fullscreen) -eq $initPfs } 4000
    [void](Click-Action $snap 'TogglePauseBat')
    $snap = Wait-InspectCondition "PAUSE BATTERY restored" { param($s) ([bool]$s.pause_battery) -eq $initPbat } 4000
    $cfgP2 = Read-IsolatedConfigJson
    if (([bool]$cfgP2.pause_on_fullscreen -ne $initPfs) -or ([bool]$cfgP2.pause_on_battery -ne $initPbat)) {
        throw "config.json pause toggles did not persist restore"
    }
    Record-Pass "PAUSE FULLSCREEN & PAUSE BATTERY hover, off/on state, and config.json persistence verified"

    # D5. LAUNCH AT LOGIN (HKCU Run Registry Safety: verify initial match, hover, live toggle, and guaranteed exact restore!).
    if (-not [bool]$snap.autostart_supported) {
        throw "Expected autostart_supported=true on Windows 11"
    }
    if ([bool]$snap.autostart_enabled -ne $preRunValExisted) {
        throw "Initial UI autostart_enabled ($($snap.autostart_enabled)) != actual HKCU Run\\Rastra presence ($preRunValExisted)"
    }
    $autoOnHit = Get-HitRect $snap 'SetRenderScale:254'
    $autoOffHit = Get-HitRect $snap 'SetRenderScale:255'
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$autoOnHit.x + [double]$autoOnHit.w * 0.5), ([double]$autoOnHit.y + [double]$autoOnHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover LAUNCH AT LOGIN ON" { param($s) $s.hovered_hit -eq 'SetRenderScale:254' } 3000
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$autoOffHit.x + [double]$autoOffHit.w * 0.5), ([double]$autoOffHit.y + [double]$autoOffHit.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover LAUNCH AT LOGIN OFF" { param($s) $s.hovered_hit -eq 'SetRenderScale:255' } 3000

    try {
        if ($preRunValExisted) {
            # Toggle OFF -> verify registry removed -> toggle ON -> verify written -> restore exact original value in finally!
            [void](Click-Action $snap 'SetRenderScale:255')
            $snap = Wait-InspectCondition "LAUNCH AT LOGIN -> OFF" {
                param($s) (-not [bool]$s.autostart_enabled) -and $s.status_visible -and (-not $s.status_is_error) -and ($s.status -like '*DISABLED*')
            } 6000
            if ($null -ne (Read-HkcuRunRastra)) {
                throw "HKCU Run\\Rastra still present after LAUNCH AT LOGIN OFF"
            }
            [void](Click-Action $snap 'SetRenderScale:254')
            $snap = Wait-InspectCondition "LAUNCH AT LOGIN -> ON" {
                param($s) ([bool]$s.autostart_enabled) -and $s.status_visible -and (-not $s.status_is_error) -and ($s.status -like '*ENABLED*')
            } 6000
            if ($null -eq (Read-HkcuRunRastra)) {
                throw "HKCU Run\\Rastra missing after LAUNCH AT LOGIN ON"
            }
        } else {
            [void](Click-Action $snap 'SetRenderScale:254')
            $snap = Wait-InspectCondition "LAUNCH AT LOGIN -> ON" {
                param($s) ([bool]$s.autostart_enabled) -and $s.status_visible -and (-not $s.status_is_error) -and ($s.status -like '*ENABLED*')
            } 6000
            if ($null -eq (Read-HkcuRunRastra)) {
                throw "HKCU Run\\Rastra missing after LAUNCH AT LOGIN ON"
            }
            [void](Click-Action $snap 'SetRenderScale:255')
            $snap = Wait-InspectCondition "LAUNCH AT LOGIN -> OFF" {
                param($s) (-not [bool]$s.autostart_enabled) -and $s.status_visible -and (-not $s.status_is_error) -and ($s.status -like '*DISABLED*')
            } 6000
            if ($null -ne (Read-HkcuRunRastra)) {
                throw "HKCU Run\\Rastra still present after LAUNCH AT LOGIN OFF"
            }
        }
    } finally {
        try { Restore-HkcuRunRastra } catch { Write-Warning "Inner HKCU Run restore error: $($_.Exception.Message)" }
    }
    Assert-HkcuRunRestored
    if ($snap.status_visible) {
        [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
        $snap = Wait-InspectCondition "Dismiss autostart toast" { param($s) -not $s.status_visible }
    }
    Record-Pass "LAUNCH AT LOGIN hover, live OFF/ON toggle, status toast, and exact HKCU Run\\Rastra restore verified"

    # D6. APPEARANCE / THEMES slab + AUTO ADAPT TO WALLPAPER toggle + explicit theme disables Auto Adapt.
    [void](Click-Action $snap 'SetAutoAdapt:true')
    $snap = Wait-InspectCondition "AUTO ADAPT -> ON" {
        param($s) ([bool]$s.auto_adapt) -and $s.status_visible -and ($s.status -like '*AUTO ADAPT: ON*')
    } 4000
    $cfgAa1 = Read-IsolatedConfigJson
    if (-not [bool]$cfgAa1.theme_auto_adapt) {
        throw "config.json theme_auto_adapt did not persist true"
    }
    # Click right-slab ThemeSwatch:3 (BLUEPRINT FOG) while Auto Adapt is ON -> turns Auto Adapt OFF and applies Blueprint Fog!
    $slabBlueprint = @($snap.hits | Where-Object { $_.action -eq 'ThemeSwatch:3' -and [double]$_.y -gt 100.0 }) | Select-Object -Last 1
    [RastraWin32Driver]::MoveClientLogical($guiHwnd, ([double]$slabBlueprint.x + [double]$slabBlueprint.w * 0.5), ([double]$slabBlueprint.y + [double]$slabBlueprint.h * 0.5), [double]$snap.ui_scale)
    $snap = Wait-InspectCondition "Hover right-slab BLUEPRINT FOG row" { param($s) $s.hovered_hit -eq 'ThemeSwatch:3' } 3000
    Click-Rect $snap $slabBlueprint
    $snap = Wait-InspectCondition "Clicking right-slab theme disables Auto Adapt and activates blueprint_fog" {
        param($s) ($s.theme_id -eq 'blueprint_fog') -and (-not [bool]$s.auto_adapt) -and ($s.status -like '*AUTO ADAPT OFF*')
    } 4000
    $cfgAa2 = Read-IsolatedConfigJson
    if ($cfgAa2.theme_id -ne 'blueprint_fog' -or [bool]$cfgAa2.theme_auto_adapt) {
        throw "config.json mismatch after right-slab theme click: theme=$($cfgAa2.theme_id) auto=$($cfgAa2.theme_auto_adapt)"
    }
    [void](Click-Action $snap 'SetAutoAdapt:true')
    $snap = Wait-InspectCondition "AUTO ADAPT -> ON again" { param($s) [bool]$s.auto_adapt } 4000
    [void](Click-Action $snap 'SetAutoAdapt:false')
    $snap = Wait-InspectCondition "AUTO ADAPT -> OFF" { param($s) -not [bool]$s.auto_adapt } 4000
    $cfgAa3 = Read-IsolatedConfigJson
    if ([bool]$cfgAa3.theme_auto_adapt) {
        throw "config.json theme_auto_adapt did not persist false"
    }
    Record-Pass "APPEARANCE / THEMES slab selection + AUTO ADAPT TO WALLPAPER ON/OFF + auto-disable on explicit theme verified"

    # D7. Capture DISPLAYS in ALL 5 themes at 1280x800 + compact 1120x720 (dark & light) for visual inspection!
    # Move cursor to a neutral corner so hover outlines don't distort clean theme snapshots.
    $dispThemes = @(
        @{ idx = 0; id = 'twilight_slate';  shot = 'disp_03_theme_twilight_1280.png' },
        @{ idx = 1; id = 'morning_mist';    shot = 'disp_04_theme_morning_mist_1280.png' },
        @{ idx = 2; id = 'limestone_braun'; shot = 'disp_05_theme_limestone_1280.png' },
        @{ idx = 3; id = 'blueprint_fog';   shot = 'disp_06_theme_blueprint_1280.png' },
        @{ idx = 4; id = 'celadon_sage';    shot = 'disp_07_theme_celadon_1280.png' }
    )
    foreach ($dt in $dispThemes) {
        $rowHit = @($snap.hits | Where-Object { $_.action -eq "ThemeSwatch:$($dt.idx)" -and [double]$_.y -gt 100.0 }) | Select-Object -Last 1
        Click-Rect $snap $rowHit
        $wantTid = $dt.id
        $snap = Wait-InspectCondition "Displays theme -> $wantTid" { param($s) $s.theme_id -eq $wantTid } 4000
        if ($snap.status_visible) {
            [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
            $snap = Wait-InspectCondition "Dismiss theme toast for clean capture" { param($s) -not $s.status_visible } 3000
        }
        [RastraWin32Driver]::MoveClientLogical($guiHwnd, 24.0, 24.0, [double]$snap.ui_scale)
        [void](Assert-DisplaysLayout $snap "disp-theme-$wantTid-1280")
        Start-Sleep -Milliseconds 260
        [void](Save-Shot $dt.shot)
    }

    # Compact 1120x720 in Dark (Twilight Slate) + Light (Blueprint Fog)
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1120, 720, $false)
    $snap = Wait-InspectCondition "Resize to 1120x720 for compact Displays check" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1120.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 720.0) -le 6.0)
    } 4000
    foreach ($ct in @(
        @{ idx = 0; id = 'twilight_slate'; shot = 'disp_08_twilight_1120.png' },
        @{ idx = 3; id = 'blueprint_fog';  shot = 'disp_09_blueprint_1120.png' }
    )) {
        $rowHit = @($snap.hits | Where-Object { $_.action -eq "ThemeSwatch:$($ct.idx)" -and [double]$_.y -gt 100.0 }) | Select-Object -Last 1
        Click-Rect $snap $rowHit
        $wantTid = $ct.id
        $snap = Wait-InspectCondition "1120x720 Displays theme -> $wantTid" { param($s) $s.theme_id -eq $wantTid } 4000
        if ($snap.status_visible) {
            [RastraWin32Driver]::SendKeyCombo($guiHwnd, $false, 0x1B)
            $snap = Wait-InspectCondition "Dismiss 1120 theme toast" { param($s) -not $s.status_visible } 3000
        }
        [RastraWin32Driver]::MoveClientLogical($guiHwnd, 24.0, 24.0, [double]$snap.ui_scale)
        [void](Assert-DisplaysLayout $snap "disp-theme-$wantTid-1120")
        Start-Sleep -Milliseconds 260
        [void](Save-Shot $ct.shot)
    }

    # Restore 1280x800 + Twilight Slate before WM_CLOSE
    [void][RastraWin32Driver]::ResizeClientLogical($guiHwnd, 1280, 800, $false)
    $snap = Wait-InspectCondition "Restore 1280x800" {
        param($s)
        ([Math]::Abs([double]$s.viewport_w - 1280.0) -le 6.0) -and
        ([Math]::Abs([double]$s.viewport_h - 800.0) -le 6.0)
    } 4000
    [void](Click-Action $snap 'ThemeSwatch:0')
    $snap = Wait-InspectCondition "Restore Twilight Slate" { param($s) $s.theme_id -eq 'twilight_slate' } 4000
    Record-Pass "All 5 Themes at 1280x800 + compact 1120x720 (dark & light) DISPLAYS visual craft & layout verified"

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
    try { Restore-HkcuRunRastra } catch { Write-Warning "HKCU Run restore error: $($_.Exception.Message)" }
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
