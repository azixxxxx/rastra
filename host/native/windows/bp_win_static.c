#include "bp_win_private.h"
#include "bp_win_static_pixels.h"
#include "bp_win_util.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_TRAY_SET_MSG (WM_APP + 2u)
#define BP_DISPLAY_SYNC_MSG (WM_APP + 3u)
#ifndef WM_WTSSESSION_CHANGE
#define WM_WTSSESSION_CHANGE 0x02B1u
#endif
#ifndef WTS_SESSION_LOCK
#define WTS_SESSION_LOCK 0x7u
#endif
#ifndef WTS_SESSION_UNLOCK
#define WTS_SESSION_UNLOCK 0x8u
#endif
#ifndef PBT_APMRESUMEAUTOMATIC
#define PBT_APMRESUMEAUTOMATIC 0x0012u
#endif
#ifndef PBT_APMRESUMESUSPEND
#define PBT_APMRESUMESUSPEND 0x0007u
#endif

static UINT g_taskbar_created;
static HWND g_supervisor_hwnd;
static bool g_session_locked;
static const wchar_t *BP_SUPERVISOR_CLASS = L"RastraSupervisor";

bool bp_win_session_locked(void) { return g_session_locked; }

void bp_win_supervisor_sync(void) {
    if (g_supervisor_hwnd) PostMessageW(g_supervisor_hwnd, BP_DISPLAY_SYNC_MSG, 0, 0);
}

static void bp_win_wts_notify(HWND hwnd, bool enable) {
    static HMODULE mod;
    if (!hwnd) return;
    if (!mod) mod = LoadLibraryExW(L"wtsapi32.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
    if (!mod) return;
    if (enable) {
        typedef BOOL (WINAPI *RegFn)(HWND, DWORD);
        RegFn fn = (RegFn)(void *)GetProcAddress(mod, "WTSRegisterSessionNotification");
        if (fn && !fn(hwnd, 0u)) fprintf(stderr, "rastra: WTS register failed: %lu\n", GetLastError());
    } else {
        typedef BOOL (WINAPI *UnregFn)(HWND);
        UnregFn fn = (UnregFn)(void *)GetProcAddress(mod, "WTSUnRegisterSessionNotification");
        if (fn) fn(hwnd);
    }
}

static LRESULT CALLBACK bp_win_supervisor_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDaemon *daemon = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (daemon && g_taskbar_created && msg == g_taskbar_created) {
        APPBARDATA bar = { .cbSize = sizeof(bar) };
        if (bp_win_dll_ready(L"shell32.dll") && !SHAppBarMessage(ABM_GETTASKBARPOS, &bar))
            fprintf(stderr, "rastra: taskbar query failed: %lu\n", GetLastError());
        if (!bp_win_daemon_check_static_health(daemon)) daemon->need_sync = true;
        daemon->need_reattach = true;
        daemon->sync_due_us = 0;
        SetEvent(daemon->wake_event);
        return 0;
    }
    if (daemon && (msg == WM_DISPLAYCHANGE || msg == WM_DPICHANGED || msg == BP_DISPLAY_SYNC_MSG)) {
        bp_win_daemon_check_static_health(daemon);
        daemon->need_sync = true;
        daemon->need_reattach = true;
        daemon->sync_due_us = bp_win_now_us() + BP_WIN_SYNC_DEBOUNCE_US;
        SetEvent(daemon->wake_event);
        return 0;
    }
    if (daemon && msg == BP_TRAY_SET_MSG) return (LRESULT)bp_win_tray_set(daemon, wp != 0);
    if (daemon && msg == WM_POWERBROADCAST) {
        daemon->need_policy = true;
        daemon->policy_due_us = 0;
        if (wp == PBT_APMRESUMEAUTOMATIC || wp == PBT_APMRESUMESUSPEND) {
            bp_win_daemon_check_static_health(daemon);
            daemon->need_sync = true;
            daemon->need_reattach = true;
            daemon->sync_due_us = bp_win_now_us() + BP_WIN_SYNC_DEBOUNCE_US;
        }
        SetEvent(daemon->wake_event);
        return TRUE;
    }
    if (daemon && msg == WM_WTSSESSION_CHANGE) {
        if (wp == WTS_SESSION_LOCK) { g_session_locked = true; daemon->need_policy = true; daemon->policy_due_us = 0; SetEvent(daemon->wake_event); }
        else if (wp == WTS_SESSION_UNLOCK) {
            g_session_locked = false; daemon->need_policy = true; daemon->policy_due_us = 0;
            bp_win_daemon_check_static_health(daemon);
            daemon->need_sync = true; daemon->need_reattach = true;
            daemon->sync_due_us = bp_win_now_us() + BP_WIN_SYNC_DEBOUNCE_US;
            SetEvent(daemon->wake_event);
        }
        return 0;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

HWND bp_win_supervisor_create(BpWinDaemon *daemon) {
    if (!daemon) return NULL;
    g_taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    g_session_locked = false;
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = bp_win_supervisor_proc,
        .hInstance = GetModuleHandleW(NULL), .lpszClassName = BP_SUPERVISOR_CLASS };
    if (!RegisterClassExW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return NULL;
    HWND hwnd = CreateWindowExW(0, BP_SUPERVISOR_CLASS, L"Rastra", WS_OVERLAPPED,
        0, 0, 0, 0, NULL, NULL, wc.hInstance, NULL);
    if (!hwnd) return NULL;
    SetLastError(ERROR_SUCCESS);
    if (!SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)daemon) && GetLastError()) { DestroyWindow(hwnd); return NULL; }
    ShowWindow(hwnd, SW_HIDE);
    g_supervisor_hwnd = hwnd;
    bp_win_wts_notify(hwnd, true);
    return hwnd;
}

void bp_win_supervisor_destroy(HWND supervisor) {
    if (!supervisor) return;
    bp_win_wts_notify(supervisor, false);
    if (g_supervisor_hwnd == supervisor) g_supervisor_hwnd = NULL;
    g_session_locked = false;
    SetWindowLongPtrW(supervisor, GWLP_USERDATA, 0);
    DestroyWindow(supervisor);
}

BpErr bp_win_static_readback(BpWinDisplay *gpu, UINT w, UINT h, void *out_bgra) {
    if (!gpu || !gpu->rtv || !gpu->device || !gpu->context || !out_bgra) return BP_ERR_INVALID_ARG;
    if (!w || !h || gpu->width != w || gpu->height != h) return BP_ERR_INVALID_ARG;
    if ((uint64_t)w * (uint64_t)h > 67108864ULL) return BP_ERR_TOO_LARGE;
    ID3D11Resource *back = NULL;
    ID3D11RenderTargetView_GetResource(gpu->rtv, &back);
    if (!back) return BP_ERR_DEVICE_LOST;
    D3D11_TEXTURE2D_DESC desc = { w, h, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0},
        D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0 };
    ID3D11Texture2D *staging = NULL;
    HRESULT hr = ID3D11Device_CreateTexture2D(gpu->device, &desc, NULL, &staging);
    if (SUCCEEDED(hr)) {
        ID3D11DeviceContext_OMSetRenderTargets(gpu->context, 0, NULL, NULL);
        ID3D11DeviceContext_CopyResource(gpu->context, (ID3D11Resource *)staging, back);
        D3D11_MAPPED_SUBRESOURCE map;
        hr = ID3D11DeviceContext_Map(gpu->context, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &map);
        if (SUCCEEDED(hr)) {
            size_t row = (size_t)w * 4u;
            if (!map.pData || (size_t)map.RowPitch < row) {
                hr = E_FAIL;
            } else {
                for (UINT y = 0; y < h; y++)
                    memcpy((uint8_t *)out_bgra + (size_t)y * row,
                        (uint8_t *)map.pData + (size_t)y * (size_t)map.RowPitch, row);
            }
            ID3D11DeviceContext_Unmap(gpu->context, (ID3D11Resource *)staging, 0);
        }
        ID3D11Texture2D_Release(staging);
    }
    ID3D11Resource_Release(back);
    return bp_win_hr(hr);
}

static bool bp_static_blit(BpWinDisplay *d, HDC dc) {
    if (!d || !d->dib || !dc) return false;
    HDC src = CreateCompatibleDC(dc);
    if (!src) return false;
    HGDIOBJ prev = SelectObject(src, d->dib);
    bool selected = prev && prev != HGDI_ERROR;
    bool ok = selected && BitBlt(dc, 0, 0, d->monitor.width, d->monitor.height, src, 0, 0, SRCCOPY) != 0;
    if (selected && SelectObject(src, prev) == HGDI_ERROR) ok = false;
    if (!DeleteDC(src)) ok = false;
    return ok;
}

void bp_win_static_paint(BpWinDisplay *d) {
    if (!d || !d->hwnd || !d->dib) return;
    PAINTSTRUCT ps = {0};
    d->paint_failed = false;
    HDC dc = BeginPaint(d->hwnd, &ps);
    if (!dc) {
        d->paint_failed = true;
        fprintf(stderr, "rastra: BeginPaint failed: %lu\n", GetLastError());
        return;
    }
    bool ok = bp_static_blit(d, dc);
    DWORD gle = ok ? 0u : GetLastError();
    EndPaint(d->hwnd, &ps);
    if (!ok) {
        d->paint_failed = true;
        fprintf(stderr, "rastra: static paint failed: %lu\n", gle);
    }
}

BpErr bp_win_static_create_target(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu,
    HWND parent, HWND after, bool raised) {
    if (!d || !m || (!gpu && (!rgba || width <= 0 || height <= 0)) || m->width <= 0 || m->height <= 0 || !parent)
        return BP_ERR_INVALID_ARG;
    if (scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH) return BP_ERR_INVALID_ARG;
    if ((uint64_t)m->width * (uint64_t)m->height > 67108864ULL) return BP_ERR_TOO_LARGE;
    if (raised)
        return bp_win_static_dcomp_create(d, m, scale_mode, rgba, width, height, gpu,
            parent, after, true);
    BpErr err = bp_win_display_window_target(d, m, 1.0f, scale_mode, true, parent, after, false);
    if (err != BP_OK) return err;
    BITMAPINFO info = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = m->width,
        .biHeight = -m->height, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    d->dib = CreateDIBSection(NULL, &info, DIB_RGB_COLORS, &d->dib_bits, NULL, 0);
    if (!d->dib || !d->dib_bits) { err = BP_ERR_IO; goto fail; }
    if (gpu) err = bp_win_static_readback(gpu, d->width, d->height, d->dib_bits);
    else bp_static_pixels(d->dib_bits, m->width, m->height, rgba, width, height, scale_mode);
    if (err != BP_OK) goto fail;
    HDC dc = GetDC(d->hwnd);
    if (!dc) { err = BP_ERR_IO; goto fail; }
    bool ok = bp_static_blit(d, dc);
    int rel = ReleaseDC(d->hwnd, dc);
    if (!rel || !ok) { err = BP_ERR_IO; goto fail; }
    return BP_OK;
fail:
    bp_win_display_destroy(d);
    return err;
}

BpErr bp_win_static_create(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu) {
    HWND parent = NULL, after = HWND_TOP;
    bool raised = false;
    if (!bp_win_desktop_target(&parent, &after, &raised)) return BP_ERR_IO;
    return bp_win_static_create_target(d, m, scale_mode, rgba, width, height, gpu,
        parent, after, raised);
}

BpErr bp_win_display_show(BpWinDisplay *d) {
    if (!d || !d->hwnd || !IsWindow(d->hwnd)) return BP_ERR_INVALID_ARG;
    if (d->static_dcomp && !bp_win_static_dcomp_healthy(d)) {
        d->device_lost = true;
        return BP_ERR_DEVICE_LOST;
    }
    if (d->dcomp && !(d->static_dcomp && d->dcomp_committed)) {
        if (FAILED(d->dcomp->lpVtbl->WaitForCommitCompletion(d->dcomp))) return BP_ERR_IO;
        d->dcomp_committed = true;
    }
    if (!SetWindowPos(d->hwnd, NULL, 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER))
        return BP_ERR_IO;
    if (d->dib) {
        d->paint_failed = false;
        if (!RedrawWindow(d->hwnd, NULL, NULL, RDW_INVALIDATE | RDW_UPDATENOW | RDW_NOERASE) || d->paint_failed)
            return BP_ERR_IO;
    }
    return BP_OK;
}

// The final pixels and hidden GDI/WARP window were prepared before committing
// the transition. A failed show keeps the rendered GPU frame available.
void bp_win_static_finish(BpWinDisplay *d) {
    if (!d || !d->after_transition) return;
    BpWinDisplay *next = d->after_transition;
    d->after_transition = NULL;
    if (bp_win_display_show(next) == BP_OK && next->hwnd && IsWindow(next->hwnd)) {
        next->paused = d->paused;
        bp_win_display_destroy(d);
        *d = *next;
        ZeroMemory(next, sizeof(*next));
        if (!bp_win_display_set_userdata(d)) {
            fprintf(stderr, "rastra: static handoff userdata failed: %lu\n", GetLastError());
            bp_win_display_destroy(d);
            bp_win_supervisor_sync();
        }
    } else {
        fprintf(stderr, "rastra: keeping GPU display after static handoff failure\n");
        bp_win_display_destroy(next);
    }
    free(next);
}
