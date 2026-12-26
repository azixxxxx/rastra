#include "bp_win_internal.h"
#include "bp_win_util.h"
#include <d3d10.h>
#include <dxgi1_6.h>
#include <mfapi.h>
#include <stdio.h>
#include <stdlib.h>

static const GUID BP_IID_IDXGIFactory1 = {
    0x770aae78, 0xf26f, 0x4dba, { 0xa8, 0x29, 0x25, 0x3c, 0x83, 0xd1, 0xb3, 0x87 }
};
static const GUID BP_IID_IDXGIFactory6 = {
    0xc1b6694f, 0xff09, 0x44a9, { 0xb0, 0x3c, 0x77, 0x90, 0x0a, 0x0a, 0x1d, 0x17 }
};
static const GUID BP_IID_IDXGIAdapter1 = {
    0x29038f61, 0x3839, 0x4626, { 0x91, 0xfd, 0x08, 0x68, 0x79, 0x01, 0x1a, 0x05 }
};

static SRWLOCK g_graphics_lock;
static ID3D11Device *g_graphics_device;
static ID3D11DeviceContext *g_graphics_context;
static LONG g_graphics_refs;
static bool g_graphics_video;

static IDXGIAdapter1 *bp_graphics_pick_adapter(void) {
    IDXGIFactory1 *fac1 = NULL;
    if (FAILED(CreateDXGIFactory1(&BP_IID_IDXGIFactory1, (void **)&fac1)) || !fac1) return NULL;
    IDXGIFactory6 *fac6 = NULL;
    IDXGIAdapter1 *chosen = NULL;
    if (SUCCEEDED(IDXGIFactory1_QueryInterface(fac1, &BP_IID_IDXGIFactory6, (void **)&fac6)) && fac6) {
        for (UINT idx = 0; idx < 16u; idx++) {
            IDXGIAdapter1 *cand = NULL;
            HRESULT hr = IDXGIFactory6_EnumAdapterByGpuPreference(
                fac6, idx, DXGI_GPU_PREFERENCE_MINIMUM_POWER, &BP_IID_IDXGIAdapter1, (void **)&cand);
            if (FAILED(hr) || !cand) break;
            DXGI_ADAPTER_DESC1 desc = {0};
            if (SUCCEEDED(IDXGIAdapter1_GetDesc1(cand, &desc)) &&
                (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE) == 0) {
                chosen = cand;
                break;
            }
            IDXGIAdapter1_Release(cand);
        }
        IDXGIFactory6_Release(fac6);
    }
    IDXGIFactory1_Release(fac1);
    return chosen;
}

static void bp_graphics_enable_mt(ID3D11Device *dev) {
    if (!dev) return;
    ID3D10Multithread *mt = NULL;
    if (SUCCEEDED(ID3D11Device_QueryInterface(dev, &IID_ID3D10Multithread, (void **)&mt)) && mt) {
        ID3D10Multithread_SetMultithreadProtected(mt, TRUE);
        ID3D10Multithread_Release(mt);
    }
}

static HRESULT bp_graphics_try_create(IDXGIAdapter *adapter, D3D_DRIVER_TYPE driver, UINT flags,
    ID3D11Device **dev, ID3D11DeviceContext **ctx) {
    static const D3D_FEATURE_LEVEL levels[] = { D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0 };
    D3D_FEATURE_LEVEL level = D3D_FEATURE_LEVEL_11_0;
    HRESULT hr = D3D11CreateDevice(adapter, driver, NULL, flags, levels, 2u,
        D3D11_SDK_VERSION, dev, &level, ctx);
    if (SUCCEEDED(hr) && *dev) bp_graphics_enable_mt(*dev);
    return hr;
}

static HRESULT bp_graphics_create(ID3D11Device **dev, ID3D11DeviceContext **ctx,
    bool require_video, bool *out_video) {
    *dev = NULL;
    *ctx = NULL;
    *out_video = false;
    UINT video_flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    UINT base_flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    IDXGIAdapter1 *adapter = bp_graphics_pick_adapter();
    HRESULT hr = E_FAIL;
    if (adapter) {
        hr = bp_graphics_try_create((IDXGIAdapter *)adapter, D3D_DRIVER_TYPE_UNKNOWN,
            video_flags, dev, ctx);
    }
    if (FAILED(hr)) {
        hr = bp_graphics_try_create(NULL, D3D_DRIVER_TYPE_HARDWARE, video_flags, dev, ctx);
    }
    if (SUCCEEDED(hr)) {
        *out_video = true;
        if (adapter) IDXGIAdapter1_Release(adapter);
        return hr;
    }
    if (!require_video) {
        if (adapter) {
            hr = bp_graphics_try_create((IDXGIAdapter *)adapter, D3D_DRIVER_TYPE_UNKNOWN,
                base_flags, dev, ctx);
        }
        if (FAILED(hr)) {
            hr = bp_graphics_try_create(NULL, D3D_DRIVER_TYPE_HARDWARE, base_flags, dev, ctx);
        }
    }
    if (adapter) IDXGIAdapter1_Release(adapter);
    if (FAILED(hr)) {
        UINT warp_flags = require_video ? video_flags : base_flags;
        hr = bp_graphics_try_create(NULL, D3D_DRIVER_TYPE_WARP, warp_flags, dev, ctx);
        if (SUCCEEDED(hr)) *out_video = require_video;
    }
    return hr;
}

static void bp_graphics_drop(void) {
    if (g_graphics_context) ID3D11DeviceContext_Release(g_graphics_context);
    if (g_graphics_device) ID3D11Device_Release(g_graphics_device);
    g_graphics_context = NULL;
    g_graphics_device = NULL;
    g_graphics_video = false;
}

void bp_win_shared_device_invalidate(ID3D11Device *dead) {
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (g_graphics_device && (!dead || g_graphics_device == dead ||
        ID3D11Device_GetDeviceRemovedReason(g_graphics_device) != S_OK)) {
        bp_graphics_drop();
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
}

HRESULT bp_win_shared_device(ID3D11Device **device, ID3D11DeviceContext **context, bool video) {
    if (!device || !context) return E_INVALIDARG;
    *device = NULL;
    *context = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (g_graphics_device && ID3D11Device_GetDeviceRemovedReason(g_graphics_device) != S_OK) {
        bp_graphics_drop();
    }
    HRESULT hr = S_OK;
    if (g_graphics_device && video && !g_graphics_video) {
        ID3D11Device *next_dev = NULL;
        ID3D11DeviceContext *next_ctx = NULL;
        bool next_video = false;
        hr = bp_graphics_create(&next_dev, &next_ctx, true, &next_video);
        if (SUCCEEDED(hr) && next_dev && next_video) {
            bp_graphics_drop();
            g_graphics_device = next_dev;
            g_graphics_context = next_ctx;
            g_graphics_video = true;
        } else {
            if (next_ctx) ID3D11DeviceContext_Release(next_ctx);
            if (next_dev) ID3D11Device_Release(next_dev);
            if (SUCCEEDED(hr)) hr = E_NOINTERFACE;
        }
    } else if (!g_graphics_device) {
        hr = bp_graphics_create(&g_graphics_device, &g_graphics_context, video, &g_graphics_video);
    }
    if (SUCCEEDED(hr) && g_graphics_device && g_graphics_context) {
        ID3D11Device_AddRef(g_graphics_device);
        ID3D11DeviceContext_AddRef(g_graphics_context);
        *device = g_graphics_device;
        *context = g_graphics_context;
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
        IDXGIDevice3_Trim(dxgi);
        IDXGIDevice3_Release(dxgi);
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
}
