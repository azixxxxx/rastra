#ifndef _WIN32_WINNT
#define _WIN32_WINNT 0x0A00u
#endif
#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <d3d11.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wchar.h>
#include "bp_ui_d3d11_compiler.h"
#include "bp_ui_d3d11_dxbc_gen.h"
#include "bp_ui_d3d11_shaders.h"
// D3DCOMPILE_OPTIMIZATION_LEVEL1 == 0 in Windows SDK d3dcompiler.h ((1u << 14) is LEVEL0 / /O0).
#define BP_UI_D3DCOMPILE_OPT_L1 0u
#define BP_UI_D3D_MAX_DXBC_BYTES (16u * 1024u * 1024u)
#define BP_UI_D3D_COMPILER_IDLE_MS 3000u
#define BP_UI_DXBC_MAX_INFLIGHT 2u
typedef HRESULT (WINAPI *BpUiD3DCompileFn)(
    LPCVOID, SIZE_T, LPCSTR, const D3D_SHADER_MACRO *, ID3DInclude *,
    LPCSTR, LPCSTR, UINT, UINT, ID3DBlob **, ID3DBlob **);
static SRWLOCK g_ui_comp_lock = SRWLOCK_INIT;
static HMODULE g_ui_comp_mod = NULL;
static BpUiD3DCompileFn g_ui_comp_fn = NULL;
static uint32_t g_ui_comp_active = 0u;
static uint64_t g_ui_comp_last_ms = 0u;
HRESULT bp_ui_d3d_compile_owned(const char *src, size_t len, const char *source_name,
    const char *entry, const char *profile, uint8_t **out_bytes, size_t *out_len) {
    if (!src || !len || !entry || !profile || !out_bytes || !out_len) return E_INVALIDARG;
    *out_bytes = NULL; *out_len = 0u;
    BpUiD3DCompileFn fn = NULL;
    AcquireSRWLockExclusive(&g_ui_comp_lock);
    if (!g_ui_comp_fn) {
        if (!g_ui_comp_mod) g_ui_comp_mod = LoadLibraryExW(L"d3dcompiler_47.dll", NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (g_ui_comp_mod) g_ui_comp_fn = (BpUiD3DCompileFn)(void *)GetProcAddress(g_ui_comp_mod, "D3DCompile");
        if (!g_ui_comp_fn) {
            HMODULE bad = g_ui_comp_mod; g_ui_comp_mod = NULL;
            ReleaseSRWLockExclusive(&g_ui_comp_lock); if (bad) FreeLibrary(bad); return E_FAIL;
        }
    }
    g_ui_comp_active += 1u; fn = g_ui_comp_fn;
    ReleaseSRWLockExclusive(&g_ui_comp_lock);
    ID3DBlob *blob = NULL, *err = NULL;
    HRESULT hr = fn(src, len, source_name, NULL, NULL, entry, profile, BP_UI_D3DCOMPILE_OPT_L1, 0u, &blob, &err);
    if (err) {
        const char *msg = (const char *)err->lpVtbl->GetBufferPointer(err); SIZE_T esz = err->lpVtbl->GetBufferSize(err);
        if (msg && esz > 0u) {
            size_t n = esz > 4096u ? 4096u : (size_t)esz;
            while (n > 0u && (msg[n - 1u] == '\0' || msg[n - 1u] == '\n' || msg[n - 1u] == '\r')) --n;
            if (n > 0u) fprintf(stderr, "rastra UI HLSL %s (%s/%s): %.*s\n", FAILED(hr) ? "error" : "warning", entry, profile, (int)n, msg);
        }
        IUnknown_Release((IUnknown *)err); err = NULL;
    }
    if (SUCCEEDED(hr) && blob) {
        const void *ptr = blob->lpVtbl->GetBufferPointer(blob); SIZE_T sz = blob->lpVtbl->GetBufferSize(blob);
        if (!ptr || sz == 0u || sz > BP_UI_D3D_MAX_DXBC_BYTES) hr = E_FAIL;
        else { uint8_t *copy = (uint8_t *)malloc(sz); if (!copy) hr = E_OUTOFMEMORY; else { memcpy(copy, ptr, sz); *out_bytes = copy; *out_len = (size_t)sz; } }
    } else if (SUCCEEDED(hr)) hr = E_FAIL;
    if (blob) { IUnknown_Release((IUnknown *)blob); blob = NULL; }
    AcquireSRWLockExclusive(&g_ui_comp_lock);
    if (g_ui_comp_active > 0u) g_ui_comp_active -= 1u;
    g_ui_comp_last_ms = (uint64_t)GetTickCount64();
    ReleaseSRWLockExclusive(&g_ui_comp_lock);
    return hr;
}

static HRESULT bp_ui_d3d_mk_ui_shader(ID3D11Device *dev, const char *entry, const char *profile,
    const uint8_t *pre, size_t pre_len, IUnknown **out, BOOL vertex) {
    uint8_t *owned = NULL; size_t len = pre_len; const uint8_t *bytes = pre; HRESULT hr = S_OK;
    if (!bytes || !len) {
        hr = bp_ui_d3d_compile_owned(bp_ui_d3d11_hlsl, strlen(bp_ui_d3d11_hlsl),
            "bp_ui.hlsl", entry, profile, &owned, &len);
        bytes = owned;
    }
    if (SUCCEEDED(hr) && vertex) hr = ID3D11Device_CreateVertexShader(dev, bytes, len, NULL, (ID3D11VertexShader **)out);
    else if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(dev, bytes, len, NULL, (ID3D11PixelShader **)out);
    free(owned); return hr;
}

HRESULT bp_ui_d3d_create_ui_shaders(ID3D11Device *dev, ID3D11VertexShader **out_ui_vs,
    ID3D11VertexShader **out_blur_vs, ID3D11PixelShader **out_ui_ps, ID3D11PixelShader **out_blur_ps) {
    if (!dev || !out_ui_vs || !out_blur_vs || !out_ui_ps || !out_blur_ps) return E_INVALIDARG;
#if BP_UI_HAS_UI_DXBC
    HRESULT hr = bp_ui_d3d_mk_ui_shader(dev, "ui_vs", "vs_5_0", bp_ui_dxbc_ui_vs, sizeof(bp_ui_dxbc_ui_vs), (IUnknown **)out_ui_vs, TRUE);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_mk_ui_shader(dev, "blur_vs", "vs_5_0", bp_ui_dxbc_blur_vs, sizeof(bp_ui_dxbc_blur_vs), (IUnknown **)out_blur_vs, TRUE);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_mk_ui_shader(dev, "ui_fs", "ps_5_0", bp_ui_dxbc_ui_ps, sizeof(bp_ui_dxbc_ui_ps), (IUnknown **)out_ui_ps, FALSE);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_mk_ui_shader(dev, "blur_fs", "ps_5_0", bp_ui_dxbc_blur_ps, sizeof(bp_ui_dxbc_blur_ps), (IUnknown **)out_blur_ps, FALSE);
#else
    HRESULT hr = bp_ui_d3d_mk_ui_shader(dev, "ui_vs", "vs_5_0", NULL, 0, (IUnknown **)out_ui_vs, TRUE);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_mk_ui_shader(dev, "blur_vs", "vs_5_0", NULL, 0, (IUnknown **)out_blur_vs, TRUE);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_mk_ui_shader(dev, "ui_fs", "ps_5_0", NULL, 0, (IUnknown **)out_ui_ps, FALSE);
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_mk_ui_shader(dev, "blur_fs", "ps_5_0", NULL, 0, (IUnknown **)out_blur_ps, FALSE);
#endif
    return hr;
}

void bp_ui_d3d_compiler_trim(bool force) {
    AcquireSRWLockShared(&g_ui_comp_lock);
    bool loaded = g_ui_comp_mod != NULL; uint32_t active = g_ui_comp_active; uint64_t last_ms = g_ui_comp_last_ms;
    ReleaseSRWLockShared(&g_ui_comp_lock);
    if (!loaded || active != 0u) return;
    if (!force && ((uint64_t)GetTickCount64() - last_ms) < BP_UI_D3D_COMPILER_IDLE_MS) return;

    HMODULE to_free = NULL;
    AcquireSRWLockExclusive(&g_ui_comp_lock);
    if (g_ui_comp_mod && g_ui_comp_active == 0u
        && (force || ((uint64_t)GetTickCount64() - g_ui_comp_last_ms) >= BP_UI_D3D_COMPILER_IDLE_MS)) {
        to_free = g_ui_comp_mod; g_ui_comp_mod = NULL; g_ui_comp_fn = NULL;
    }
    ReleaseSRWLockExclusive(&g_ui_comp_lock);
    if (to_free) FreeLibrary(to_free);
}

static uint64_t bp_fnv_bytes(uint64_t h, const void *p, size_t n) {
    const uint8_t *b = (const uint8_t *)p;
    for (size_t i = 0; i < n; ++i) { h ^= b[i]; h *= 1099511628211ULL; }
    return h;
}
static uint64_t bp_fnv_str(uint64_t h, const char *s) {
    uint8_t sep = 0xFFu; h = bp_fnv_bytes(h, &sep, 1u);
    return s ? bp_fnv_bytes(h, s, strlen(s)) : h;
}
uint64_t bp_ui_dxbc_hash(const char *src, size_t len, const char *vs_entry,
    const char *ps_entry, const char *vs_profile, const char *ps_profile) {
    uint32_t flags = BP_UI_D3DCOMPILE_OPT_L1;
    uint64_t h = bp_fnv_bytes(14695981039346656037ULL, src, len);
    h = bp_fnv_str(h, vs_entry); h = bp_fnv_str(h, ps_entry);
    h = bp_fnv_str(h, vs_profile); h = bp_fnv_str(h, ps_profile);
    return bp_fnv_bytes(h, &flags, sizeof(flags)) ^ (uint64_t)len;
}
static uint64_t bp_ui_dxbc_mix_key(uint64_t hash, const char *vs_e, const char *ps_e) {
    uint32_t flags = BP_UI_D3DCOMPILE_OPT_L1;
    uint64_t h = bp_fnv_bytes(14695981039346656037ULL, &hash, sizeof(hash));
    h = bp_fnv_str(h, vs_e); h = bp_fnv_str(h, ps_e);
    h = bp_fnv_str(h, "vs_5_0"); h = bp_fnv_str(h, "ps_5_0");
    return bp_fnv_bytes(h, &flags, sizeof(flags));
}
enum { BP_SLOT_EMPTY = 0, BP_SLOT_RUNNING = 1, BP_SLOT_READY = 2, BP_SLOT_FAILED = 3 };
typedef struct BpUiDxbcSlot {
    uint64_t hash, gen; size_t len, vs_len, ps_len; HRESULT hr; uint8_t state; uint8_t *vs, *ps;
} BpUiDxbcSlot;
typedef struct BpUiDxbcQueued {
    bool active; char *src; size_t len; uint64_t hash, gen; char vs_entry[32], ps_entry[32];
} BpUiDxbcQueued;
struct BpUiDxbcPool {
    SRWLOCK lock; volatile LONG refs; bool destroyed; uint32_t inflight; uint64_t gen; HWND wake_hwnd;
    BpUiDxbcSlot slots[2]; BpUiDxbcQueued queued[2];
};
typedef struct BpUiDxbcJob {
    BpUiDxbcPool *pool; char *src; size_t len; uint64_t hash, gen; bool is_fx; char vs_entry[32], ps_entry[32];
} BpUiDxbcJob;

static void bp_ui_dxbc_slot_clear(BpUiDxbcSlot *s) { free(s->vs); free(s->ps); memset(s, 0, sizeof(*s)); }
static void bp_ui_dxbc_queued_clear(BpUiDxbcQueued *q) { free(q->src); memset(q, 0, sizeof(*q)); }
static void bp_ui_dxbc_pool_release(BpUiDxbcPool *pool) {
    if (InterlockedDecrement(&pool->refs) == 0) {
        bp_ui_dxbc_slot_clear(&pool->slots[0]); bp_ui_dxbc_slot_clear(&pool->slots[1]);
        bp_ui_dxbc_queued_clear(&pool->queued[0]); bp_ui_dxbc_queued_clear(&pool->queued[1]); free(pool);
    }
}
BpUiDxbcPool *bp_ui_dxbc_pool_create(void) {
    BpUiDxbcPool *pool = (BpUiDxbcPool *)calloc(1u, sizeof(*pool)); if (!pool) return NULL;
    InitializeSRWLock(&pool->lock); pool->refs = 1; pool->gen = 1u; return pool;
}
void bp_ui_dxbc_pool_set_wake_hwnd(BpUiDxbcPool *pool, HWND hwnd) {
    if (!pool) return;
    AcquireSRWLockExclusive(&pool->lock); pool->wake_hwnd = hwnd; ReleaseSRWLockExclusive(&pool->lock);
}
void bp_ui_dxbc_pool_invalidate(BpUiDxbcPool *pool) {
    if (!pool) return;
    AcquireSRWLockExclusive(&pool->lock);
    pool->gen += 1u; bp_ui_dxbc_slot_clear(&pool->slots[0]); bp_ui_dxbc_slot_clear(&pool->slots[1]);
    bp_ui_dxbc_queued_clear(&pool->queued[0]); bp_ui_dxbc_queued_clear(&pool->queued[1]);
    ReleaseSRWLockExclusive(&pool->lock);
}
void bp_ui_dxbc_pool_destroy(BpUiDxbcPool *pool) {
    if (!pool) return;
    AcquireSRWLockExclusive(&pool->lock);
    pool->destroyed = true; pool->gen += 1u; pool->wake_hwnd = NULL;
    bp_ui_dxbc_slot_clear(&pool->slots[0]); bp_ui_dxbc_slot_clear(&pool->slots[1]);
    bp_ui_dxbc_queued_clear(&pool->queued[0]); bp_ui_dxbc_queued_clear(&pool->queued[1]);
    ReleaseSRWLockExclusive(&pool->lock);
    bp_ui_dxbc_pool_release(pool);
}
static BpUiDxbcJob *bp_ui_dxbc_pop_queued_locked(BpUiDxbcPool *pool, HWND *wake) {
    if (pool->destroyed || pool->inflight >= BP_UI_DXBC_MAX_INFLIGHT) return NULL;
    for (int i = 0; i < 2; ++i) {
        int ch = i == 0 ? 1 : 0;
        BpUiDxbcQueued *q = &pool->queued[ch];
        if (!q->active || q->gen != pool->gen) { bp_ui_dxbc_queued_clear(q); continue; }
        BpUiDxbcJob *job = (BpUiDxbcJob *)calloc(1u, sizeof(*job));
        if (!job) {
            BpUiDxbcSlot *ns = &pool->slots[ch]; bp_ui_dxbc_slot_clear(ns);
            ns->hash = q->hash; ns->len = q->len; ns->gen = q->gen; ns->state = BP_SLOT_FAILED; ns->hr = E_OUTOFMEMORY;
            bp_ui_dxbc_queued_clear(q); if (wake && !*wake) *wake = pool->wake_hwnd; continue;
        }
        job->pool = pool; job->src = q->src; job->len = q->len; job->hash = q->hash; job->gen = q->gen; job->is_fx = ch == 1;
        memcpy(job->vs_entry, q->vs_entry, sizeof(job->vs_entry)); memcpy(job->ps_entry, q->ps_entry, sizeof(job->ps_entry));
        q->src = NULL; memset(q, 0, sizeof(*q));
        BpUiDxbcSlot *ns = &pool->slots[ch]; bp_ui_dxbc_slot_clear(ns);
        ns->hash = job->hash; ns->len = job->len; ns->gen = job->gen; ns->state = BP_SLOT_RUNNING;
        pool->inflight += 1u; InterlockedIncrement(&pool->refs); return job;
    }
    return NULL;
}
static VOID CALLBACK bp_ui_dxbc_worker(PTP_CALLBACK_INSTANCE inst, PVOID ctx) {
    (void)inst;
    BpUiDxbcJob *job = (BpUiDxbcJob *)ctx; BpUiDxbcPool *pool = job->pool;
    uint8_t *vs = NULL, *ps = NULL; size_t vs_len = 0u, ps_len = 0u;
    HRESULT hr = bp_ui_d3d_compile_owned(job->src, job->len, "preview.hlsl", job->vs_entry, "vs_5_0", &vs, &vs_len);
    AcquireSRWLockShared(&pool->lock);
    BpUiDxbcSlot *current = &pool->slots[job->is_fx ? 1 : 0];
    bool wanted = !pool->destroyed && pool->gen == job->gen && current->gen == job->gen
        && current->hash == job->hash && current->len == job->len;
    ReleaseSRWLockShared(&pool->lock);
    if (SUCCEEDED(hr) && wanted) hr = bp_ui_d3d_compile_owned(job->src, job->len, "preview.hlsl", job->ps_entry, "ps_5_0", &ps, &ps_len);
    if (FAILED(hr)) { free(vs); free(ps); vs = ps = NULL; vs_len = ps_len = 0u; }

    HWND wake = NULL; BpUiDxbcJob *next_job = NULL;
    AcquireSRWLockExclusive(&pool->lock);
    if (pool->inflight > 0u) pool->inflight -= 1u;
    BpUiDxbcSlot *s = &pool->slots[job->is_fx ? 1 : 0];
    if (wanted && !pool->destroyed && pool->gen == job->gen && s->gen == job->gen
        && s->hash == job->hash && s->len == job->len && s->state == BP_SLOT_RUNNING) {
        if (SUCCEEDED(hr) && vs && ps) {
            s->vs = vs; s->vs_len = vs_len; s->ps = ps; s->ps_len = ps_len; s->state = BP_SLOT_READY; vs = ps = NULL;
        } else { s->state = BP_SLOT_FAILED; s->hr = hr; }
        wake = pool->wake_hwnd;
    }
    next_job = bp_ui_dxbc_pop_queued_locked(pool, &wake);
    if (wake) (void)PostMessageW(wake, BP_UI_WM_DXBC_WAKE, 0, 0);
    ReleaseSRWLockExclusive(&pool->lock);

    if (next_job && !TrySubmitThreadpoolCallback(bp_ui_dxbc_worker, next_job, NULL)) {
        AcquireSRWLockExclusive(&pool->lock);
        if (pool->inflight > 0u) pool->inflight -= 1u;
        BpUiDxbcSlot *ns = &pool->slots[next_job->is_fx ? 1 : 0];
        if (ns->gen == next_job->gen && ns->hash == next_job->hash && ns->len == next_job->len) {
            bp_ui_dxbc_slot_clear(ns);
            ns->hash = next_job->hash; ns->len = next_job->len; ns->gen = next_job->gen; ns->state = BP_SLOT_FAILED; ns->hr = E_FAIL;
            if (!wake && pool->wake_hwnd) (void)PostMessageW(pool->wake_hwnd, BP_UI_WM_DXBC_WAKE, 0, 0);
        }
        ReleaseSRWLockExclusive(&pool->lock);
        free(next_job->src); free(next_job); bp_ui_dxbc_pool_release(pool);
    }
    free(vs); free(ps); free(job->src); free(job); bp_ui_dxbc_pool_release(pool);
}
BpUiDxbcStatus bp_ui_dxbc_pool_poll_or_start(BpUiDxbcPool *pool, bool is_fx, uint64_t hash,
    const char *src, size_t len, const char *vs_entry, const char *ps_entry,
    uint8_t **out_vs, size_t *out_vs_len, uint8_t **out_ps, size_t *out_ps_len) {
    if (!pool || !src || !len || !vs_entry || !ps_entry || !out_vs || !out_vs_len || !out_ps || !out_ps_len
        || strlen(vs_entry) >= 32u || strlen(ps_entry) >= 32u) return BP_UI_DXBC_FAILED;
    *out_vs = NULL; *out_vs_len = 0u; *out_ps = NULL; *out_ps_len = 0u;
    hash = bp_ui_dxbc_mix_key(hash, vs_entry, ps_entry);

    AcquireSRWLockExclusive(&pool->lock);
    if (pool->destroyed) { ReleaseSRWLockExclusive(&pool->lock); return BP_UI_DXBC_FAILED; }
    int ch = is_fx ? 1 : 0; BpUiDxbcSlot *s = &pool->slots[ch]; BpUiDxbcQueued *q = &pool->queued[ch];
    if (s->gen == pool->gen && s->hash == hash && s->len == len) {
        if (s->state == BP_SLOT_READY) {
            *out_vs = s->vs; *out_vs_len = s->vs_len; *out_ps = s->ps; *out_ps_len = s->ps_len;
            s->vs = s->ps = NULL; memset(s, 0, sizeof(*s)); bp_ui_dxbc_queued_clear(q);
            ReleaseSRWLockExclusive(&pool->lock); return BP_UI_DXBC_READY;
        }
        if (s->state == BP_SLOT_FAILED && s->hr == E_OUTOFMEMORY) {
            bp_ui_dxbc_slot_clear(s);
        } else {
            uint8_t st = s->state; bp_ui_dxbc_queued_clear(q);
            ReleaseSRWLockExclusive(&pool->lock); return st == BP_SLOT_RUNNING ? BP_UI_DXBC_PENDING : BP_UI_DXBC_FAILED;
        }
    }
    if (q->active && q->gen == pool->gen && q->hash == hash && q->len == len) {
        ReleaseSRWLockExclusive(&pool->lock); return BP_UI_DXBC_PENDING;
    }
    bp_ui_dxbc_slot_clear(s); bp_ui_dxbc_queued_clear(q);
    if (pool->inflight >= BP_UI_DXBC_MAX_INFLIGHT) {
        char *copy = (char *)malloc(len);
        if (!copy) { ReleaseSRWLockExclusive(&pool->lock); return BP_UI_DXBC_FAILED; }
        memcpy(copy, src, len);
        q->active = true; q->src = copy; q->len = len; q->hash = hash; q->gen = pool->gen;
        snprintf(q->vs_entry, sizeof(q->vs_entry), "%s", vs_entry); snprintf(q->ps_entry, sizeof(q->ps_entry), "%s", ps_entry);
        ReleaseSRWLockExclusive(&pool->lock); return BP_UI_DXBC_PENDING;
    }

    BpUiDxbcJob *job = (BpUiDxbcJob *)calloc(1u, sizeof(*job)); char *copy = job ? (char *)malloc(len) : NULL;
    if (!job || !copy) { free(copy); free(job); ReleaseSRWLockExclusive(&pool->lock); return BP_UI_DXBC_FAILED; }
    memcpy(copy, src, len);
    job->pool = pool; job->src = copy; job->len = len; job->hash = hash; job->gen = pool->gen; job->is_fx = is_fx;
    snprintf(job->vs_entry, sizeof(job->vs_entry), "%s", vs_entry); snprintf(job->ps_entry, sizeof(job->ps_entry), "%s", ps_entry);

    s->hash = hash; s->len = len; s->gen = pool->gen; s->state = BP_SLOT_RUNNING;
    pool->inflight += 1u; InterlockedIncrement(&pool->refs);
    ReleaseSRWLockExclusive(&pool->lock);

    if (!TrySubmitThreadpoolCallback(bp_ui_dxbc_worker, job, NULL)) {
        AcquireSRWLockExclusive(&pool->lock);
        if (pool->inflight > 0u) pool->inflight -= 1u;
        if (s->gen == job->gen && s->hash == hash && s->len == len) bp_ui_dxbc_slot_clear(s);
        ReleaseSRWLockExclusive(&pool->lock);
        free(job->src); free(job); bp_ui_dxbc_pool_release(pool); return BP_UI_DXBC_FAILED;
    }
    return BP_UI_DXBC_PENDING;
}

typedef struct BpUiDelaySlot { wchar_t name[32]; HMODULE mod; } BpUiDelaySlot;
static SRWLOCK g_ui_delay_lock = SRWLOCK_INIT;
static BpUiDelaySlot g_ui_delay_slots[16];
static size_t g_ui_delay_count;

bool bp_ui_win_dll_ready(const wchar_t *name) {
    if (!name || !*name) return false; size_t len = wcslen(name); if (len >= 32u) return false;
    AcquireSRWLockShared(&g_ui_delay_lock);
    for (size_t i = 0; i < g_ui_delay_count; ++i)
        if (_wcsicmp(g_ui_delay_slots[i].name, name) == 0) { bool ok = g_ui_delay_slots[i].mod != NULL; ReleaseSRWLockShared(&g_ui_delay_lock); return ok; }
    ReleaseSRWLockShared(&g_ui_delay_lock);
    HMODULE mod = NULL;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN, name, &mod) || !mod) {
        mod = LoadLibraryExW(name, NULL, LOAD_LIBRARY_SEARCH_SYSTEM32);
        if (!mod) { fprintf(stderr, "rastra UI: delay-load %ls failed: %lu\n", name, (unsigned long)GetLastError()); return false; }
        HMODULE pin = NULL;
        if (GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, (LPCWSTR)mod, &pin) && pin) mod = pin;
        else fprintf(stderr, "rastra UI: pin %ls failed: %lu\n", name, (unsigned long)GetLastError());
    }
    AcquireSRWLockExclusive(&g_ui_delay_lock);
    for (size_t i = 0; i < g_ui_delay_count; ++i)
        if (_wcsicmp(g_ui_delay_slots[i].name, name) == 0) { ReleaseSRWLockExclusive(&g_ui_delay_lock); return true; }
    if (g_ui_delay_count < 16u) { wmemcpy(g_ui_delay_slots[g_ui_delay_count].name, name, len + 1u); g_ui_delay_slots[g_ui_delay_count++].mod = mod; }
    ReleaseSRWLockExclusive(&g_ui_delay_lock); return true;
}
