#include "bp_win_private.h"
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
// A video upgrade or reset retires the current generation. Its existing
// borrowers keep their own generation alive until their last release.
typedef struct BpGraphics {
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    unsigned refs;
    bool video;
    struct BpGraphics *next;
} BpGraphics;
static BpGraphics *g_current, *g_generations;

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
    UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT |
        (require_video ? D3D11_CREATE_DEVICE_VIDEO_SUPPORT : 0u);
    IDXGIAdapter1 *adapter = bp_graphics_pick_adapter();
    HRESULT hr = E_FAIL;
    if (adapter) {
        hr = bp_graphics_try_create((IDXGIAdapter *)adapter, D3D_DRIVER_TYPE_UNKNOWN,
            flags, dev, ctx);
        IDXGIAdapter1_Release(adapter);
    }
    if (FAILED(hr)) {
        hr = bp_graphics_try_create(NULL, D3D_DRIVER_TYPE_HARDWARE, flags, dev, ctx);
    }
    if (FAILED(hr)) {
        hr = bp_graphics_try_create(NULL, D3D_DRIVER_TYPE_WARP, flags, dev, ctx);
    }
    if (SUCCEEDED(hr) && (!*dev || !*ctx)) {
        if (*ctx) ID3D11DeviceContext_Release(*ctx);
        if (*dev) ID3D11Device_Release(*dev);
        *dev = NULL; *ctx = NULL; hr = E_FAIL;
    }
    if (SUCCEEDED(hr)) *out_video = require_video;
    return hr;
}

static void bp_graphics_trim(ID3D11Device *device) {
    IDXGIDevice3 *dxgi = NULL;
    if (SUCCEEDED(ID3D11Device_QueryInterface(device, &IID_IDXGIDevice3, (void **)&dxgi))) {
        IDXGIDevice3_Trim(dxgi);
        IDXGIDevice3_Release(dxgi);
    }
}

void bp_win_shared_device_invalidate(ID3D11Device *dead) {
    if (!dead) return;
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (g_current && dead == g_current->device) g_current = NULL;
    ReleaseSRWLockExclusive(&g_graphics_lock);
}

HRESULT bp_win_shared_device(ID3D11Device **device, ID3D11DeviceContext **context, bool video) {
    if (!device || !context) return E_INVALIDARG;
    *device = NULL;
    *context = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (g_current && ID3D11Device_GetDeviceRemovedReason(g_current->device) != S_OK) g_current = NULL;
    HRESULT hr = S_OK;
    if (!g_current || (video && !g_current->video)) {
        for (BpGraphics *it = g_generations; it; it = it->next) {
            if (it->device && it->context && (!video || it->video) &&
                ID3D11Device_GetDeviceRemovedReason(it->device) == S_OK) {
                g_current = it;
                break;
            }
        }
    }
    if (!g_current || (video && !g_current->video)) {
        BpGraphics *g = calloc(1, sizeof(*g));
        hr = g ? bp_graphics_create(&g->device, &g->context, video, &g->video) : E_OUTOFMEMORY;
        if (SUCCEEDED(hr)) {
            g->next = g_generations;
            g_current = g_generations = g;
        } else free(g);
    }
    if (SUCCEEDED(hr)) {
        *device = g_current->device;
        *context = g_current->context;
        ID3D11Device_AddRef(*device);
        ID3D11DeviceContext_AddRef(*context);
        g_current->refs++;
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    return hr;
}

// Consume the caller's device reference. The caller releases its context first.
void bp_win_shared_device_release(ID3D11Device *device) {
    if (!device) return;
    AcquireSRWLockExclusive(&g_graphics_lock);
    BpGraphics **link = &g_generations;
    while (*link && (*link)->device != device) link = &(*link)->next;
    BpGraphics *g = *link;
    bool last = g && --g->refs == 0;
    if (last) {
        *link = g->next;
        if (g_current == g) g_current = NULL;
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    if (!g) fprintf(stderr, "rastra: unknown graphics generation\n");
    if (last) {
        bp_win_transition_shutdown();
        ID3D11DeviceContext_ClearState(g->context);
        ID3D11DeviceContext_Flush(g->context);
        bp_graphics_trim(device);
        ID3D11DeviceContext_Release(g->context);
        ID3D11Device_Release(g->device);
        free(g);
    }
    ID3D11Device_Release(device);
}

void bp_win_device_trim(void) {
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (g_current && ID3D11Device_GetDeviceRemovedReason(g_current->device) == S_OK) {
        ID3D11DeviceContext_ClearState(g_current->context);
        ID3D11DeviceContext_Flush(g_current->context);
        bp_graphics_trim(g_current->device);
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
}

void bp_win_trim_working_set(void) {
    if (!SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1)) {
        fprintf(stderr, "rastra: working set trim failed: %lu\n", GetLastError());
    }
}
