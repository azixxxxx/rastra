#define INITGUID
#include "bp_win_private.h"
#include "bp_win_util.h"

#include <d3d10.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_TRAY_SET_MSG (WM_APP + 2u)

const IID IID_IDCompositionDevice = { 0xc37ea93a, 0xe7aa, 0x450d, { 0xb1, 0x6f, 0x97, 0x46, 0xcb, 0x04, 0x07, 0xf3 } };

static UINT g_taskbar_created;
static const wchar_t *BP_SUPERVISOR_CLASS = L"RastraSupervisor";
static const wchar_t *BP_DISPLAY_CLASS = L"RastraDisplayHost";

static LRESULT CALLBACK bp_win_supervisor_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDaemon *daemon = (BpWinDaemon *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (daemon && g_taskbar_created && msg == g_taskbar_created) {
        APPBARDATA bar = { .cbSize = sizeof(bar) };
        if (!SHAppBarMessage(ABM_GETTASKBARPOS, &bar)) fprintf(stderr, "rastra: taskbar query failed: %lu\n", GetLastError());
        daemon->need_reattach = true;
        SetEvent(daemon->wake_event);
        return 0;
    }
    if (daemon && (msg == WM_DISPLAYCHANGE || msg == WM_DPICHANGED)) {
        daemon->need_sync = true;
        SetEvent(daemon->wake_event);
        return 0;
    }
    if (daemon && msg == BP_TRAY_SET_MSG) return (LRESULT)bp_win_tray_set(daemon, wp != 0);
    if (daemon && msg == WM_POWERBROADCAST) {
        daemon->need_policy = true;
        SetEvent(daemon->wake_event);
        return TRUE;
    }
    return DefWindowProcW(hwnd, msg, wp, lp);
}

HWND bp_win_supervisor_create(BpWinDaemon *daemon) {
    if (!daemon) return NULL;
    g_taskbar_created = RegisterWindowMessageW(L"TaskbarCreated");
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = bp_win_supervisor_proc,
        .hInstance = GetModuleHandleW(NULL), .lpszClassName = BP_SUPERVISOR_CLASS };
    RegisterClassExW(&wc);
    HWND hwnd = CreateWindowExW(0, BP_SUPERVISOR_CLASS, L"Rastra", WS_OVERLAPPED,
        0, 0, 0, 0, NULL, NULL, wc.hInstance, NULL);
    if (hwnd) {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)daemon);
        ShowWindow(hwnd, SW_HIDE);
    }
    return hwnd;
}

void bp_win_supervisor_destroy(HWND supervisor) {
    if (supervisor) DestroyWindow(supervisor);
}

static HRESULT bp_win_create_graphics(BpWinDisplay *display, bool video) {
    HRESULT hr = bp_win_shared_device(&display->device, &display->context, video);
    if (FAILED(hr)) return hr;
    D3D11_RASTERIZER_DESC raster = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE,
        .DepthClipEnable = TRUE };
    hr = ID3D11Device_CreateRasterizerState(display->device, &raster, &display->rasterizer);
    if (FAILED(hr)) return hr;
    IDXGIDevice *dxgi = NULL;
    hr = ID3D11Device_QueryInterface(display->device, &IID_IDXGIDevice, (void **)&dxgi);
    if (SUCCEEDED(hr)) {
        IDXGIAdapter *adapter = NULL;
        hr = IDXGIDevice_GetParent(dxgi, &IID_IDXGIAdapter, (void **)&adapter);
        if (SUCCEEDED(hr)) {
            IDXGIFactory2 *factory = NULL;
            hr = IDXGIAdapter_GetParent(adapter, &IID_IDXGIFactory2, (void **)&factory);
            if (SUCCEEDED(hr)) {
                DXGI_SWAP_CHAIN_DESC1 desc = { .Width = display->width, .Height = display->height,
                    .Format = DXGI_FORMAT_B8G8R8A8_UNORM, .SampleDesc.Count = 1,
                    .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, .BufferCount = 2,
                    .SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, .AlphaMode = DXGI_ALPHA_MODE_IGNORE,
                    .Flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT };
                hr = IDXGIFactory2_CreateSwapChainForComposition(factory,
                    (IUnknown *)display->device, &desc, NULL, &display->swapchain);
                if (SUCCEEDED(hr)) {
                    IDXGISwapChain2 *flip = NULL;
                    hr = IDXGISwapChain1_QueryInterface(display->swapchain, &IID_IDXGISwapChain2, (void **)&flip);
                    if (SUCCEEDED(hr)) {
                        display->frame_latency_waiter = IDXGISwapChain2_GetFrameLatencyWaitableObject(flip);
                        hr = display->frame_latency_waiter ? S_OK : E_FAIL;
                        IDXGISwapChain2_Release(flip);
                    }
                }
                IDXGIFactory2_Release(factory);
            }
            IDXGIAdapter_Release(adapter);
        }
        if (SUCCEEDED(hr)) hr = DCompositionCreateDevice((IUnknown *)dxgi,
            &IID_IDCompositionDevice, (void **)&display->dcomp);
        IDXGIDevice_Release(dxgi);
    }
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateTargetForHwnd(display->dcomp,
        display->hwnd, TRUE, &display->dcomp_target);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateVisual(display->dcomp, &display->visual);
    if (SUCCEEDED(hr)) hr = IDCompositionVisual_SetContent(display->visual, (IUnknown *)display->swapchain);
    if (SUCCEEDED(hr)) hr = IDCompositionTarget_SetRoot(display->dcomp_target, display->visual);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_Commit(display->dcomp);
    return hr;
}

static void bp_win_release_graphics(BpWinDisplay *display) {
    bp_win_fx_clear(display);
    bp_win_fx_release_rt(display);
    if (display->context) ID3D11DeviceContext_OMSetRenderTargets(display->context, 0, NULL, NULL);
    if (display->rtv) ID3D11RenderTargetView_Release(display->rtv);
    if (display->rasterizer) ID3D11RasterizerState_Release(display->rasterizer);
    if (display->image_srv) ID3D11ShaderResourceView_Release(display->image_srv);
    if (display->image) ID3D11Texture2D_Release(display->image);
    if (display->sampler) ID3D11SamplerState_Release(display->sampler);
    if (display->visual) IDCompositionVisual_Release(display->visual);
    if (display->dcomp_target) IDCompositionTarget_Release(display->dcomp_target);
    if (display->dcomp) IDCompositionDevice_Release(display->dcomp);
    if (display->frame_latency_waiter) CloseHandle(display->frame_latency_waiter);
    display->frame_latency_waiter = NULL;
    if (display->swapchain) IDXGISwapChain1_Release(display->swapchain);
    if (display->context) ID3D11DeviceContext_Release(display->context);
    bp_win_shared_device_release(display->device);
    display->rtv = NULL; display->rasterizer = NULL; display->image_srv = NULL;
    display->image = NULL; display->sampler = NULL; display->visual = NULL;
    display->dcomp_target = NULL; display->dcomp = NULL; display->swapchain = NULL;
    display->context = NULL; display->device = NULL;
}

void bp_win_display_bind_swapchain_root(BpWinDisplay *display) {
    if (!display || !display->dcomp_target || !display->visual || !display->dcomp) return;
    IDCompositionTarget_SetRoot(display->dcomp_target, display->visual);
    IDCompositionDevice_Commit(display->dcomp);
}

BpErr bp_win_display_resize(BpWinDisplay *display, float render_scale) {
    if (!display || !display->swapchain || !display->context) return BP_ERR_INVALID_ARG;
    if (render_scale < 0.5f) render_scale = 0.5f;
    if (render_scale > 1.0f) render_scale = 1.0f;
    display->render_scale = render_scale;
    display->width = (UINT)((float)display->monitor.width * render_scale);
    display->height = (UINT)((float)display->monitor.height * render_scale);
    if (!display->width || !display->height) return BP_ERR_INVALID_ARG;
    if (!SetWindowPos(display->hwnd, NULL, 0, 0, display->monitor.width, display->monitor.height,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)) return BP_ERR_IO;
    ID3D11DeviceContext_OMSetRenderTargets(display->context, 0, NULL, NULL);
    bp_win_fx_release_rt(display);
    if (display->rtv) ID3D11RenderTargetView_Release(display->rtv);
    display->rtv = NULL;
    HRESULT hr = IDXGISwapChain_ResizeBuffers(display->swapchain, 0, display->width, display->height,
        DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT);
    if (FAILED(hr)) {
        display->device_lost = true;
        return BP_ERR_DEVICE_LOST;
    }
    ID3D11Texture2D *back = NULL;
    hr = IDXGISwapChain_GetBuffer(display->swapchain, 0, &IID_ID3D11Texture2D, (void **)&back);
    if (SUCCEEDED(hr)) {
        hr = ID3D11Device_CreateRenderTargetView(display->device, (ID3D11Resource *)back, NULL, &display->rtv);
        ID3D11Texture2D_Release(back);
    }
    if (FAILED(hr)) {
        display->device_lost = true;
        return BP_ERR_DEVICE_LOST;
    }
    if (display->visual && display->dcomp) {
        BpD2DMatrix3x2 mat = {
            .m11 = (float)display->monitor.width / (float)display->width,
            .m22 = (float)display->monitor.height / (float)display->height,
        };
        if (FAILED(IDCompositionVisual_SetTransform(display->visual, &mat)) ||
            FAILED(IDCompositionDevice_Commit(display->dcomp))) return BP_ERR_IO;
    }
    if (display->media && bp_win_media_update_layout(display->media, display->scale_mode) != BP_OK) return BP_ERR_IO;
    display->image_dirty = true;
    return BP_OK;
}

bool bp_win_display_recover(BpWinDisplay *display) {
    if (!display || display->dib || !display->hwnd || !IsWindow(display->hwnd)) return false;
    ID3D11Device *dead = display->device;
    if (display->transition_snapshot) {
        ID3D11Texture2D_Release(display->transition_snapshot);
        display->transition_snapshot = NULL;
    }
    display->transition_capture = false;
    display->transition_progress = 0.0f;
    bp_win_transition_shutdown();
    if (display->shader) { bp_win_shader_destroy(display->shader); display->shader = NULL; }
    if (display->media) { bp_win_media_destroy(display->media); display->media = NULL; }
    if (display->scene) { bp_win_scene_destroy(display->scene); display->scene = NULL; }
    if (display->web) { bp_win_web_destroy(display->web); display->web = NULL; }
    bp_win_image_clear(display);
    bp_win_shared_device_invalidate(dead);
    bp_win_release_graphics(display);
    display->device_lost = false;
    if (FAILED(bp_win_create_graphics(display, false))) return false;
    if (bp_win_display_resize(display, display->render_scale) != BP_OK) return false;
    return bp_win_display_attach_desktop(display);
}

BpErr bp_win_display_present(BpWinDisplay *display) {
    if (!display || !display->swapchain) return BP_ERR_INVALID_ARG;
    if (display->device_lost) return BP_ERR_DEVICE_LOST;
    BpErr err = bp_win_transition_draw(display);
    if (err != BP_OK) return err;
    if (display->frame_latency_waiter) {
        DWORD wait = WaitForSingleObjectEx(display->frame_latency_waiter, 100u, FALSE);
        if (wait == WAIT_TIMEOUT) return BP_ERR_TIMEOUT;
        if (wait != WAIT_OBJECT_0) return BP_ERR_IO;
    }
    HRESULT hr = IDXGISwapChain_Present(display->swapchain, 1, 0);
    if (hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET) {
        display->device_lost = true;
        return BP_ERR_DEVICE_LOST;
    }
    return hr == S_OK ? BP_OK : SUCCEEDED(hr) ? BP_ERR_TIMEOUT : BP_ERR_DEVICE_LOST;
}

static BOOL CALLBACK bp_win_find_worker(HWND top, LPARAM param) {
    HWND view = FindWindowExW(top, NULL, L"SHELLDLL_DefView", NULL);
    if (!view) return TRUE;
    HWND worker = FindWindowExW(NULL, top, L"WorkerW", NULL);
    if (!worker) return TRUE;
    *(HWND *)param = worker;
    return FALSE;
}

static bool bp_win_attach(HWND hwnd, const BpMonitorInfo *monitor) {
    HWND progman = FindWindowW(L"Progman", NULL);
    if (!progman) return false;
    DWORD_PTR result = 0;
    SendMessageTimeoutW(progman, 0x052C, 0xD, 1, SMTO_NORMAL, 1000, &result);
    HWND defview = FindWindowExW(progman, NULL, L"SHELLDLL_DefView", NULL);
    bool raised = defview && (GetWindowLongPtrW(progman, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP);
    HWND parent = progman;
    if (!raised) {
        HWND worker = NULL;
        EnumWindows(bp_win_find_worker, (LPARAM)&worker);
        if (!worker) return false;
        parent = worker;
    }
    LONG_PTR style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    SetLastError(ERROR_SUCCESS);
    if (!SetWindowLongPtrW(hwnd, GWL_STYLE, (style & ~(LONG_PTR)WS_POPUP) | (LONG_PTR)WS_CHILD) && GetLastError()) return false;
    if (!SetParent(hwnd, parent) && GetAncestor(hwnd, GA_PARENT) != parent) return false;
    POINT pt = { monitor->x, monitor->y };
    if (!ScreenToClient(parent, &pt)) return false;
    if (raised) {
        // Insert below the icon view without moving WorkerW over the live wallpaper.
        return SetWindowPos(hwnd, defview, pt.x, pt.y, monitor->width, monitor->height,
            SWP_NOACTIVATE | SWP_FRAMECHANGED);
    }
    return SetWindowPos(hwnd, HWND_TOP, pt.x, pt.y, monitor->width, monitor->height,
        SWP_NOACTIVATE | SWP_FRAMECHANGED);
}

bool bp_win_display_attach_desktop(BpWinDisplay *display) {
    return display && display->hwnd && IsWindow(display->hwnd) && bp_win_attach(display->hwnd, &display->monitor);
}

LRESULT CALLBACK bp_win_display_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDisplay *display = (BpWinDisplay *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (msg == WM_ERASEBKGND) return 1;
    if (display && display->dib && msg == WM_PAINT) { bp_win_static_paint(display); return 0; }
    if (display && g_taskbar_created && msg == g_taskbar_created) {
        if (!bp_win_display_attach_desktop(display)) fprintf(stderr, "rastra: display reattach failed\n");
        return 0;
    }
    if (display && msg == WM_DPICHANGED) {
        const RECT *rect = (const RECT *)lp;
        SetWindowPos(hwnd, NULL, rect->left, rect->top, rect->right - rect->left,
            rect->bottom - rect->top, SWP_NOZORDER | SWP_NOACTIVATE);
        return 0;
    }
    if (display && msg == WM_DESTROY) return 0;
    return DefWindowProcW(hwnd, msg, wp, lp);
}

BpErr bp_win_display_window(BpWinDisplay *display, const BpMonitorInfo *monitor,
    float render_scale, int32_t scale_mode, bool dib) {
    if (!display || !monitor || monitor->width <= 0 || monitor->height <= 0) return BP_ERR_INVALID_ARG;
    ZeroMemory(display, sizeof(*display));
    display->monitor = *monitor;
    display->scale_mode = scale_mode;
    display->render_scale = render_scale < 0.5f ? 0.5f : render_scale > 1.0f ? 1.0f : render_scale;
    display->width = (UINT)((float)monitor->width * display->render_scale);
    display->height = (UINT)((float)monitor->height * display->render_scale);
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = bp_win_display_wnd_proc,
        .hInstance = GetModuleHandleW(NULL), .lpszClassName = BP_DISPLAY_CLASS };
    RegisterClassExW(&wc);
    display->hwnd = CreateWindowExW((dib ? 0 : WS_EX_NOREDIRECTIONBITMAP) | WS_EX_TRANSPARENT |
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, BP_DISPLAY_CLASS, L"Rastra", WS_POPUP,
        monitor->x, monitor->y, monitor->width, monitor->height, NULL, NULL, wc.hInstance, NULL);
    if (!display->hwnd) return BP_ERR_IO;
    SetWindowLongPtrW(display->hwnd, GWLP_USERDATA, (LONG_PTR)display);
    if (!bp_win_display_attach_desktop(display)) { bp_win_display_destroy(display); return BP_ERR_IO; }
    return BP_OK;
}

BpErr bp_win_display_create(BpWinDisplay *display, const BpMonitorInfo *monitor,
    float render_scale, int32_t scale_mode, bool video) {
    BpErr rc = bp_win_display_window(display, monitor, render_scale, scale_mode, false);
    if (rc != BP_OK) return rc;
    rc = FAILED(bp_win_create_graphics(display, video)) ? BP_ERR_DEVICE_LOST : bp_win_display_resize(display, display->render_scale);
    if (rc != BP_OK) bp_win_display_destroy(display);
    return rc;
}

void bp_win_display_destroy(BpWinDisplay *display) {
    if (!display) return;
    if (display->transition_snapshot) {
        ID3D11Texture2D_Release(display->transition_snapshot);
        display->transition_snapshot = NULL;
        bp_win_transition_shutdown();
    }
    display->transition_capture = false; display->transition_progress = 0.0f;
    if (display->shader) { bp_win_shader_destroy(display->shader); display->shader = NULL; }
    if (display->media) { bp_win_media_destroy(display->media); display->media = NULL; }
    if (display->scene) { bp_win_scene_destroy(display->scene); display->scene = NULL; }
    if (display->web) { bp_win_web_destroy(display->web); display->web = NULL; }
    bp_win_image_clear(display);
    bp_win_release_graphics(display);
    if (display->hwnd && IsWindow(display->hwnd)) {
        SetWindowLongPtrW(display->hwnd, GWLP_USERDATA, 0);
        if (!DestroyWindow(display->hwnd)) fprintf(stderr, "rastra: display destroy failed: %lu\n", GetLastError());
    }
    display->hwnd = NULL;
    if (display->dib && !DeleteObject(display->dib)) fprintf(stderr, "rastra: DIB release failed\n");
    display->dib = NULL; display->dib_bits = NULL;
    if (display->after_transition) {
        bp_win_display_destroy(display->after_transition);
        free(display->after_transition);
        display->after_transition = NULL;
    }
}
