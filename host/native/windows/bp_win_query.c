#include "bp_win_private.h"
#include "bp_win_util.h"

#include <bcrypt.h>
#include <limits.h>
#include <shellapi.h>
#include <shellscalingapi.h>
#include <shlobj.h>
#include <sddl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include <wincodec.h>

BpErr bp_win_err_to_bp(DWORD err) {
    switch (err) {
    case ERROR_SUCCESS: return BP_OK;
    case ERROR_INVALID_PARAMETER:
    case ERROR_BAD_ARGUMENTS: return BP_ERR_INVALID_ARG;
    case ERROR_FILE_NOT_FOUND:
    case ERROR_PATH_NOT_FOUND: return BP_ERR_NOT_FOUND;
    case ERROR_ACCESS_DENIED: return BP_ERR_PERMISSION;
    case ERROR_NOT_SUPPORTED: return BP_ERR_UNSUPPORTED;
    case ERROR_PIPE_BUSY: return BP_ERR_IPC_BUSY;
    case ERROR_BROKEN_PIPE:
    case ERROR_PIPE_NOT_CONNECTED: return BP_ERR_IPC_DISCONNECT;
    case ERROR_TIMEOUT: return BP_ERR_IPC_BUSY;
    default: return BP_ERR_IO;
    }
}

const char *bp_win_err_code(BpErr err) {
    switch (err) {
    case BP_OK: return "BP_OK";
    case BP_ERR_INVALID_ARG: return "BP_ERR_INVALID_ARG";
    case BP_ERR_UNSUPPORTED: return "BP_ERR_UNSUPPORTED";
    case BP_ERR_NOT_FOUND: return "BP_ERR_NOT_FOUND";
    case BP_ERR_PERMISSION: return "BP_ERR_PERMISSION";
    case BP_ERR_IO: return "BP_ERR_IO";
    case BP_ERR_COMPILE_FAILED: return "BP_ERR_COMPILE_FAILED";
    case BP_ERR_DEVICE_LOST: return "BP_ERR_DEVICE_LOST";
    case BP_ERR_IPC_BUSY: return "BP_ERR_IPC_BUSY";
    case BP_ERR_IPC_DISCONNECT: return "BP_ERR_IPC_DISCONNECT";
    case BP_ERR_CANCELLED: return "BP_ERR_CANCELLED";
    case BP_ERR_TOO_LARGE: return "BP_ERR_TOO_LARGE";
    case BP_ERR_TIMEOUT: return "BP_ERR_TIMEOUT";
    case BP_ERR_INTEGRITY: return "BP_ERR_INTEGRITY";
    default: return "BP_ERR_INTERNAL";
    }
}

wchar_t *bp_win_utf8_to_wide(const char *src) {
    if (!src) return NULL;
    int need = MultiByteToWideChar(CP_UTF8, 0, src, -1, NULL, 0);
    if (need <= 0) return NULL;
    wchar_t *out = (wchar_t *)calloc((size_t)need, sizeof(wchar_t));
    if (out) MultiByteToWideChar(CP_UTF8, 0, src, -1, out, need);
    return out;
}

void bp_win_copy_cstr(char *dst, size_t cap, const char *src) {
    if (!dst || cap == 0) return;
    if (!src) src = "";
    size_t n = strlen(src);
    if (n >= cap) n = cap - 1u;
    memcpy(dst, src, n);
    dst[n] = '\0';
}

void bp_win_json_escape(char *dst, size_t cap, const char *src) {
    if (!dst || cap == 0) return;
    if (!src) src = "";
    size_t n = 0;
    for (size_t i = 0; src[i] && n + 2u < cap; i++) {
        unsigned char ch = (unsigned char)src[i];
        if (ch == '\\' || ch == '"') {
            if (n + 2u >= cap) break;
            dst[n++] = '\\'; dst[n++] = (char)ch;
        } else if (ch >= 0x20u) {
            dst[n++] = (char)ch;
        }
    }
    dst[n] = '\0';
}

static INIT_ONCE g_qpc_once = INIT_ONCE_STATIC_INIT;
static LARGE_INTEGER g_qpc_freq;
static LARGE_INTEGER g_qpc_start;

static BOOL CALLBACK bp_win_qpc_init(PINIT_ONCE once, PVOID param, PVOID *ctx) {
    (void)once; (void)param; (void)ctx;
    QueryPerformanceFrequency(&g_qpc_freq);
    QueryPerformanceCounter(&g_qpc_start);
    return TRUE;
}

uint64_t bp_win_now_us(void) {
    InitOnceExecuteOnce(&g_qpc_once, bp_win_qpc_init, NULL, NULL);
    LARGE_INTEGER now;
    QueryPerformanceCounter(&now);
    uint64_t freq = g_qpc_freq.QuadPart > 0 ? (uint64_t)g_qpc_freq.QuadPart : 1u;
    uint64_t delta = now.QuadPart >= g_qpc_start.QuadPart ? (uint64_t)(now.QuadPart - g_qpc_start.QuadPart) : 0u;
    return 1ULL + (delta / freq) * 1000000ULL + ((delta % freq) * 1000000ULL) / freq;
}

uint64_t bp_win_process_start_us(HANDLE process) {
    FILETIME created, exited, kernel, user;
    if (!GetProcessTimes(process, &created, &exited, &kernel, &user)) return 0;
    ULARGE_INTEGER value = { .LowPart = created.dwLowDateTime, .HighPart = created.dwHighDateTime };
    const uint64_t epoch = 116444736000000000ULL;
    return value.QuadPart < epoch ? 0u : (uint64_t)((value.QuadPart - epoch) / 10u);
}

BpErr bp_win_default_pipe_path(char *out, size_t cap) {
    if (!out || cap < 64) return BP_ERR_INVALID_ARG;
    HANDLE token = NULL;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return bp_win_err_to_bp(GetLastError());
    DWORD bytes = 0;
    GetTokenInformation(token, TokenUser, NULL, 0, &bytes);
    if (!bytes) { CloseHandle(token); return BP_ERR_INTERNAL; }
    TOKEN_USER *user = (TOKEN_USER *)malloc(bytes);
    if (!user) { CloseHandle(token); return BP_ERR_INTERNAL; }
    BOOL ok = GetTokenInformation(token, TokenUser, user, bytes, &bytes);
    CloseHandle(token);
    if (!ok) { free(user); return bp_win_err_to_bp(GetLastError()); }
    LPWSTR sid = NULL;
    if (!ConvertSidToStringSidW(user->User.Sid, &sid)) { free(user); return bp_win_err_to_bp(GetLastError()); }
    wchar_t wide[256];
    int n = swprintf(wide, 256, L"\\\\.\\pipe\\rastra-%ls", sid);
    LocalFree(sid);
    free(user);
    if (n < 0) return BP_ERR_INVALID_ARG;
    char *utf8 = (char *)calloc(cap, 1);
    if (!utf8) return BP_ERR_INTERNAL;
    if (!WideCharToMultiByte(CP_UTF8, 0, wide, -1, utf8, (int)cap, NULL, NULL)) {
        free(utf8);
        return BP_ERR_IO;
    }
    memcpy(out, utf8, strlen(utf8) + 1u);
    free(utf8);
    return BP_OK;
}

BpErr bp_win_default_lock_path(char *out, size_t cap) {
    if (!out || cap == 0) return BP_ERR_INVALID_ARG;
    wchar_t wide[BP_WIN_MAX_PATH];
    DWORD n = GetEnvironmentVariableW(L"APPDATA", wide, BP_WIN_MAX_PATH);
    if (!n || n >= BP_WIN_MAX_PATH) return BP_ERR_NOT_FOUND;
    wchar_t full[BP_WIN_MAX_PATH];
    if (swprintf(full, BP_WIN_MAX_PATH, L"%ls\\Rastra\\daemon.lock", wide) < 0) return BP_ERR_INVALID_ARG;
    int bytes = WideCharToMultiByte(CP_UTF8, 0, full, -1, out, (int)cap, NULL, NULL);
    return bytes > 0 ? BP_OK : BP_ERR_INVALID_ARG;
}

static void bp_win_monitor_path(BpWinMonitorList *list, const wchar_t *device) {
    for (int32_t i = 0; i < list->count; i++) {
        wchar_t expected[32];
        MultiByteToWideChar(CP_UTF8, 0, list->items[i].name, -1, expected, 32);
        if (_wcsicmp(expected, device) != 0) continue;
        UINT path_count = 0, mode_count = 0;
        DISPLAYCONFIG_PATH_INFO *paths = NULL;
        DISPLAYCONFIG_MODE_INFO *modes = NULL;
        LONG qr = ERROR_GEN_FAILURE;
        for (int attempt = 0; attempt < 3; attempt++) {
            free(paths); free(modes); paths = NULL; modes = NULL;
            if (GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &path_count, &mode_count) != ERROR_SUCCESS) break;
            paths = (DISPLAYCONFIG_PATH_INFO *)calloc(path_count ? path_count : 1u, sizeof(*paths));
            modes = (DISPLAYCONFIG_MODE_INFO *)calloc(mode_count ? mode_count : 1u, sizeof(*modes));
            if (!paths || !modes) { qr = ERROR_OUTOFMEMORY; break; }
            qr = QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &path_count, paths, &mode_count, modes, NULL);
            if (qr != ERROR_INSUFFICIENT_BUFFER) break;
        }
        if (qr != ERROR_SUCCESS) { free(paths); free(modes); return; }
        for (UINT p = 0; qr == ERROR_SUCCESS && p < path_count; p++) {
            UINT idx = paths[p].sourceInfo.modeInfoIdx;
            if (idx >= mode_count || modes[idx].infoType != DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE) continue;
            DISPLAYCONFIG_SOURCE_MODE source_mode = modes[idx].sourceMode;
            POINTL pos = source_mode.position;
            if (pos.x != list->items[i].x || pos.y != list->items[i].y) continue;
            DISPLAYCONFIG_TARGET_DEVICE_NAME name = { .header = {
                .type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                .size = sizeof(name), .adapterId = paths[p].targetInfo.adapterId,
                .id = paths[p].targetInfo.id } };
            if (DisplayConfigGetDeviceInfo(&name.header) == ERROR_SUCCESS && name.monitorDevicePath[0]) {
                int bytes = WideCharToMultiByte(CP_UTF8, 0, name.monitorDevicePath, -1, NULL, 0, NULL, NULL);
                if (bytes > 0 && bytes < 128) {
                    WideCharToMultiByte(CP_UTF8, 0, name.monitorDevicePath, -1,
                        list->items[i].display_id, 128, NULL, NULL);
                } else {
                    BCRYPT_HASH_HANDLE hash = NULL;
                    BYTE digest[32];
                    if (bp_win_dll_ready(L"bcrypt.dll") &&
                        BCryptCreateHash(BCRYPT_SHA256_ALG_HANDLE, &hash, NULL, 0, NULL, 0, 0) >= 0) {
                        if (BCryptHashData(hash, (PUCHAR)name.monitorDevicePath,
                            (ULONG)(wcslen(name.monitorDevicePath) * sizeof(wchar_t)), 0) >= 0 &&
                            BCryptFinishHash(hash, digest, sizeof(digest), 0) >= 0) {
                            for (int d = 0; d < 32; d++) snprintf(list->items[i].display_id + d * 2, 3, "%02x", digest[d]);
                        }
                        BCryptDestroyHash(hash);
                    }
                }
            }
            break;
        }
        free(paths);
        free(modes);
        return;
    }
}

static BOOL CALLBACK bp_win_enum_monitor(HMONITOR hmon, HDC hdc, LPRECT rect, LPARAM param) {
    (void)hdc; (void)rect;
    BpWinMonitorList *list = (BpWinMonitorList *)param;
    if (list->count >= BP_WIN_MAX_MONITORS) return FALSE;
    MONITORINFOEXW mi = { .cbSize = sizeof(mi) };
    if (!GetMonitorInfoW(hmon, (MONITORINFO *)&mi)) return TRUE;
    UINT dx = 96, dy = 96;
    GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &dx, &dy);
    BpMonitorInfo *dst = &list->items[list->count++];
    *dst = (BpMonitorInfo){ .index = list->count - 1, .x = mi.rcMonitor.left, .y = mi.rcMonitor.top,
        .width = mi.rcMonitor.right - mi.rcMonitor.left, .height = mi.rcMonitor.bottom - mi.rcMonitor.top,
        .scale_milli = (int32_t)((dx * 1000u) / 96u), .is_primary = (mi.dwFlags & MONITORINFOF_PRIMARY) != 0 };
    WideCharToMultiByte(CP_UTF8, 0, mi.szDevice, -1, dst->name, 128, NULL, NULL);
    WideCharToMultiByte(CP_UTF8, 0, mi.szDevice, -1, dst->display_id, 128, NULL, NULL);
    return TRUE;
}

void bp_win_collect_monitors(BpWinMonitorList *out) {
    if (!out) return;
    ZeroMemory(out, sizeof(*out));
    DPI_AWARENESS_CONTEXT prev = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    EnumDisplayMonitors(NULL, NULL, bp_win_enum_monitor, (LPARAM)out);
    for (int32_t i = 0; i < out->count; i++) {
        wchar_t device[32];
        MultiByteToWideChar(CP_UTF8, 0, out->items[i].name, -1, device, 32);
        bp_win_monitor_path(out, device);
    }
    if (prev) SetThreadDpiAwarenessContext(prev);
}

uint64_t bp_host_caps(void) {
    uint64_t caps = BP_CAP_LIVE_SHADERS | BP_CAP_VIDEO_LOOP | BP_CAP_GPU_COMPOSITOR |
           BP_CAP_IPC_NATIVE | BP_CAP_OFFSCREEN_GPU | BP_CAP_PREVIEW_RGBA |
           BP_CAP_SCALED_DECODE | BP_CAP_HTTP_STREAM | BP_CAP_FILE_DIALOG | BP_CAP_TRAY | BP_CAP_TRANSITION;
    if (bp_win_web_available()) caps |= BP_CAP_WEBVIEW;
    return caps;
}
int32_t bp_host_platform_os(void) { return BP_OS_WINDOWS; }
int32_t bp_host_monitor_count(void) { BpWinMonitorList list; bp_win_collect_monitors(&list); return list.count; }
BpErr bp_host_monitor_info(int32_t index, BpMonitorInfo *out) {
    if (!out || index < 0) return BP_ERR_INVALID_ARG;
    BpWinMonitorList list; bp_win_collect_monitors(&list);
    if (index >= list.count) return BP_ERR_NOT_FOUND;
    *out = list.items[index];
    return BP_OK;
}

int32_t bp_host_is_fullscreen_active(void) {
    if (bp_win_exclusive_fullscreen_active()) return 1;
    return bp_win_window_covers_monitor(GetForegroundWindow(), NULL, NULL) ? 1 : 0;
}
int32_t bp_host_is_on_battery(void) {
    SYSTEM_POWER_STATUS s;
    return GetSystemPowerStatus(&s) && s.ACLineStatus == 0;
}
int32_t bp_host_is_low_power_mode(void) {
    SYSTEM_POWER_STATUS s;
    return GetSystemPowerStatus(&s) && s.SystemStatusFlag == 1;
}
int32_t bp_host_current_exe_path(uint8_t *out, size_t cap) {
    if (!out || cap < 2u || cap > (size_t)INT_MAX) {
        if (out && cap) out[0] = 0;
        return BP_ERR_INVALID_ARG;
    }
    out[0] = 0;
    wchar_t path[BP_WIN_MAX_PATH];
    DWORD n = GetModuleFileNameW(NULL, path, BP_WIN_MAX_PATH);
    if (!n || n >= BP_WIN_MAX_PATH) return BP_ERR_IO;
    int needed = WideCharToMultiByte(CP_UTF8, 0, path, (int)n, NULL, 0, NULL, NULL);
    if (needed <= 0) return BP_ERR_IO;
    if ((size_t)needed + 1u > cap) return BP_ERR_TOO_LARGE;
    int dst_cap = (cap - 1u) > (size_t)INT_MAX ? INT_MAX : (int)(cap - 1u);
    int bytes = WideCharToMultiByte(CP_UTF8, 0, path, (int)n, (char *)out, dst_cap, NULL, NULL);
    if (bytes <= 0 || (size_t)bytes >= cap) {
        out[0] = 0;
        return BP_ERR_IO;
    }
    out[bytes] = 0;
    return bytes;
}

BpErr bp_host_save_rgba_png(const uint8_t *rgba, size_t len, int32_t width, int32_t height, const char *path) {
    if (!rgba || !path || width <= 0 || height <= 0 ||
        (UINT)width > BP_WIN_MAX_TEXTURE_DIM || (UINT)height > BP_WIN_MAX_TEXTURE_DIM) return BP_ERR_INVALID_ARG;
    size_t row = (size_t)width * 4u;
    if ((size_t)height > SIZE_MAX / row || len < row * (size_t)height) return BP_ERR_INVALID_ARG;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool uninit = SUCCEEDED(hr);
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) return BP_ERR_IO;
    IWICImagingFactory *factory = NULL;
    hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
        &IID_IWICImagingFactory, (void **)&factory);
    BpErr result = BP_ERR_IO;
    IWICStream *stream = NULL; IWICBitmapEncoder *encoder = NULL; IWICBitmapFrameEncode *frame = NULL;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (factory && wide && SUCCEEDED(IWICImagingFactory_CreateStream(factory, &stream)) &&
        SUCCEEDED(IWICStream_InitializeFromFilename(stream, wide, GENERIC_WRITE)) &&
        SUCCEEDED(IWICImagingFactory_CreateEncoder(factory, &GUID_ContainerFormatPng, NULL, &encoder)) &&
        SUCCEEDED(IWICBitmapEncoder_Initialize(encoder, (IStream *)stream, WICBitmapEncoderNoCache)) &&
        SUCCEEDED(IWICBitmapEncoder_CreateNewFrame(encoder, &frame, NULL)) &&
        SUCCEEDED(IWICBitmapFrameEncode_Initialize(frame, NULL)) &&
        SUCCEEDED(IWICBitmapFrameEncode_SetSize(frame, (UINT)width, (UINT)height))) {
        WICPixelFormatGUID actual = GUID_WICPixelFormat32bppRGBA;
        uint8_t *converted = NULL;
        const uint8_t *pixels = rgba;
        bool format_ok = SUCCEEDED(IWICBitmapFrameEncode_SetPixelFormat(frame, &actual));
        if (format_ok && IsEqualGUID(&actual, &GUID_WICPixelFormat32bppBGRA)) {
            size_t bytes = row * (size_t)height;
            converted = (uint8_t *)malloc(bytes);
            if (!converted) { result = BP_ERR_INTERNAL; pixels = NULL; }
            else {
                for (size_t i = 0; i < bytes; i += 4u) {
                    converted[i] = rgba[i + 2u]; converted[i + 1u] = rgba[i + 1u];
                    converted[i + 2u] = rgba[i]; converted[i + 3u] = rgba[i + 3u];
                }
                pixels = converted;
            }
        } else if (format_ok && !IsEqualGUID(&actual, &GUID_WICPixelFormat32bppRGBA)) {
            format_ok = false;
        }
        bool wrote = format_ok && pixels &&
            SUCCEEDED(IWICBitmapFrameEncode_WritePixels(frame, (UINT)height, (UINT)row,
                (UINT)(row * (size_t)height), (BYTE *)pixels));
        free(converted);
        if (wrote && SUCCEEDED(IWICBitmapFrameEncode_Commit(frame)) &&
            SUCCEEDED(IWICBitmapEncoder_Commit(encoder))) result = BP_OK;
    }
    if (frame) IWICBitmapFrameEncode_Release(frame);
    if (encoder) IWICBitmapEncoder_Release(encoder);
    if (stream) IWICStream_Release(stream);
    if (factory) IWICImagingFactory_Release(factory);
    free(wide);
    if (uninit) CoUninitialize();
    return result;
}
bool bp_win_write_png_rgba(const uint8_t *rgba, int32_t width, int32_t height, const char *path) {
    return bp_host_save_rgba_png(rgba, (size_t)width * height * 4u, width, height, path) == BP_OK;
}
