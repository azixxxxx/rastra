#define INITGUID
#include "bp_win_private.h"
#include "bp_win_util.h"

#include <d3d10.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifndef WM_DPICHANGED_AFTERPARENT
#define WM_DPICHANGED_AFTERPARENT 0x02E3u
#endif

const IID IID_IDCompositionDevice = { 0xc37ea93a, 0xe7aa, 0x450d, { 0xb1, 0x6f, 0x97, 0x46, 0xcb, 0x04, 0x07, 0xf3 } };

static const wchar_t *BP_DISPLAY_CLASS = L"RastraDisplayHost";

typedef HRESULT (WINAPI *BpDCompCreateFn)(IUnknown *, REFIID, void **);
static BpDCompCreateFn bp_win_dcomp_create_fn(void) {
    static HMODULE mod;
    static BpDCompCreateFn fn;
    if (!fn) {
        if (!mod) mod = LoadLibraryExW(L"dcomp.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (mod) fn = (BpDCompCreateFn)(void *)GetProcAddress(mod, "DCompositionCreateDevice");
    }
    return fn;
}

HRESULT bp_win_create_dcomp_device(IUnknown *dxgi, IDCompositionDevice **out) {
    BpDCompCreateFn fn = bp_win_dcomp_create_fn();
    return fn ? fn(dxgi, &IID_IDCompositionDevice, (void **)out) : E_NOINTERFACE;
}

static void bp_win_release_graphics(BpWinDisplay *display);

static HRESULT bp_win_create_graphics(BpWinDisplay *display, bool video) {
    IDXGIDevice *dxgi = NULL;
    IDXGIAdapter *adapter = NULL;
    IDXGIFactory2 *factory = NULL;
    IDXGISwapChain2 *flip = NULL;
    HRESULT hr = bp_win_shared_device(&display->device, &display->context, video);
    if (FAILED(hr)) goto fail;
    D3D11_RASTERIZER_DESC raster = { .FillMode = D3D11_FILL_SOLID, .CullMode = D3D11_CULL_NONE,
        .DepthClipEnable = TRUE };
    hr = ID3D11Device_CreateRasterizerState(display->device, &raster, &display->rasterizer);
    if (FAILED(hr)) goto fail;
    hr = ID3D11Device_QueryInterface(display->device, &IID_IDXGIDevice, (void **)&dxgi);
    if (FAILED(hr)) goto fail;
    hr = IDXGIDevice_GetParent(dxgi, &IID_IDXGIAdapter, (void **)&adapter);
    if (FAILED(hr)) goto fail;
    hr = IDXGIAdapter_GetParent(adapter, &IID_IDXGIFactory2, (void **)&factory);
    if (FAILED(hr)) goto fail;
    DXGI_SWAP_CHAIN_DESC1 desc = { .Width = display->width, .Height = display->height,
        .Format = DXGI_FORMAT_B8G8R8A8_UNORM, .SampleDesc.Count = 1,
        .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT, .BufferCount = 2,
        .SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, .AlphaMode = DXGI_ALPHA_MODE_IGNORE,
        .Flags = DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT };
    hr = IDXGIFactory2_CreateSwapChainForComposition(factory,
        (IUnknown *)display->device, &desc, NULL, &display->swapchain);
    if (FAILED(hr)) goto fail;
    hr = IDXGISwapChain1_QueryInterface(display->swapchain, &IID_IDXGISwapChain2, (void **)&flip);
    if (FAILED(hr)) goto fail;
    display->frame_latency_waiter = IDXGISwapChain2_GetFrameLatencyWaitableObject(flip);
    if (!display->frame_latency_waiter) { hr = E_FAIL; goto fail; }
    hr = bp_win_create_dcomp_device((IUnknown *)dxgi, &display->dcomp);
    if (FAILED(hr)) goto fail;
    hr = IDCompositionDevice_CreateTargetForHwnd(display->dcomp, display->hwnd, TRUE, &display->dcomp_target);
    if (FAILED(hr)) goto fail;
    hr = IDCompositionDevice_CreateVisual(display->dcomp, &display->visual);
    if (FAILED(hr)) goto fail;
    hr = IDCompositionVisual_SetContent(display->visual, (IUnknown *)display->swapchain);
    if (FAILED(hr)) goto fail;
    hr = IDCompositionTarget_SetRoot(display->dcomp_target, display->visual);
    if (FAILED(hr)) goto fail;
    hr = IDCompositionDevice_Commit(display->dcomp);
    if (FAILED(hr)) goto fail;
    IDXGISwapChain2_Release(flip);
    IDXGIFactory2_Release(factory);
    IDXGIAdapter_Release(adapter);
    IDXGIDevice_Release(dxgi);
    return S_OK;
fail:
    if (flip) IDXGISwapChain2_Release(flip);
    if (factory) IDXGIFactory2_Release(factory);
    if (adapter) IDXGIAdapter_Release(adapter);
    if (dxgi) IDXGIDevice_Release(dxgi);
    bp_win_release_graphics(display);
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
    if (display->context) {
        if (display->static_dcomp) { ID3D11DeviceContext_ClearState(display->context); ID3D11DeviceContext_Flush(display->context); }
        ID3D11DeviceContext_Release(display->context);
    }
    if (display->static_dcomp) { if (display->device) ID3D11Device_Release(display->device); }
    else bp_win_shared_device_release(display->device);
    display->rtv = NULL; display->rasterizer = NULL; display->image_srv = NULL;
    display->image = NULL; display->sampler = NULL; display->visual = NULL;
    display->dcomp_target = NULL; display->dcomp = NULL; display->swapchain = NULL;
    display->context = NULL; display->device = NULL; display->static_dcomp = false;
}

void bp_win_display_bind_swapchain_root(BpWinDisplay *display) {
    if (!display || !display->dcomp_target || !display->visual || !display->dcomp) return;
    if (FAILED(IDCompositionTarget_SetRoot(display->dcomp_target, display->visual)) ||
        FAILED(IDCompositionDevice_Commit(display->dcomp))) {
        fprintf(stderr, "rastra: dcomp swapchain root bind failed\n");
    }
}

BpErr bp_win_display_resize(BpWinDisplay *display, float render_scale) {
    if (!display || !display->swapchain || !display->context || !display->device ||
        display->monitor.width <= 0 || display->monitor.height <= 0) return BP_ERR_INVALID_ARG;
    if (render_scale < 0.5f) render_scale = 0.5f;
    if (render_scale > 1.0f) render_scale = 1.0f;
    UINT nw = (UINT)((float)display->monitor.width * render_scale);
    UINT nh = (UINT)((float)display->monitor.height * render_scale);
    if (!nw || !nh) return BP_ERR_INVALID_ARG;
    if (!SetWindowPos(display->hwnd, NULL, 0, 0, display->monitor.width, display->monitor.height,
        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE)) return BP_ERR_IO;
    display->render_scale = render_scale; display->width = nw; display->height = nh;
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
    if (!display || bp_win_display_is_static(display) || !display->hwnd || !IsWindow(display->hwnd)) return false;
    ID3D11Device *dead = display->device;
    if (display->transition_snapshot) { ID3D11Texture2D_Release(display->transition_snapshot); display->transition_snapshot = NULL; }
    display->transition_capture = false; display->transition_progress = 0.0f;
    bp_win_transition_shutdown();
    if (display->shader) { bp_win_shader_destroy(display->shader); display->shader = NULL; }
    if (display->media) { bp_win_media_destroy(display->media); display->media = NULL; }
    if (display->scene) { bp_win_scene_destroy(display->scene); display->scene = NULL; }
    if (display->web) { bp_win_web_destroy(display->web); display->web = NULL; }
    bp_win_image_clear(display);
    bp_win_shared_device_invalidate(dead);
    bp_win_release_graphics(display);
    display->device_lost = false;
    if (FAILED(bp_win_create_graphics(display, false)) || bp_win_display_resize(display, display->render_scale) != BP_OK ||
        !bp_win_display_attach_desktop(display)) {
        bp_win_release_graphics(display); display->device_lost = true; return false;
    }
    return true;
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

bool bp_win_progman_is_raised(void) {
    HWND progman = FindWindowW(L"Progman", NULL);
    if (!progman) return false;
    DWORD_PTR result = 0;
    if (!SendMessageTimeoutW(progman, 0x052C, 0xD, 1, SMTO_NORMAL, 1000, &result)) {
        fprintf(stderr, "rastra: progman 0x052C probe failed: %lu\n", GetLastError());
        return false;
    }
    HWND defview = FindWindowExW(progman, NULL, L"SHELLDLL_DefView", NULL);
    return defview && (GetWindowLongPtrW(progman, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP) != 0;
}

static bool bp_win_attach(HWND hwnd, const BpMonitorInfo *monitor) {
    HWND progman = FindWindowW(L"Progman", NULL);
    if (!progman) return false;
    DWORD_PTR result = 0;
    if (!SendMessageTimeoutW(progman, 0x052C, 0xD, 1, SMTO_NORMAL, 1000, &result)) {
        fprintf(stderr, "rastra: progman 0x052C failed: %lu\n", GetLastError());
        return false;
    }
    HWND defview = FindWindowExW(progman, NULL, L"SHELLDLL_DefView", NULL);
    bool raised = defview && (GetWindowLongPtrW(progman, GWL_EXSTYLE) & WS_EX_NOREDIRECTIONBITMAP);
    HWND parent = progman;
    if (!raised) {
        HWND worker = NULL;
        EnumWindows(bp_win_find_worker, (LPARAM)&worker);
        if (!worker) return false;
        parent = worker;
    }
    LONG_PTR ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
    if (raised && !(ex & WS_EX_NOREDIRECTIONBITMAP)) {
        // Raised Progman has no redirection bitmap; GDI STATIC_DIB needs a layered child surface.
        SetLastError(ERROR_SUCCESS);
        if (!SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex | (LONG_PTR)WS_EX_LAYERED) && GetLastError()) return false;
        if (!SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA)) return false;
    }
    LONG_PTR style = GetWindowLongPtrW(hwnd, GWL_STYLE);
    SetLastError(ERROR_SUCCESS);
    if (!SetWindowLongPtrW(hwnd, GWL_STYLE, (style & ~(LONG_PTR)WS_POPUP) | (LONG_PTR)WS_CHILD) && GetLastError()) return false;
    if (!SetParent(hwnd, parent) && GetAncestor(hwnd, GA_PARENT) != parent) return false;
    POINT pt = { monitor->x, monitor->y };
    if (!ScreenToClient(parent, &pt)) return false;
    return SetWindowPos(hwnd, raised ? defview : HWND_TOP, pt.x, pt.y, monitor->width, monitor->height,
        SWP_NOACTIVATE | SWP_FRAMECHANGED) != 0;
}

bool bp_win_display_attach_desktop(BpWinDisplay *display) {
    return display && display->hwnd && IsWindow(display->hwnd) && bp_win_attach(display->hwnd, &display->monitor);
}

LRESULT CALLBACK bp_win_display_wnd_proc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpWinDisplay *display = (BpWinDisplay *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (msg == WM_ERASEBKGND) return 1;
    if (msg == WM_NCHITTEST) return HTTRANSPARENT;
    if (display && display->dib && msg == WM_PAINT) { bp_win_static_paint(display); return 0; }
    if (display && (msg == WM_DPICHANGED || msg == WM_DPICHANGED_AFTERPARENT)) {
        bp_win_supervisor_sync();
        return 0;
    }
    if (msg == WM_DESTROY) { if (display && display->hwnd == hwnd) display->hwnd = NULL; return 0; }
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
    if (!display->width) display->width = 1u;
    if (!display->height) display->height = 1u;
    WNDCLASSEXW wc = { .cbSize = sizeof(wc), .lpfnWndProc = bp_win_display_wnd_proc,
        .hInstance = GetModuleHandleW(NULL), .lpszClassName = BP_DISPLAY_CLASS };
    if (!RegisterClassExW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) return BP_ERR_IO;
    display->hwnd = CreateWindowExW((dib ? 0 : WS_EX_NOREDIRECTIONBITMAP) | WS_EX_TRANSPARENT |
        WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, BP_DISPLAY_CLASS, L"Rastra", WS_POPUP,
        monitor->x, monitor->y, monitor->width, monitor->height, NULL, NULL, wc.hInstance, NULL);
    if (!display->hwnd) return BP_ERR_IO;
    SetLastError(ERROR_SUCCESS);
    if (!SetWindowLongPtrW(display->hwnd, GWLP_USERDATA, (LONG_PTR)display) && GetLastError()) {
        bp_win_display_destroy(display); return BP_ERR_IO;
    }
    if (!bp_win_display_attach_desktop(display)) { bp_win_display_destroy(display); return BP_ERR_IO; }
    return BP_OK;
}

BpErr bp_win_display_create(BpWinDisplay *display, const BpMonitorInfo *monitor,
    float render_scale, int32_t scale_mode, bool video) {
    BpErr rc = bp_win_display_window(display, monitor, render_scale, scale_mode, false);
    if (rc != BP_OK) return rc;
    HRESULT hr = bp_win_create_graphics(display, video);
    rc = FAILED(hr) ? bp_win_hr(hr) : bp_win_display_resize(display, display->render_scale);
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
        HWND parent = GetParent(display->hwnd);
        SetWindowLongPtrW(display->hwnd, GWLP_USERDATA, 0);
        if (!DestroyWindow(display->hwnd)) fprintf(stderr, "rastra: display destroy failed: %lu\n", GetLastError());
        else if (parent && parent != GetDesktopWindow() && IsWindow(parent))
            RedrawWindow(parent, NULL, NULL, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_UPDATENOW);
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
