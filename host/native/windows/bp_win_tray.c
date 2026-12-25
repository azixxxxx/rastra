#include "bp_win_internal.h"
#include <shellapi.h>
#include <shlobj.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_TRAY_ID 0x4250u
static UINT g_taskbar_message;
static volatile LONG g_tray_staged = 1;

bool bp_win_tray_should_enable(void) { return InterlockedCompareExchange(&g_tray_staged, 0, 0) != 0; }

static void bp_tray_launch_studio(HWND hwnd) {
    uint8_t exe[BP_WIN_MAX_PATH]; int64_t pid = 0;
    BpErr launch = bp_host_current_exe_path(exe, sizeof(exe));
    const char args[] = "gui\0";
    if (launch >= 0) launch = bp_host_spawn_detached((char *)exe, args, sizeof(args), &pid);
    if (launch != BP_OK) MessageBoxW(hwnd, L"Failed to launch Bloodpaper Studio.", L"Bloodpaper", MB_OK | MB_ICONERROR);
}

static bool bp_tray_notify(UINT action, NOTIFYICONDATAW *data) {
    if (Shell_NotifyIconW(action, data)) return true;
    fprintf(stderr, "bloodpaper: tray notification %u failed: %lu\n", action, GetLastError());
    return false;
}

static bool bp_tray_add(HWND supervisor) {
    NOTIFYICONDATAW nid = {0};
    nid.cbSize = sizeof(nid); nid.hWnd = supervisor; nid.uID = BP_TRAY_ID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_APP + 1u;
    nid.hIcon = LoadIconW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(1));
    if (!nid.hIcon) nid.hIcon = LoadIconW(NULL, IDI_APPLICATION);
    wcscpy_s(nid.szTip, 128, L"Bloodpaper");
    if (!bp_tray_notify(NIM_ADD, &nid)) return false;
    nid.uVersion = NOTIFYICON_VERSION_4;
    if (bp_tray_notify(NIM_SETVERSION, &nid)) return true;
    nid.uVersion = 0;
    if (!bp_tray_notify(NIM_DELETE, &nid)) fprintf(stderr, "bloodpaper: tray rollback failed: %lu\n", GetLastError());
    return false;
}

static BOOL CALLBACK bp_tray_find_daemon(HWND hwnd, LPARAM param);

static LRESULT CALLBACK bp_tray_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDaemon *owner = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (g_taskbar_message && msg == g_taskbar_message) {
        bp_tray_add(hwnd);
        if (owner && owner->supervisor_proc) return CallWindowProcW(owner->supervisor_proc, hwnd, msg, wp, lp);
        return 0;
    }
    if (msg != WM_APP + 1u) {
        if (owner && owner->supervisor_proc) return CallWindowProcW(owner->supervisor_proc, hwnd, msg, wp, lp);
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    if (LOWORD(lp) == WM_RBUTTONUP || LOWORD(lp) == WM_CONTEXTMENU) {
        HMENU menu = CreatePopupMenu();
        if (!menu) return 0;
        AppendMenuW(menu, MF_STRING, 1, L"Open Studio");
        AppendMenuW(menu, MF_STRING | (owner && owner->manual_paused ? MF_CHECKED : 0), 2, L"Pause");
        AppendMenuW(menu, MF_SEPARATOR, 0, NULL);
        AppendMenuW(menu, MF_STRING, 3, L"Quit Bloodpaper");
        POINT pt; GetCursorPos(&pt); SetForegroundWindow(hwnd);
        UINT command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, NULL);
        DestroyMenu(menu);
        if (command == 1) bp_tray_launch_studio(hwnd);
        else if (command == 2 && owner) {
            owner->manual_paused = !owner->manual_paused;
            bp_win_daemon_refresh_pause(owner);
            SetEvent(owner->wake_event);
        } else if (command == 3) {
            if (owner) { owner->stopping = true; SetEvent(owner->wake_event); }
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
        return 0;
    }
    if (LOWORD(lp) == WM_LBUTTONDBLCLK) bp_tray_launch_studio(hwnd);
    return 0;
}

BpErr bp_win_tray_set(BpWinDaemon *daemon, bool enabled) {
    if (!daemon || !daemon->supervisor || !IsWindow(daemon->supervisor)) return BP_ERR_INVALID_ARG;
    if (!enabled) {
        NOTIFYICONDATAW nid = {0}; nid.cbSize = sizeof(nid); nid.hWnd = daemon->supervisor; nid.uID = BP_TRAY_ID;
        if (daemon->tray_enabled && !bp_tray_notify(NIM_DELETE, &nid)) return BP_ERR_IO;
        if (daemon->supervisor_proc) SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)daemon->supervisor_proc);
        daemon->supervisor_proc = NULL;
        return BP_OK;
    }
    g_taskbar_message = RegisterWindowMessageW(L"TaskbarCreated");
    if (!g_taskbar_message) return BP_ERR_IO;
    if (!daemon->supervisor_proc) daemon->supervisor_proc = (WNDPROC)GetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC);
    if (!SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)bp_tray_proc)) return BP_ERR_IO;
    return bp_tray_add(daemon->supervisor) ? BP_OK : BP_ERR_IO;
}

void bp_win_tray_destroy(BpWinDaemon *daemon) {
    if (!daemon || !daemon->supervisor || !daemon->tray_enabled) return;
    NOTIFYICONDATAW nid = {0}; nid.cbSize = sizeof(nid); nid.hWnd = daemon->supervisor; nid.uID = BP_TRAY_ID;
    if (!bp_tray_notify(NIM_DELETE, &nid)) fprintf(stderr, "bloodpaper: tray cleanup failed: %lu\n", GetLastError());
}

BpErr bp_host_daemon_set_tray_enabled(int32_t enabled) {
    InterlockedExchange(&g_tray_staged, enabled ? 1 : 0);
    BpWinDaemon *daemon = NULL;
    EnumWindows(bp_tray_find_daemon, (LPARAM)&daemon);
    if (!daemon) return BP_OK;
    BpErr err = bp_win_tray_set(daemon, enabled != 0);
    if (err == BP_OK) daemon->tray_enabled = enabled != 0;
    return err;
}

static BOOL CALLBACK bp_tray_find_daemon(HWND hwnd, LPARAM param) {
    wchar_t name[64] = {0};
    GetClassNameW(hwnd, name, 64);
    if (wcscmp(name, L"BloodpaperSupervisor")) return TRUE;
    *(BpWinDaemon **)param = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    return FALSE;
}

BpErr bp_host_open_file_dialog(const char *title, const char *extensions_csv,
    char *out_path, size_t out_cap) {
    if (!out_path || !out_cap) return BP_ERR_INVALID_ARG;
    out_path[0] = '\0';
    if (extensions_csv && *extensions_csv) {
        size_t len = strlen(extensions_csv);
        if (extensions_csv[len - 1] == ',') return BP_ERR_INVALID_ARG;
        for (size_t i = 0; i < len; i++) {
            unsigned char ch = (unsigned char)extensions_csv[i];
            bool token = (ch >= 'A' && ch <= 'Z') || (ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9');
            if (!token && ch != ',') return BP_ERR_INVALID_ARG;
            if (ch == ',' && (!i || extensions_csv[i - 1] == ',')) return BP_ERR_INVALID_ARG;
        }
    }
    HRESULT ci = CoInitializeEx(NULL, COINIT_APARTMENTTHREADED);
    bool uninit = SUCCEEDED(ci);
    if (ci == RPC_E_CHANGED_MODE) return BP_ERR_UNSUPPORTED;
    if (FAILED(ci)) return BP_ERR_IO;
    IFileOpenDialog *dialog = NULL; IShellItem *item = NULL; PWSTR path = NULL;
    BpErr err = BP_ERR_IO;
    HRESULT hr = CoCreateInstance(&CLSID_FileOpenDialog, NULL, CLSCTX_INPROC_SERVER, &IID_IFileOpenDialog, (void **)&dialog);
    wchar_t *title_wide = title ? bp_win_utf8_to_wide(title) : NULL;
    wchar_t pattern[512] = L"*.*";
    if (SUCCEEDED(hr) && extensions_csv && *extensions_csv) {
        wchar_t *wide = bp_win_utf8_to_wide(extensions_csv);
        if (!wide) { free(title_wide); IFileOpenDialog_Release(dialog); if (uninit) CoUninitialize(); return BP_ERR_INVALID_ARG; }
        size_t used = 2; pattern[0] = L'*'; pattern[1] = L'.';
        for (size_t i = 0; wide[i] && used < 507u; i++) {
            if (wide[i] == L',') { pattern[used++] = L';'; pattern[used++] = L'*'; pattern[used++] = L'.'; }
            else pattern[used++] = wide[i];
        }
        pattern[used] = 0; free(wide);
    }
    if (SUCCEEDED(hr)) {
        COMDLG_FILTERSPEC spec[2] = {{L"Bloodpaper Files", pattern}, {L"All Files", L"*.*"}};
        hr = IFileOpenDialog_SetFileTypes(dialog, 2, spec);
        if (SUCCEEDED(hr)) hr = IFileOpenDialog_SetOptions(dialog, FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR);
        if (SUCCEEDED(hr) && title_wide) hr = IFileOpenDialog_SetTitle(dialog, title_wide);
        if (SUCCEEDED(hr)) hr = IFileOpenDialog_Show(dialog, NULL);
    }
    free(title_wide);
    if (hr == HRESULT_FROM_WIN32(ERROR_CANCELLED)) err = BP_ERR_CANCELLED;
    else if (SUCCEEDED(hr)) {
        hr = IFileOpenDialog_GetResult(dialog, &item);
        if (SUCCEEDED(hr)) hr = IShellItem_GetDisplayName(item, SIGDN_FILESYSPATH, &path);
        if (SUCCEEDED(hr)) {
            int needed = WideCharToMultiByte(CP_UTF8, 0, path, -1, NULL, 0, NULL, NULL);
            if (needed <= 0) err = BP_ERR_IO;
            else if ((size_t)needed > out_cap) err = BP_ERR_TOO_LARGE;
            else if (!WideCharToMultiByte(CP_UTF8, 0, path, -1, out_path, (int)out_cap, NULL, NULL)) err = BP_ERR_IO;
            else err = BP_OK;
        }
    }
    if (path) CoTaskMemFree(path); if (item) IShellItem_Release(item);
    if (dialog) IFileOpenDialog_Release(dialog); if (uninit) CoUninitialize();
    return err;
}

int32_t bp_host_prefers_reduced_motion(void) {
    BOOL value = FALSE;
    return SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &value, 0) && !value;
}

void bp_host_haptic_tick(void) { /* Windows deliberately has no haptic feedback API here. */ }
