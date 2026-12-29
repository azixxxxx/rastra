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

static SRWLOCK g_graphics_lock = SRWLOCK_INIT;
static CONDITION_VARIABLE g_graphics_cv = CONDITION_VARIABLE_INIT;
// A video upgrade or reset retires the current generation. Healthy zero-ref
// devices remain reusable for RASTRA_GRAPHICS_GRACE_MS (default 2000ms) so
// rapid shader/photo switches avoid recreating the Intel UMD pool.
#define BP_GRAPHICS_MAX_REUSE 48u
typedef struct BpGraphics {
    ID3D11Device *device;
    ID3D11DeviceContext *context;
    unsigned refs;
    uint32_t uses;
    bool video;
    bool retiring;
    bool retired;
    bool invalidated;
    uint64_t retired_at_ms;
    struct BpGraphics *next;
} BpGraphics;
static BpGraphics *g_current, *g_generations;

static uint64_t bp_graphics_now_ms(void) {
    return bp_win_now_us() / 1000ULL;
}

static uint64_t bp_graphics_grace_ms(void) {
    const char *env = getenv("RASTRA_GRAPHICS_GRACE_MS");
    if (!env || env[0] < '0' || env[0] > '9') return 2000ULL;
    char *end = NULL;
    unsigned long long val = strtoull(env, &end, 10);
    if (!end || *end != '\0') return 2000ULL;
    return val > 60000ULL ? 60000ULL : (uint64_t)val;
}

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
    if (!bp_win_dll_ready(L"d3d11.dll") || !bp_win_dll_ready(L"dxgi.dll")) return E_FAIL;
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

static void bp_graphics_destroy_list(BpGraphics *list) {
    while (list) {
        BpGraphics *g = list;
        list = g->next;
        bp_win_transition_shutdown();
        if (g->context) {
            ID3D11DeviceContext_ClearState(g->context);
            ID3D11DeviceContext_Flush(g->context);
        }
        if (g->device) bp_graphics_trim(g->device);
        if (g->context) ID3D11DeviceContext_Release(g->context);
        if (g->device) ID3D11Device_Release(g->device);
        free(g);
    }
}

void bp_win_shared_device_invalidate(ID3D11Device *dead) {
    if (!dead) return;
    BpGraphics *to_destroy = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (g_current && dead == g_current->device) g_current = NULL;
    BpGraphics **link = &g_generations;
    while (*link) {
        BpGraphics *g = *link;
        if (g->device == dead) {
            g->invalidated = true;
            if (g->refs == 0u && g->retired) {
                *link = g->next;
                g->next = to_destroy;
                to_destroy = g;
                continue;
            }
        }
        link = &(*link)->next;
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    bp_graphics_destroy_list(to_destroy);
}

static void bp_graphics_wait_retiring_locked(void) {
    for (;;) {
        bool busy = false;
        for (BpGraphics *it = g_generations; it; it = it->next) {
            if (it->retiring) { busy = true; break; }
        }
        if (!busy) return;
        SleepConditionVariableSRW(&g_graphics_cv, &g_graphics_lock, INFINITE, 0);
    }
}

HRESULT bp_win_shared_device(ID3D11Device **device, ID3D11DeviceContext **context, bool video) {
    if (!device || !context) return E_INVALIDARG;
    *device = NULL; *context = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    bp_graphics_wait_retiring_locked();
    if (g_current && (g_current->invalidated || g_current->uses >= BP_GRAPHICS_MAX_REUSE ||
        ID3D11Device_GetDeviceRemovedReason(g_current->device) != S_OK)) {
        g_current->invalidated = true;
        g_current = NULL;
    }
    HRESULT hr = S_OK;
    if (!g_current || (video && !g_current->video)) {
        for (BpGraphics *it = g_generations; it; it = it->next) {
            if (it->device && it->context && !it->invalidated &&
                it->uses < BP_GRAPHICS_MAX_REUSE && (!video || it->video) &&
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
        g_current->retired = false;
        g_current->retired_at_ms = 0;
        *device = g_current->device;
        *context = g_current->context;
        ID3D11Device_AddRef(*device);
        ID3D11DeviceContext_AddRef(*context);
        g_current->refs++;
        g_current->uses++;
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    return hr;
}

// Consume the caller's device reference. The caller releases its context first.
void bp_win_shared_device_release(ID3D11Device *device) {
    if (!device) return;
    BpGraphics *destroy_now = NULL, *retire_g = NULL;
    ID3D11Device *flush_dev = NULL; ID3D11DeviceContext *flush_ctx = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    BpGraphics **link = &g_generations;
    while (*link && (*link)->device != device) link = &(*link)->next;
    BpGraphics *g = *link;
    if (g && g->refs > 0u && --g->refs == 0u) {
        uint64_t grace_ms = bp_graphics_grace_ms();
        bool healthy = !g->invalidated && g->uses < BP_GRAPHICS_MAX_REUSE &&
            ID3D11Device_GetDeviceRemovedReason(g->device) == S_OK;
        if (grace_ms > 0u && healthy) {
            g->retiring = true; retire_g = g;
            flush_dev = g->device; flush_ctx = g->context;
            ID3D11Device_AddRef(flush_dev); ID3D11DeviceContext_AddRef(flush_ctx);
        } else {
            *link = g->next;
            if (g_current == g) g_current = NULL;
            g->next = NULL; destroy_now = g;
        }
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    if (!g) fprintf(stderr, "rastra: unknown graphics generation\n");
    if (retire_g) {
        bp_win_transition_shutdown();
        ID3D11DeviceContext_ClearState(flush_ctx);
        ID3D11DeviceContext_Flush(flush_ctx);
        bp_graphics_trim(flush_dev);
        ID3D11DeviceContext_Release(flush_ctx);
        ID3D11Device_Release(flush_dev);
        AcquireSRWLockExclusive(&g_graphics_lock);
        retire_g->retiring = false;
        if (retire_g->invalidated || ID3D11Device_GetDeviceRemovedReason(retire_g->device) != S_OK) {
            BpGraphics **rlink = &g_generations;
            while (*rlink && *rlink != retire_g) rlink = &(*rlink)->next;
            if (*rlink == retire_g) *rlink = retire_g->next;
            if (g_current == retire_g) g_current = NULL;
            retire_g->next = NULL;
            destroy_now = retire_g;
        } else {
            retire_g->retired = true;
            retire_g->retired_at_ms = bp_graphics_now_ms();
        }
        WakeAllConditionVariable(&g_graphics_cv);
        ReleaseSRWLockExclusive(&g_graphics_lock);
    }
    if (destroy_now) bp_graphics_destroy_list(destroy_now);
    ID3D11Device_Release(device);
}

uint64_t bp_win_graphics_expire_wait_ms(void) {
    uint64_t grace_ms = bp_graphics_grace_ms();
    uint64_t now = bp_graphics_now_ms();
    uint64_t wait = UINT64_MAX;
    AcquireSRWLockShared(&g_graphics_lock);
    for (BpGraphics *it = g_generations; it; it = it->next) {
        if (it->refs == 0u && it->retired) {
            uint64_t elapsed = now >= it->retired_at_ms ? (now - it->retired_at_ms) : 0u;
            uint64_t rem = (it->invalidated || grace_ms == 0u || elapsed >= grace_ms)
                ? 0u : (grace_ms - elapsed);
            if (rem < wait) wait = rem;
        }
    }
    ReleaseSRWLockShared(&g_graphics_lock);
    return wait;
}

bool bp_win_graphics_expire(bool force) {
    uint64_t grace_ms = bp_graphics_grace_ms();
    uint64_t now = bp_graphics_now_ms();
    BpGraphics *dead_list = NULL;
    AcquireSRWLockExclusive(&g_graphics_lock);
    if (force) bp_graphics_wait_retiring_locked();
    BpGraphics **link = &g_generations;
    while (*link) {
        BpGraphics *g = *link;
        if (g->refs == 0u && g->retired && !g->retiring) {
            uint64_t elapsed = now >= g->retired_at_ms ? (now - g->retired_at_ms) : 0u;
            if (force || g->invalidated || grace_ms == 0u || elapsed >= grace_ms) {
                *link = g->next;
                if (g_current == g) g_current = NULL;
                g->next = dead_list;
                dead_list = g;
                continue;
            }
        }
        link = &(*link)->next;
    }
    ReleaseSRWLockExclusive(&g_graphics_lock);
    bool expired = dead_list != NULL;
    bp_graphics_destroy_list(dead_list);
    return expired;
}

static void bp_win_device_trim_impl(bool clear_ctx) {
    ID3D11Device *dev = NULL; ID3D11DeviceContext *ctx = NULL;
    AcquireSRWLockShared(&g_graphics_lock);
    if (g_current && !g_current->invalidated && !g_current->retiring && !g_current->retired &&
        ID3D11Device_GetDeviceRemovedReason(g_current->device) == S_OK) {
        dev = g_current->device; ctx = g_current->context;
        ID3D11Device_AddRef(dev); ID3D11DeviceContext_AddRef(ctx);
    }
    ReleaseSRWLockShared(&g_graphics_lock);
    if (dev && ctx) {
        if (clear_ctx) { ID3D11DeviceContext_ClearState(ctx); ID3D11DeviceContext_Flush(ctx); }
        bp_graphics_trim(dev);
    }
    if (ctx) ID3D11DeviceContext_Release(ctx);
    if (dev) ID3D11Device_Release(dev);
}
void bp_win_device_trim(void) { bp_win_device_trim_impl(true); }
void bp_win_device_trim_dxgi(void) { bp_win_device_trim_impl(false); }

void bp_win_trim_working_set(void) {
    if (!SetProcessWorkingSetSize(GetCurrentProcess(), (SIZE_T)-1, (SIZE_T)-1)) {
        fprintf(stderr, "rastra: working set trim failed: %lu\n", GetLastError());
    }
}
