#include "bp_win_private.h"
#include <shellapi.h>
#include <shlobj.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_TRAY_ID 0x4250u
#define BP_TRAY_RETRY_TIMER 0x4251u
#define BP_TRAY_MSG (WM_APP + 1u)
#define BP_TRAY_SET_MSG (WM_APP + 2u)
static UINT g_taskbar_message;
static volatile LONG g_tray_staged = 1;
static bool g_tray_icon_added;
static int g_tray_retry_left;

bool bp_win_tray_should_enable(void) { return InterlockedCompareExchange(&g_tray_staged, 0, 0) != 0; }

static void bp_tray_launch_studio(HWND hwnd, const BpWinDaemon *owner) {
    uint8_t exe[BP_WIN_MAX_PATH];
    int64_t pid = 0;
    int32_t exe_len = bp_host_current_exe_path(exe, sizeof(exe));
    BpErr launch = exe_len > 0 ? BP_OK : (exe_len < 0 ? (BpErr)exe_len : BP_ERR_IO);
    if (launch == BP_OK) {
        if (owner && owner->pipe_path[0] != '\0') {
            char args[512];
            int alen = snprintf(args, sizeof(args), "gui%c--socket%c%s", 0, 0, owner->pipe_path);
            if (alen <= 0 || (size_t)alen >= sizeof(args)) launch = BP_ERR_TOO_LARGE;
            else launch = bp_host_spawn_detached((char *)exe, args, (size_t)alen + 1u, &pid);
        } else {
            static const char gui_arg[] = "gui";
            launch = bp_host_spawn_detached((char *)exe, gui_arg, sizeof(gui_arg), &pid);
        }
    }
    if (launch != BP_OK) {
        MessageBoxW(hwnd, L"Failed to launch Rastra Studio.", L"Rastra", MB_OK | MB_ICONERROR);
    }
}

// The daemon runs in an MTA. Own the modal picker on a separate STA and
// send the selection over IPC without retaining a pointer to daemon state.
static volatile LONG g_picker_open;
static DWORD WINAPI bp_tray_picker(void *arg) {
    char *pipe_path = arg;
    char path[BP_WIN_MAX_PATH];
    BpErr err = bp_host_open_file_dialog("Open Rastra Wallpaper",
        "png,jpg,jpeg,webp,bmp,mp4,mov,mkv,webm,bp-scene.json,html,htm", path, sizeof(path));
    if (err == BP_OK) {
        char escaped[2 * BP_WIN_MAX_PATH + 1], request[2 * BP_WIN_MAX_PATH + 64];
        bp_win_json_escape(escaped, sizeof(escaped), path);
        int n = snprintf(request, sizeof(request), "{\"v\":1,\"id\":1,\"cmd\":\"apply\",\"target\":\"%s\"}", escaped);
        uint8_t response[1024]; size_t len = 0;
        if (n <= 0 || (size_t)n >= sizeof(request)) err = BP_ERR_TOO_LARGE;
        else err = bp_host_ipc_request(pipe_path, (const uint8_t *)request, (size_t)n,
            response, sizeof(response) - 1, &len);
        if (err == BP_OK) {
            response[len] = 0;
            bool ok = false;
            if (!bp_json_bool((const char *)response, "ok", &ok) || !ok) {
                fprintf(stderr, "rastra: tray apply rejected: %s\n", (const char *)response);
                err = BP_ERR_IO;
            }
        }
    }
    free(pipe_path);
    if (err != BP_OK && err != BP_ERR_CANCELLED)
        MessageBoxW(NULL, L"Failed to open wallpaper.", L"Rastra", MB_OK | MB_ICONERROR);
    InterlockedExchange(&g_picker_open, 0);
    return 0;
}

static void bp_tray_open_wallpaper(BpWinDaemon *owner) {
    if (InterlockedCompareExchange(&g_picker_open, 1, 0)) return;
    char *path = _strdup(owner->pipe_path);
    HANDLE thread = path ? CreateThread(NULL, 0, bp_tray_picker, path, 0, NULL) : NULL;
    if (thread) {
        if (!CloseHandle(thread)) fprintf(stderr, "rastra: picker handle close failed: %lu\n", GetLastError());
    } else {
        if (path) fprintf(stderr, "rastra: picker thread create failed: %lu\n", (unsigned long)GetLastError());
        free(path);
        InterlockedExchange(&g_picker_open, 0);
        MessageBoxW(owner->supervisor, L"Failed to start wallpaper picker.", L"Rastra", MB_OK | MB_ICONERROR);
    }
}

static bool bp_tray_notify(UINT action, NOTIFYICONDATAW *data) {
    if (!bp_win_dll_ready(L"shell32.dll")) return false;
    if (Shell_NotifyIconW(action, data)) return true;
    fprintf(stderr, "rastra: tray notification %u failed: %lu\n", action, GetLastError());
    return false;
}

static bool bp_tray_add(HWND supervisor) {
    NOTIFYICONDATAW nid = {0};
    nid.cbSize = sizeof(nid); nid.hWnd = supervisor; nid.uID = BP_TRAY_ID;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_APP + 1u;
    nid.hIcon = LoadIconW(GetModuleHandleW(NULL), MAKEINTRESOURCEW(1));
    if (!nid.hIcon) nid.hIcon = LoadIconW(NULL, IDI_APPLICATION);
    wcscpy_s(nid.szTip, 128, L"Rastra");
    if (!bp_tray_notify(NIM_ADD, &nid)) return false;
    g_tray_icon_added = true;
    nid.uVersion = NOTIFYICON_VERSION_4;
    if (bp_tray_notify(NIM_SETVERSION, &nid)) return true;
    nid.uVersion = 0;
    if (bp_tray_notify(NIM_DELETE, &nid)) g_tray_icon_added = false;
    else fprintf(stderr, "rastra: tray rollback failed: %lu\n", GetLastError());
    return false;
}

static BOOL CALLBACK bp_tray_find_daemon(HWND hwnd, LPARAM param);

static LRESULT CALLBACK bp_tray_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDaemon *owner = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (msg == BP_TRAY_SET_MSG && owner) {
        return (LRESULT)bp_win_tray_set(owner, wp != 0);
    }
    if (msg == WM_TIMER && wp == BP_TRAY_RETRY_TIMER) {
        if (!owner || !owner->tray_enabled || bp_tray_add(hwnd) || --g_tray_retry_left <= 0)
            KillTimer(hwnd, BP_TRAY_RETRY_TIMER);
        return 0;
    }
    if (g_taskbar_message && msg == g_taskbar_message) {
        if (owner && owner->tray_enabled && !bp_tray_add(hwnd)) {
            g_tray_retry_left = 10;
            if (!SetTimer(hwnd, BP_TRAY_RETRY_TIMER, 500u, NULL))
                fprintf(stderr, "rastra: tray retry timer failed: %lu\n", (unsigned long)GetLastError());
        }
        if (owner && owner->supervisor_proc) return CallWindowProcW(owner->supervisor_proc, hwnd, msg, wp, lp);
        return 0;
    }
    if (msg != BP_TRAY_MSG) {
        if (owner && owner->supervisor_proc) return CallWindowProcW(owner->supervisor_proc, hwnd, msg, wp, lp);
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    WORD ev = LOWORD(lp);
    if (ev == WM_CONTEXTMENU || ev == (NIN_SELECT | NINF_KEY)) {
        HMENU menu = CreatePopupMenu();
        if (!menu) return 0;
        AppendMenuW(menu, MF_STRING, 1, L"Open Studio");
        AppendMenuW(menu, MF_STRING, 4, L"Open Wallpaper...");
        AppendMenuW(menu, MF_STRING | (owner && owner->manual_paused ? MF_CHECKED : 0), 2, L"Pause");
        AppendMenuW(menu, MF_SEPARATOR, 0, NULL);
        AppendMenuW(menu, MF_STRING, 3, L"Quit Rastra");
        POINT pt = {0};
        bool got_pt = (ev != (NIN_SELECT | NINF_KEY)) && GetCursorPos(&pt);
        if (!got_pt) {
            NOTIFYICONIDENTIFIER nii = { .cbSize = sizeof(nii), .hWnd = hwnd, .uID = BP_TRAY_ID };
            RECT rc = {0};
            if (bp_win_dll_ready(L"shell32.dll") && SUCCEEDED(Shell_NotifyIconGetRect(&nii, &rc))) {
                pt.x = (rc.left + rc.right) / 2; pt.y = (rc.top + rc.bottom) / 2;
            } else (void)GetCursorPos(&pt);
        }
        SetForegroundWindow(hwnd);
        UINT command = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, hwnd, NULL);
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if (command == 1) bp_tray_launch_studio(hwnd, owner);
        else if (command == 4 && owner) bp_tray_open_wallpaper(owner);
        else if (command == 2 && owner) {
            owner->manual_paused = !owner->manual_paused;
            bp_win_daemon_refresh_pause(owner);
            SetEvent(owner->wake_event);
        } else if (command == 3) {
            if (owner) { owner->stopping = true; SetEvent(owner->wake_event); }
            else PostQuitMessage(0);
        }
        return 0;
    }
    if (ev == WM_LBUTTONDBLCLK) bp_tray_launch_studio(hwnd, owner);
    return 0;
}

BpErr bp_win_tray_set(BpWinDaemon *daemon, bool enabled) {
    if (!daemon || !daemon->supervisor || !IsWindow(daemon->supervisor)) return BP_ERR_INVALID_ARG;
    if (!enabled) {
        KillTimer(daemon->supervisor, BP_TRAY_RETRY_TIMER);
        if (!daemon->tray_enabled && !g_tray_icon_added) return BP_OK;
        NOTIFYICONDATAW nid = {0};
        nid.cbSize = sizeof(nid);
        nid.hWnd = daemon->supervisor;
        nid.uID = BP_TRAY_ID;
        bool del_ok = bp_tray_notify(NIM_DELETE, &nid);
        g_tray_icon_added = false;
        daemon->tray_enabled = false;
        if (daemon->supervisor_proc) {
            SetLastError(0);
            if (SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)daemon->supervisor_proc) ||
                GetLastError() == 0) daemon->supervisor_proc = NULL;
            else fprintf(stderr, "rastra: tray unsubclass failed: %lu\n", (unsigned long)GetLastError());
        }
        return del_ok ? BP_OK : BP_ERR_IO;
    }
    if (daemon->tray_enabled) return BP_OK;
    g_taskbar_message = RegisterWindowMessageW(L"TaskbarCreated");
    if (!g_taskbar_message) {
        fprintf(stderr, "rastra: RegisterWindowMessage failed: %lu\n", (unsigned long)GetLastError());
        return BP_ERR_IO;
    }
    WNDPROC current = (WNDPROC)GetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC);
    if (!daemon->supervisor_proc && current != bp_tray_proc) daemon->supervisor_proc = current;
    if (current != bp_tray_proc) {
        SetLastError(0);
        if (!SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)bp_tray_proc) &&
            GetLastError() != 0) {
            fprintf(stderr, "rastra: tray subclass failed: %lu\n", (unsigned long)GetLastError());
            return BP_ERR_IO;
        }
    }
    if (bp_tray_add(daemon->supervisor)) {
        daemon->tray_enabled = true;
        return BP_OK;
    }
    if (daemon->supervisor_proc) {
        SetLastError(0);
        if (!SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)daemon->supervisor_proc) &&
            GetLastError() != 0) {
            fprintf(stderr, "rastra: tray subclass rollback failed: %lu\n", GetLastError());
        } else {
            daemon->supervisor_proc = NULL;
        }
    }
    return BP_ERR_IO;
}

void bp_win_tray_destroy(BpWinDaemon *daemon) {
    if (!daemon || !daemon->supervisor) return;
    KillTimer(daemon->supervisor, BP_TRAY_RETRY_TIMER);
    if (daemon->tray_enabled || g_tray_icon_added) {
        NOTIFYICONDATAW nid = {0};
        nid.cbSize = sizeof(nid);
        nid.hWnd = daemon->supervisor;
        nid.uID = BP_TRAY_ID;
        if (bp_tray_notify(NIM_DELETE, &nid)) g_tray_icon_added = false;
        else fprintf(stderr, "rastra: tray cleanup failed: %lu\n", GetLastError());
    }
    daemon->tray_enabled = false;
    if (daemon->supervisor_proc) {
        SetLastError(0);
        if (SetWindowLongPtrW(daemon->supervisor, GWLP_WNDPROC, (LONG_PTR)daemon->supervisor_proc) ||
            GetLastError() == 0) daemon->supervisor_proc = NULL;
        else fprintf(stderr, "rastra: tray destroy unsubclass failed: %lu\n", (unsigned long)GetLastError());
    }
}

BpErr bp_host_daemon_set_tray_enabled(int32_t enabled) {
    InterlockedExchange(&g_tray_staged, enabled ? 1 : 0);
    BpWinDaemon *daemon = NULL;
    EnumWindows(bp_tray_find_daemon, (LPARAM)&daemon);
    if (!daemon || !daemon->supervisor) return BP_OK;
    DWORD owner_tid = GetWindowThreadProcessId(daemon->supervisor, NULL);
    if (owner_tid && owner_tid != GetCurrentThreadId()) {
        DWORD_PTR rc = (DWORD_PTR)BP_ERR_IPC_BUSY;
        if (!SendMessageTimeoutW(daemon->supervisor, BP_TRAY_SET_MSG,
            enabled ? 1u : 0u, 0, SMTO_NORMAL, 2000u, &rc)) {
            fprintf(stderr, "rastra: tray set message failed: %lu\n", (unsigned long)GetLastError());
            return BP_ERR_IPC_BUSY;
        }
        return (BpErr)rc;
    }
    return bp_win_tray_set(daemon, enabled != 0);
}

static BOOL CALLBACK bp_tray_find_daemon(HWND hwnd, LPARAM param) {
    wchar_t name[64] = {0};
    GetClassNameW(hwnd, name, 64);
    DWORD pid = 0;
    GetWindowThreadProcessId(hwnd, &pid);
    if (pid != GetCurrentProcessId() || wcscmp(name, L"RastraSupervisor")) return TRUE;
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
            if ((!i || extensions_csv[i - 1] == ',') && !strncmp(extensions_csv + i, "bp-scene.json", 13) &&
                (!extensions_csv[i + 13] || extensions_csv[i + 13] == ',')) {
                i += 12;
                continue;
            }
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
        COMDLG_FILTERSPEC spec[2] = {{L"Rastra Files", pattern}, {L"All Files", L"*.*"}};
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
