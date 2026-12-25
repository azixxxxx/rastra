#include "bp_win_internal.h"
#include <mfapi.h>
#include <stdio.h>
#include <stdlib.h>

static SRWLOCK g_graphics_lock;
static ID3D11Device *g_graphics_device;
static ID3D11DeviceContext *g_graphics_context;
static LONG g_graphics_refs;
static bool g_graphics_video;

static HRESULT bp_graphics_create(ID3D11Device **dev, ID3D11DeviceContext **ctx, bool video) {
    static const D3D_FEATURE_LEVEL levels[] = { D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0 };
    UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | (video ? D3D11_CREATE_DEVICE_VIDEO_SUPPORT : 0);
    D3D_FEATURE_LEVEL level;
    HRESULT hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, flags, levels, 2,
        D3D11_SDK_VERSION, dev, &level, ctx);
    if (FAILED(hr) && video) hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, levels, 2, D3D11_SDK_VERSION, dev, &level, ctx);
    if (FAILED(hr)) hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2,
        D3D11_SDK_VERSION, dev, &level, ctx);
    return hr;
}

static void bp_graphics_drop(void) {
    if (g_graphics_context) ID3D11DeviceContext_Release(g_graphics_context);
    if (g_graphics_device) ID3D11Device_Release(g_graphics_device);
    g_graphics_context = NULL; g_graphics_device = NULL; g_graphics_video = false;
}

HRESULT bp_win_shared_device(ID3D11Device **device, ID3D11DeviceContext **context, bool video) {
    if (!device || !context) return E_INVALIDARG;
    *device = NULL; *context = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    HRESULT hr = S_OK;
    if (g_graphics_device && video && !g_graphics_video) bp_graphics_drop();
    if (!g_graphics_device) {
        hr = bp_graphics_create(&g_graphics_device, &g_graphics_context, video);
        if (SUCCEEDED(hr)) {
            g_graphics_video = video;
            ID3D10Multithread *mt = NULL;
            if (SUCCEEDED(ID3D11Device_QueryInterface(g_graphics_device, &IID_ID3D10Multithread, (void **)&mt))) {
                ID3D10Multithread_SetMultithreadProtected(mt, TRUE);
                ID3D10Multithread_Release(mt);
            }
        }
    }
    if (SUCCEEDED(hr) && g_graphics_device) {
        ID3D11Device_AddRef(g_graphics_device); ID3D11DeviceContext_AddRef(g_graphics_context);
        *device = g_graphics_device; *context = g_graphics_context;
        InterlockedIncrement(&g_graphics_refs);
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    return hr;
}

void bp_win_shared_device_release(void) {
    if (InterlockedDecrement(&g_graphics_refs) < 0) InterlockedIncrement(&g_graphics_refs);
}

void bp_win_device_trim(void) {
    AcquireSRWLockExclusive(&g_graphics_lock);
    IDXGIDevice3 *dxgi = NULL;
    if (g_graphics_device && SUCCEEDED(ID3D11Device_QueryInterface(g_graphics_device,
        &IID_IDXGIDevice3, (void **)&dxgi))) {
        IDXGIDevice3_Trim(dxgi); IDXGIDevice3_Release(dxgi);
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
}
