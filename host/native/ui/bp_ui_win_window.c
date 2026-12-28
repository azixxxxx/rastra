#define _WIN32_WINNT 0x0A00u
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <windowsx.h>
#include <shellapi.h>
#include <d3d11.h>
#include <dxgi1_3.h>
#include <wincodec.h>
#include <objbase.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "bp_ui.h"
#include "bp_ui_assets.h"
#include "bp_ui_d3d11_compiler.h"
#include "bp_ui_d3d11_preview.h"
#include "bp_ui_dwrite_c.h"

static volatile LONG g_png_seq;
static const IID BP_UI_IID_IDXGIDevice = {0x54ec77fau, 0x1377u, 0x44e6u, {0x8cu, 0x32u, 0x88u, 0xfdu, 0x5fu, 0x44u, 0xc8u, 0x4cu}};
static const IID BP_UI_IID_IDXGIAdapter = {0x2411e7e1u, 0x12acu, 0x4ccfu, {0xbdu, 0x14u, 0x97u, 0x98u, 0xe8u, 0x53u, 0x4du, 0xc0u}};
static const IID BP_UI_IID_IDXGIFactory2 = {0x50c83a1cu, 0xe072u, 0x4c48u, {0x87u, 0xb0u, 0x36u, 0x30u, 0xfau, 0x36u, 0xa6u, 0xd0u}};
static const IID BP_UI_IID_IDXGISwapChain2 = {0xa8be2ac4u, 0x199fu, 0x4946u, {0xb3u, 0x31u, 0x79u, 0x59u, 0x9fu, 0xb9u, 0x8du, 0xe7u}};
void bp_ui_win_destroy_gpu(BpUiPresenter *p) {
    if (!p) return; bp_ui_d3d11_preview_destroy(p->preview); p->preview = NULL;
    for (uint32_t i = 0; i <= BP_UI_MAX_IMAGES; ++i) { REL(p->images[i].tex); REL(p->images[i].srv); }
    REL(p->back); REL(p->target); REL(p->target_rt); REL(p->target_srv);
    REL(p->ba); REL(p->ba_rt); REL(p->ba_srv); REL(p->bb); REL(p->bb_rt); REL(p->bb_srv);
    REL(p->noise); REL(p->noise_srv); REL(p->atlas); REL(p->atlas_rt); REL(p->atlas_srv); REL(p->ui_vs); REL(p->blur_vs); REL(p->ui_ps); REL(p->blur_ps);
    REL(p->frame_cb); REL(p->draw_cb); REL(p->lin); REL(p->nearest); REL(p->raster); REL(p->blend); REL(p->ctx); REL(p->dev);
    p->width = p->height = p->atlas_dim = 0; p->cache_valid = false; p->frame_pending = false; memset(p->images, 0, sizeof(p->images));
    bp_ui_d3d_compiler_trim(true);
}
BpUiErr bp_ui_win_init_gpu(BpUiPresenter *p) {
    if (!bp_ui_win_dll_ready(L"d3d11.dll") || !bp_ui_win_dll_ready(L"dxgi.dll")) return BP_UI_ERR_DEVICE;
    const D3D_FEATURE_LEVEL levels[] = {D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0};
    D3D_FEATURE_LEVEL level; UINT flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT; const char *warp = getenv("BP_UI_FORCE_WARP"); HRESULT hr = warp && *warp
        ? D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2, D3D11_SDK_VERSION, &p->dev, &level, &p->ctx)
        : D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_HARDWARE, NULL, flags, levels, 2, D3D11_SDK_VERSION, &p->dev, &level, &p->ctx);
    if (FAILED(hr) && !(warp && *warp)) {
        fprintf(stderr, "rastra UI: hardware D3D11 unavailable, using WARP\n");
        hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL, flags, levels, 2, D3D11_SDK_VERSION, &p->dev, &level, &p->ctx);
    }
    if (SUCCEEDED(hr) && !p->dw) { p->dw = calloc(1, sizeof(*p->dw)); hr = p->dw ? bp_dw_init(p->dw) : E_OUTOFMEMORY; }
    if (SUCCEEDED(hr)) hr = bp_ui_d3d_create_ui_shaders(p->dev, &p->ui_vs, &p->blur_vs, &p->ui_ps, &p->blur_ps);
    D3D11_BUFFER_DESC bd = {16, D3D11_USAGE_DYNAMIC, D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0};
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBuffer(p->dev, &bd, NULL, &p->frame_cb); bd.ByteWidth = (UINT)sizeof(BpDraw);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBuffer(p->dev, &bd, NULL, &p->draw_cb); D3D11_SAMPLER_DESC sd = {0};
    sd.Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR; sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_CLAMP;
    sd.ComparisonFunc = D3D11_COMPARISON_NEVER; sd.MaxLOD = D3D11_FLOAT32_MAX;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateSamplerState(p->dev, &sd, &p->lin);
    sd.Filter = D3D11_FILTER_MIN_MAG_MIP_POINT; sd.AddressU = sd.AddressV = sd.AddressW = D3D11_TEXTURE_ADDRESS_WRAP;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateSamplerState(p->dev, &sd, &p->nearest); D3D11_RASTERIZER_DESC rd = {0};
    rd.FillMode = D3D11_FILL_SOLID; rd.CullMode = D3D11_CULL_NONE; rd.DepthClipEnable = TRUE; rd.ScissorEnable = TRUE;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateRasterizerState(p->dev, &rd, &p->raster);
    D3D11_BLEND_DESC bl = {0}; D3D11_RENDER_TARGET_BLEND_DESC *rb = &bl.RenderTarget[0];
    rb->BlendEnable = TRUE; rb->SrcBlend = D3D11_BLEND_SRC_ALPHA; rb->DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    rb->BlendOp = D3D11_BLEND_OP_ADD; rb->SrcBlendAlpha = D3D11_BLEND_ONE; rb->DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    rb->BlendOpAlpha = D3D11_BLEND_OP_ADD; rb->RenderTargetWriteMask = D3D11_COLOR_WRITE_ENABLE_ALL;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBlendState(p->dev, &bl, &p->blend); uint8_t noise[4096]; bp_ui_generate_blue_noise_64(noise);
    if (SUCCEEDED(hr)) hr = bp_rt(p, 64, 64, DXGI_FORMAT_R8_UNORM, D3D11_BIND_SHADER_RESOURCE, &p->noise, NULL, &p->noise_srv); if (SUCCEEDED(hr)) {
        D3D11_BOX box = {0, 0, 0, 64, 64, 1}; ID3D11DeviceContext_UpdateSubresource(p->ctx, (ID3D11Resource *)p->noise, 0, &box, noise, 64, 4096);
    }
    if (SUCCEEDED(hr)) hr = bp_ui_win_reset_atlas(p, p->scale >= 1.5f ? BP_UI_ATLAS_DIM_HIDPI : BP_UI_ATLAS_DIM);
    if (FAILED(hr)) { bp_ui_win_destroy_gpu(p); return bp_hr(hr); }
    return BP_UI_OK;
}
static BpUiErr bp_png(const uint8_t *rgba, UINT w, UINT h, const char *path) {
    HRESULT ci = CoInitializeEx(NULL, COINIT_MULTITHREADED); bool uninit = SUCCEEDED(ci); if (FAILED(ci) && ci != RPC_E_CHANGED_MODE) return BP_UI_ERR_IO;
    IWICImagingFactory *fac = NULL; IStream *mem = NULL; IWICBitmapEncoder *enc = NULL; IWICBitmapFrameEncode *fr = NULL; BpUiErr err = BP_UI_ERR_IO;
    HRESULT hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER, &IID_IWICImagingFactory, (void **)&fac);
    if (SUCCEEDED(hr)) hr = CreateStreamOnHGlobal(NULL, TRUE, &mem);
    if (SUCCEEDED(hr)) hr = IWICImagingFactory_CreateEncoder(fac, &GUID_ContainerFormatPng, NULL, &enc);
    if (SUCCEEDED(hr)) hr = IWICBitmapEncoder_Initialize(enc, mem, WICBitmapEncoderNoCache);
    if (SUCCEEDED(hr)) hr = IWICBitmapEncoder_CreateNewFrame(enc, &fr, NULL); if (SUCCEEDED(hr)) hr = IWICBitmapFrameEncode_Initialize(fr, NULL);
    if (SUCCEEDED(hr)) hr = IWICBitmapFrameEncode_SetSize(fr, w, h); WICPixelFormatGUID pf = GUID_WICPixelFormat32bppRGBA;
    if (SUCCEEDED(hr)) hr = IWICBitmapFrameEncode_SetPixelFormat(fr, &pf); uint8_t *conv = NULL; const uint8_t *src = rgba;
    if (SUCCEEDED(hr) && IsEqualGUID(&pf, &GUID_WICPixelFormat32bppRGBA)) {
        size_t bytes = (size_t)w * h * 4u; conv = (uint8_t *)malloc(bytes); if (!conv) hr = E_OUTOFMEMORY;
        else { for (size_t i = 0; i < bytes; i += 4u) {
            conv[i] = rgba[i + 2]; conv[i + 1] = rgba[i + 1]; conv[i + 2] = rgba[i]; conv[i + 3] = rgba[i + 3];
        } src = conv; }
    } else if (SUCCEEDED(hr) && !IsEqualGUID(&pf, &GUID_WICPixelFormat32bppBGRA)) hr = E_INVALIDARG;
    if (SUCCEEDED(hr)) hr = IWICBitmapFrameEncode_WritePixels(fr, h, w * 4u, w * h * 4u, (BYTE *)src); free(conv);
    if (SUCCEEDED(hr)) hr = IWICBitmapFrameEncode_Commit(fr); if (SUCCEEDED(hr)) hr = IWICBitmapEncoder_Commit(enc); STATSTG st = {0}; HGLOBAL hg = NULL;
    if (SUCCEEDED(hr)) hr = IStream_Stat(mem, &st, STATFLAG_NONAME); if (SUCCEEDED(hr)) hr = GetHGlobalFromStream(mem, &hg);
    int wn = MultiByteToWideChar(CP_UTF8, 0, path, -1, NULL, 0); WCHAR *final = wn > 0 ? (WCHAR *)malloc((size_t)wn * sizeof(WCHAR)) : NULL, *tmp = NULL;
    if (wn > 0 && final && !MultiByteToWideChar(CP_UTF8, 0, path, -1, final, wn)) { free(final); final = NULL; }
    if (final) {
        size_t n = wcslen(final); tmp = (WCHAR *)malloc((n + 64u) * sizeof(WCHAR));
        if (tmp && swprintf(tmp, n + 64u, L"%s.%lu.%ld.tmp", final, (unsigned long)GetCurrentProcessId(),
            InterlockedIncrement(&g_png_seq)) < 0) { free(tmp); tmp = NULL; }
    }
    if (SUCCEEDED(hr) && hg && tmp && st.cbSize.QuadPart > 0 && st.cbSize.QuadPart <= 256ULL * 1024ULL * 1024ULL) {
        HANDLE file = CreateFileW(tmp, GENERIC_WRITE, 0, NULL, CREATE_NEW, FILE_ATTRIBUTE_TEMPORARY | FILE_FLAG_WRITE_THROUGH, NULL);
        void *ptr = file != INVALID_HANDLE_VALUE ? GlobalLock(hg) : NULL; bool ok = ptr != NULL; DWORD total = (DWORD)st.cbSize.QuadPart, off = 0;
        while (ok && off < total) { DWORD wrote = 0; ok = WriteFile(file, (const uint8_t *)ptr + off, total - off, &wrote, NULL) && wrote > 0; off += wrote; }
        if (ptr) GlobalUnlock(hg); if (file != INVALID_HANDLE_VALUE) CloseHandle(file);
        if (ok && MoveFileExW(tmp, final, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH)) err = BP_UI_OK; else DeleteFileW(tmp);
    } else if (tmp) DeleteFileW(tmp); free(tmp); free(final); REL(fr); REL(enc); REL(mem); REL(fac); if (uninit) CoUninitialize(); return err;
}
BpUiErr bp_ui_presenter_render_headless_png(BpUiPresenter *p, const BpUiCmd *cmds, uint32_t cmd_count, const char *text_buf,
        uint32_t text_len, uint32_t width_px, uint32_t height_px, float scale, const char *out_png_path) {
    if (!p || !out_png_path || !*out_png_path) return BP_UI_ERR_INVALID_ARG; if (p->hwnd) return BP_UI_ERR_UNSUPPORTED;
    BpUiErr e = bp_ensure(p, width_px, height_px); if (e) return e; e = bp_render(p, cmds, cmd_count, text_buf, text_len, scale); if (e) return e;
    D3D11_TEXTURE2D_DESC d = {width_px, height_px, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0}, D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0};
    ID3D11Texture2D *staging = NULL; HRESULT hr = ID3D11Device_CreateTexture2D(p->dev, &d, NULL, &staging); if (FAILED(hr)) return bp_hr(hr);
    ID3D11DeviceContext_CopyResource(p->ctx, (ID3D11Resource *)staging, (ID3D11Resource *)p->target); D3D11_MAPPED_SUBRESOURCE m;
    hr = ID3D11DeviceContext_Map(p->ctx, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &m); if (FAILED(hr)) { REL(staging); return bp_hr(hr); }
    size_t row = (size_t)width_px * 4u; uint8_t *rgba = (uint8_t *)malloc(row * height_px);
    if (!rgba) { ID3D11DeviceContext_Unmap(p->ctx, (ID3D11Resource *)staging, 0); REL(staging); return BP_UI_ERR_OOM; }
    for (UINT y = 0; y < height_px; ++y) memcpy(rgba + (size_t)y * row, (uint8_t *)m.pData + (size_t)y * m.RowPitch, row);
    ID3D11DeviceContext_Unmap(p->ctx, (ID3D11Resource *)staging, 0); REL(staging);
    e = bp_png(rgba, width_px, height_px, out_png_path); free(rgba); return e;
}
HRESULT bp_ui_win_back_resize(BpUiPresenter *p, UINT w, UINT h) {
    if (!p->swap) return E_FAIL; if (!w) w = 1; if (!h) h = 1; DXGI_SWAP_CHAIN_DESC1 d; HRESULT hr = IDXGISwapChain2_GetDesc1(p->swap, &d);
    if (FAILED(hr)) return hr; if (d.Width == w && d.Height == h && p->back) return S_OK; REL(p->back);
    hr = IDXGISwapChain2_ResizeBuffers(p->swap, 0, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT);
    if (FAILED(hr)) return hr; hr = IDXGISwapChain2_GetBuffer(p->swap, 0, &IID_ID3D11Texture2D, (void **)&p->back);
    if (SUCCEEDED(hr)) bp_account(p); return hr;
}
static HRESULT bp_swap_create(BpUiPresenter *p) {
    if (p->waitable) { CloseHandle(p->waitable); p->waitable = NULL; } REL(p->swap); REL(p->back);
    RECT r; GetClientRect(p->hwnd, &r); UINT w = (UINT)(r.right - r.left), h = (UINT)(r.bottom - r.top); if (!w) w = 1; if (!h) h = 1;
    IDXGIDevice *dx = NULL; IDXGIAdapter *ad = NULL; IDXGIFactory2 *fac = NULL;
    HRESULT hr = ID3D11Device_QueryInterface(p->dev, &BP_UI_IID_IDXGIDevice, (void **)&dx);
    if (SUCCEEDED(hr)) hr = IDXGIDevice_GetParent(dx, &BP_UI_IID_IDXGIAdapter, (void **)&ad);
    if (SUCCEEDED(hr)) hr = IDXGIAdapter_GetParent(ad, &BP_UI_IID_IDXGIFactory2, (void **)&fac); IDXGISwapChain1 *sc1 = NULL;
    DXGI_SWAP_CHAIN_DESC1 d = {w, h, DXGI_FORMAT_B8G8R8A8_UNORM, FALSE, {1, 0}, DXGI_USAGE_RENDER_TARGET_OUTPUT, 2,
        DXGI_SCALING_STRETCH, DXGI_SWAP_EFFECT_FLIP_DISCARD, 0, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT};
    if (SUCCEEDED(hr)) hr = IDXGIFactory2_CreateSwapChainForHwnd(fac, (IUnknown *)p->dev, p->hwnd, &d, NULL, NULL, &sc1); REL(fac); REL(ad); REL(dx);
    if (SUCCEEDED(hr)) hr = IDXGISwapChain1_QueryInterface(sc1, &BP_UI_IID_IDXGISwapChain2, (void **)&p->swap); REL(sc1); if (FAILED(hr)) return hr;
    IDXGISwapChain2_SetMaximumFrameLatency(p->swap, 1);
    p->waitable = IDXGISwapChain2_GetFrameLatencyWaitableObject(p->swap); if (!p->waitable) { REL(p->swap); return E_FAIL; }
    hr = IDXGISwapChain2_GetBuffer(p->swap, 0, &IID_ID3D11Texture2D, (void **)&p->back);
    if (FAILED(hr)) { CloseHandle(p->waitable); p->waitable = NULL; REL(p->swap); } return hr;
}
bool bp_ui_win_recover_device(BpUiPresenter *p) {
    if (!p || !p->hwnd || p->recovering) return false; p->recovering = true; ++p->dev_epoch;
    if (p->waitable) CloseHandle(p->waitable); p->waitable = NULL; REL(p->swap); REL(p->back); bp_ui_win_destroy_gpu(p);
    bool ok = bp_ui_win_init_gpu(p) == BP_UI_OK && SUCCEEDED(bp_swap_create(p));
    if (ok) { RECT r; GetClientRect(p->hwnd, &r); ok = bp_ensure(p, r.right > r.left ? (UINT)(r.right - r.left) : 1,
        r.bottom > r.top ? (UINT)(r.bottom - r.top) : 1) == BP_UI_OK; }
    if (!ok) { if (p->waitable) CloseHandle(p->waitable); p->waitable = NULL; REL(p->swap); REL(p->back); bp_ui_win_destroy_gpu(p); }
    p->recovering = false; if (!ok) return false;
    p->cache_valid = false; p->frame_pending = false; bp_push(p, BP_EV_RESIZE, 0, 0, 0, 0, 0); return true;
}
static uint32_t bp_mods(void) {
    return (GetKeyState(VK_SHIFT) & 0x8000 ? BP_MOD_SHIFT : 0) | (GetKeyState(VK_CONTROL) & 0x8000 ? BP_MOD_CTRL : 0)
        | (GetKeyState(VK_MENU) & 0x8000 ? BP_MOD_ALT : 0) | ((GetKeyState(VK_LWIN) & 0x8000 || GetKeyState(VK_RWIN) & 0x8000) ? BP_MOD_SUPER : 0);
}
void bp_push(BpUiPresenter *p, uint32_t type, uint32_t key, float x, float y, float dx, float dy) {
    if (p->ev_count == BP_UI_EV_SLOTS) {
        if (type == BP_EV_MOUSE_MOVE || type == BP_EV_RESIZE) {
            uint32_t i = (p->ev_head + p->ev_count - 1u) % BP_UI_EV_SLOTS;
            if (p->events[i].type == type) { p->events[i].x = x; p->events[i].y = y; p->events[i].dx += dx; p->events[i].dy += dy; return; }
        }
        p->ev_head = (p->ev_head + 1u) % BP_UI_EV_SLOTS; --p->ev_count;
    }
    uint32_t i = (p->ev_head + p->ev_count) % BP_UI_EV_SLOTS; p->events[i] = (BpUiEvent){type, key, bp_mods(), 0, x, y, dx, dy}; ++p->ev_count;
}
static void bp_push_text_cp(BpUiPresenter *p, uint32_t cp, uint32_t mods) {
    if (p->ev_count == BP_UI_EV_SLOTS) { p->ev_head = (p->ev_head + 1u) % BP_UI_EV_SLOTS; --p->ev_count; }
    p->events[(p->ev_head + p->ev_count++) % BP_UI_EV_SLOTS] = (BpUiEvent){BP_EV_TEXT_INPUT, BP_KEY_CHAR, mods, cp, 0, 0, 0, 0};
}
static void bp_char(BpUiPresenter *p, WCHAR c) {
    if (c >= 0xD800u && c <= 0xDBFFu) { if (p->high_surrogate) { p->high_surrogate = 0; bp_char(p, 0xFFFDu); } p->high_surrogate = c; return; }
    uint32_t cp = c; if (p->high_surrogate && c >= 0xDC00u && c <= 0xDFFFu) {
        cp = 0x10000u + ((p->high_surrogate - 0xD800u) << 10) + (c - 0xDC00u); p->high_surrogate = 0;
    } else if (p->high_surrogate) { p->high_surrogate = 0; bp_char(p, 0xFFFDu); }
    else if (c >= 0xDC00u && c <= 0xDFFFu) cp = 0xFFFDu;
    bp_push_text_cp(p, cp, bp_mods());
}
static void bp_paste(BpUiPresenter *p) {
    if (!OpenClipboard(p->hwnd)) return; HANDLE h = GetClipboardData(CF_UNICODETEXT); const WCHAR *s = h ? (const WCHAR *)GlobalLock(h) : NULL;
    if (s) {
        for (uint32_t n = 0; *s && n < BP_UI_EV_SLOTS;) {
            WCHAR c1 = *s++; uint32_t cp = c1;
            if (c1 >= 0xD800u && c1 <= 0xDBFFu && *s >= 0xDC00u && *s <= 0xDFFFu) cp = 0x10000u + ((c1 - 0xD800u) << 10) + (*s++ - 0xDC00u);
            else if (c1 >= 0xD800u && c1 <= 0xDFFFu) cp = 0xFFFDu;
            if (cp >= 0x20u && cp != 0x7Fu) { bp_push_text_cp(p, cp, 0); ++n; }
        }
        GlobalUnlock(h);
    } CloseClipboard();
}
static void bp_fullscreen(BpUiPresenter *p) {
    if (!p->fullscreen) {
        p->restore_style = (DWORD)GetWindowLongPtrW(p->hwnd, GWL_STYLE); GetWindowRect(p->hwnd, &p->restore_rect);
        MONITORINFO mi = { .cbSize = sizeof(mi) }; GetMonitorInfoW(MonitorFromWindow(p->hwnd, MONITOR_DEFAULTTONEAREST), &mi);
        SetWindowLongPtrW(p->hwnd, GWL_STYLE, WS_POPUP | WS_VISIBLE);
        SetWindowPos(p->hwnd, NULL, mi.rcMonitor.left, mi.rcMonitor.top, mi.rcMonitor.right - mi.rcMonitor.left,
            mi.rcMonitor.bottom - mi.rcMonitor.top, SWP_FRAMECHANGED | SWP_NOZORDER); p->fullscreen = true;
    } else {
        SetWindowLongPtrW(p->hwnd, GWL_STYLE, p->restore_style); p->fullscreen = false;
        SetWindowPos(p->hwnd, NULL, p->restore_rect.left, p->restore_rect.top,
            p->restore_rect.right - p->restore_rect.left, p->restore_rect.bottom - p->restore_rect.top, SWP_FRAMECHANGED | SWP_NOZORDER);
    }
    bp_push(p, BP_EV_RESIZE, 0, 0, 0, 0, 0);
}
static void bp_ui_idle_trim(BpUiPresenter *p) {
    bp_ui_d3d_compiler_trim(true); if (p->ctx) { ID3D11DeviceContext_ClearState(p->ctx); ID3D11DeviceContext_Flush(p->ctx); }
    IDXGIDevice3 *dxgi = NULL;
    if (p->dev && SUCCEEDED(ID3D11Device_QueryInterface(p->dev, &IID_IDXGIDevice3, (void **)&dxgi))) { IDXGIDevice3_Trim(dxgi); IDXGIDevice3_Release(dxgi); }
}
static LRESULT CALLBACK bp_wndproc(HWND hwnd, UINT msg, WPARAM wp, LPARAM lp) {
    BpUiPresenter *p = (BpUiPresenter *)GetWindowLongPtrW(hwnd, GWLP_USERDATA);
    if (msg == WM_NCCREATE) { p = (BpUiPresenter *)((CREATESTRUCTW *)lp)->lpCreateParams; SetWindowLongPtrW(hwnd, GWLP_USERDATA, (LONG_PTR)p); }
    if (!p) return DefWindowProcW(hwnd, msg, wp, lp); float x = (float)GET_X_LPARAM(lp), y = (float)GET_Y_LPARAM(lp); switch (msg) {
    case WM_MOUSEMOVE:
        bp_push(p, BP_EV_MOUSE_MOVE, 0, x, y, p->has_last_pos ? x - p->last_x : 0, p->has_last_pos ? y - p->last_y : 0);
        p->last_x = (int32_t)x; p->last_y = (int32_t)y; p->has_last_pos = true; return 0;
    case WM_LBUTTONDOWN: p->last_x = (int32_t)x; p->last_y = (int32_t)y; p->has_last_pos = true;
        p->mouse_captured = true; SetCapture(hwnd); bp_push(p, BP_EV_MOUSE_DOWN, 0, x, y, 0, 0); return 0;
    case WM_LBUTTONUP: p->mouse_captured = false; if (GetCapture() == hwnd) ReleaseCapture(); bp_push(p, BP_EV_MOUSE_UP, 0, x, y, 0, 0); return 0;
    case WM_CAPTURECHANGED:
        if ((HWND)lp != hwnd && p->mouse_captured) { p->mouse_captured = false; bp_push(p, BP_EV_MOUSE_UP, 0, (float)p->last_x, (float)p->last_y, 0, 0); }
        return 0;
    case WM_MOUSEWHEEL: case WM_MOUSEHWHEEL: {
        POINT pt = {GET_X_LPARAM(lp), GET_Y_LPARAM(lp)}; ScreenToClient(hwnd, &pt); float d = (float)GET_WHEEL_DELTA_WPARAM(wp) / 120.0f;
        bp_push(p, BP_EV_SCROLL, 0, (float)pt.x, (float)pt.y, msg == WM_MOUSEHWHEEL ? d : 0, msg == WM_MOUSEWHEEL ? d : 0); return 0;
    }
    case WM_KEYDOWN:
        if (wp == VK_F11) { bp_fullscreen(p); return 0; }
        if ((GetKeyState(VK_CONTROL) & 0x8000) && !(GetKeyState(VK_MENU) & 0x8000)) {
            if (wp == 'V') { bp_paste(p); return 0; }
            if (wp == '1' || wp == '2' || wp == '3' || wp == 'F') { bp_push_text_cp(p, (uint32_t)wp, bp_mods()); return 0; }
        }
        { uint32_t k = BP_KEY_NONE;
          switch (wp) { case VK_ESCAPE:k=BP_KEY_ESCAPE;break;case VK_RETURN:k=BP_KEY_ENTER;break;case VK_TAB:k=BP_KEY_TAB;break;
            case VK_BACK:k=BP_KEY_BACKSP;break;case VK_UP:k=BP_KEY_UP;break;case VK_DOWN:k=BP_KEY_DOWN;break;
            case VK_LEFT:k=BP_KEY_LEFT;break;case VK_RIGHT:k=BP_KEY_RIGHT;break;case VK_SPACE:k=BP_KEY_SPACE;break; }
          bp_push(p, BP_EV_KEY_DOWN, k, 0, 0, 0, 0); return 0; }
    case WM_CHAR: if (wp >= 0x20u && wp != 0x7Fu) bp_char(p, (WCHAR)wp); return 0;
    case WM_SIZE: if (wp == SIZE_MINIMIZED) bp_ui_idle_trim(p); else bp_push(p, BP_EV_RESIZE, 0, 0, 0, 0, 0); return 0;
    case WM_DPICHANGED: {
        p->scale = (float)HIWORD(wp) / 96.0f; BpUiErr se = bp_ui_win_set_scale(p, p->scale);
        if (se != BP_UI_OK) fprintf(stderr, "rastra UI: DPI atlas resize failed: %d\n", (int)se);
        RECT *suggested = (RECT *)lp; SetWindowPos(hwnd, NULL, suggested->left, suggested->top,
            suggested->right - suggested->left, suggested->bottom - suggested->top, SWP_NOZORDER | SWP_NOACTIVATE);
        bp_push(p, BP_EV_RESIZE, 0, 0, 0, 0, 0); return 0;
    }
    case WM_GETMINMAXINFO: {
        MINMAXINFO *mmi = (MINMAXINFO *)lp; UINT dpi = GetDpiForWindow(hwnd); RECT r = {0};
        r.right = MulDiv(1120, (int)dpi, 96); r.bottom = MulDiv(680, (int)dpi, 96); AdjustWindowRectExForDpi(&r, WS_OVERLAPPEDWINDOW, FALSE, 0, dpi);
        mmi->ptMinTrackSize.x = r.right - r.left; mmi->ptMinTrackSize.y = r.bottom - r.top; return 0;
    }
    case WM_ENTERSIZEMOVE: p->resize_timer = SetTimer(hwnd, 1, 16, NULL); return 0;
    case WM_EXITSIZEMOVE: if (p->resize_timer) KillTimer(hwnd, p->resize_timer); p->resize_timer = 0; bp_ui_win_present_cached(p); return 0;
    case WM_TIMER: if (wp == 2) { KillTimer(hwnd, 2); bp_ui_idle_trim(p); } else if (wp == 1) bp_ui_win_present_cached(p); return 0;
    case BP_UI_WM_DXBC_WAKE: return 0;
    case WM_ERASEBKGND: return 1; case WM_PAINT: ValidateRect(hwnd, NULL); return 0;
    case WM_CLOSE: bp_push(p, BP_EV_CLOSE, 0, 0, 0, 0, 0); return 0; case WM_DESTROY: if (p->hwnd == hwnd) p->hwnd = NULL; return 0;
    case WM_DROPFILES: {
        if (!bp_ui_win_dll_ready(L"shell32.dll")) return 0;
        HDROP drop = (HDROP)wp; UINT count = DragQueryFileW(drop, 0xFFFFFFFFu, NULL, 0);
        for (UINT i = 0; i < count && p->drop_count < BP_UI_MAX_DROP_PATHS; ++i) {
            UINT n = DragQueryFileW(drop, i, NULL, 0); WCHAR *wide = (WCHAR *)malloc(((size_t)n + 1u) * sizeof(WCHAR));
            if (!wide) { fprintf(stderr, "rastra UI: drop path OOM\n"); break; }
            if (DragQueryFileW(drop, i, wide, n + 1u) == n) {
                int need = WideCharToMultiByte(CP_UTF8, 0, wide, -1, NULL, 0, NULL, NULL); char path[BP_UI_DROP_PATH_CAP];
                if (need > 0 && (UINT)need < BP_UI_DROP_PATH_CAP && WideCharToMultiByte(CP_UTF8, 0, wide, -1, path, BP_UI_DROP_PATH_CAP, NULL, NULL) == need)
                    memcpy(p->drops[p->drop_count++], path, (size_t)need);
                else fprintf(stderr, "rastra UI: dropped path conversion failed or exceeds %u bytes\n", BP_UI_DROP_PATH_CAP);
            }
            free(wide);
        }
        DragFinish(drop); if (p->drop_count) bp_push(p, BP_EV_DROP_FILES, 0, 0, 0, 0, 0); return 0;
    }}
    return DefWindowProcW(hwnd, msg, wp, lp);
}
static BpUiPresenter *bp_new(float scale) {
    BpUiPresenter *p = calloc(1, sizeof(*p)); if (!p) return NULL; p->scale = scale > 0 ? scale : 1.0f; p->headless = true;
    if (bp_ui_win_init_gpu(p) != BP_UI_OK) { bp_ui_presenter_destroy(p); return NULL; } return p;
}
BpUiPresenter *bp_ui_presenter_create_headless(uint32_t width_px, uint32_t height_px, float scale) {
    BpUiPresenter *p = bp_new(scale); if (!p) return NULL;
    if (bp_ensure(p, width_px, height_px) != BP_UI_OK) { bp_ui_presenter_destroy(p); return NULL; } return p;
}
BpUiPresenter *bp_ui_presenter_create_window(uint32_t width_pt, uint32_t height_pt, const char *title) {
    if (!width_pt || !height_pt || width_pt > 16384u || height_pt > 16384u) return NULL;
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2); UINT dpi = GetDpiForSystem(); float scale = (float)dpi / 96.0f;
    BpUiPresenter *p = bp_new(scale); if (!p) return NULL; p->headless = false;
    WNDCLASSEXW wc = {0}; wc.cbSize = sizeof(wc); wc.lpfnWndProc = bp_wndproc; wc.hInstance = GetModuleHandleW(NULL);
    wc.lpszClassName = L"RastraUiWindow"; wc.hCursor = LoadCursorW(NULL, IDC_ARROW); wc.hIcon = LoadIconW(wc.hInstance, MAKEINTRESOURCEW(1));
    wc.hIconSm = (HICON)LoadImageW(wc.hInstance, MAKEINTRESOURCEW(1), IMAGE_ICON,
        GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_DEFAULTCOLOR);
    if (!RegisterClassExW(&wc) && GetLastError() != ERROR_CLASS_ALREADY_EXISTS) { bp_ui_presenter_destroy(p); return NULL; }
    RECT r = {0, 0, (LONG)MulDiv((int)width_pt, (int)dpi, 96), (LONG)MulDiv((int)height_pt, (int)dpi, 96)};
    AdjustWindowRectExForDpi(&r, WS_OVERLAPPEDWINDOW, FALSE, 0, dpi); int n = title ? MultiByteToWideChar(CP_UTF8, 0, title, -1, NULL, 0) : 0;
    WCHAR *wide = title ? (WCHAR *)malloc((size_t)n * sizeof(WCHAR)) : NULL;
    if (title && (!wide || !MultiByteToWideChar(CP_UTF8, 0, title, -1, wide, n))) { free(wide); bp_ui_presenter_destroy(p); return NULL; }
    p->hwnd = CreateWindowExW(0, wc.lpszClassName, wide ? wide : L"Rastra", WS_OVERLAPPEDWINDOW,
        CW_USEDEFAULT, CW_USEDEFAULT, r.right - r.left, r.bottom - r.top, NULL, NULL, wc.hInstance, p);
    free(wide); if (!p->hwnd) { bp_ui_presenter_destroy(p); return NULL; }
    p->recovering = true; p->scale = (float)GetDpiForWindow(p->hwnd) / 96.0f; BpUiErr se = bp_ui_win_set_scale(p, p->scale);
    if (se != BP_UI_OK) { fprintf(stderr, "rastra UI: initial atlas resize failed: %d\n", (int)se); bp_ui_presenter_destroy(p); return NULL; }
    if (FAILED(bp_swap_create(p))) { fprintf(stderr, "rastra UI: swapchain creation failed\n"); bp_ui_presenter_destroy(p); return NULL; }
    GetClientRect(p->hwnd, &r); if (bp_ensure(p, (UINT)(r.right - r.left), (UINT)(r.bottom - r.top)) != BP_UI_OK) { bp_ui_presenter_destroy(p); return NULL; }
    p->recovering = false; if (bp_ui_win_dll_ready(L"shell32.dll")) DragAcceptFiles(p->hwnd, TRUE); ShowWindow(p->hwnd, SW_SHOWNORMAL); return p;
}
void bp_ui_presenter_destroy(BpUiPresenter *p) {
    if (!p) return; p->cache_valid = false; bp_ui_d3d11_preview_set_wake_hwnd(p->preview, NULL); if (p->resize_timer) KillTimer(p->hwnd, p->resize_timer);
    if (p->hwnd && !DestroyWindow(p->hwnd)) {
        fprintf(stderr, "rastra UI: DestroyWindow failed: %lu\n", (unsigned long)GetLastError()); SetWindowLongPtrW(p->hwnd, GWLP_USERDATA, 0);
    }
    if (p->waitable) CloseHandle(p->waitable); REL(p->swap); bp_ui_win_destroy_gpu(p);
    if (p->dw) { bp_dw_destroy(p->dw); free(p->dw); p->dw = NULL; } free(p->cache_cmds); free(p->cache_text); free(p);
}
BpUiErr bp_ui_win_present_cached(BpUiPresenter *p) {
    if (!p || !p->cache_valid || !p->cache_cmds) return BP_UI_OK; p->in_timer_repaint = true;
    BpUiErr e = bp_ui_presenter_present(p, p->cache_cmds, p->cache_count, p->cache_text, p->cache_text_len, p->scale); p->in_timer_repaint = false; return e;
}
uint32_t bp_ui_presenter_poll_events(BpUiPresenter *p, BpUiEvent *out, uint32_t cap) {
    if (!p || !out || !cap) return 0; if (p->hwnd) { MSG msg; for (uint32_t m = 0; m < 128u && PeekMessageW(&msg, NULL, 0, 0, PM_REMOVE); ++m) {
        if (msg.message == WM_QUIT) bp_push(p, BP_EV_CLOSE, 0, 0, 0, 0, 0); else { TranslateMessage(&msg); DispatchMessageW(&msg); } }
        if (p->frame_pending && !p->in_timer_repaint) (void)bp_ui_win_present_cached(p); }
    uint32_t n = p->ev_count < cap ? p->ev_count : cap; for (uint32_t i = 0; i < n; ++i) out[i] = p->events[(p->ev_head + i) % BP_UI_EV_SLOTS];
    p->ev_head = (p->ev_head + n) % BP_UI_EV_SLOTS; p->ev_count -= n; return n;
}
uint32_t bp_ui_presenter_take_dropped_path(BpUiPresenter *p, char *out_buf, uint32_t cap) {
    if (!p || !out_buf || !cap || !p->drop_count) return 0; size_t n = strlen(p->drops[0]); if (n >= cap) n = cap - 1;
    memcpy(out_buf, p->drops[0], n); out_buf[n] = 0;
    for (uint32_t i = 1; i < p->drop_count; ++i) memcpy(p->drops[i - 1], p->drops[i], BP_UI_DROP_PATH_CAP); --p->drop_count; return (uint32_t)n;
}
void bp_ui_presenter_window_size(BpUiPresenter *p, uint32_t *out_w_pt, uint32_t *out_h_pt, float *out_scale) {
    if (!p) return; if (p->hwnd) { RECT r; GetClientRect(p->hwnd, &r); float s = (float)GetDpiForWindow(p->hwnd) / 96.0f; if (!(s > 0)) s = 1;
        if (out_w_pt) *out_w_pt = (uint32_t)lroundf((float)(r.right - r.left) / s);
        if (out_h_pt) *out_h_pt = (uint32_t)lroundf((float)(r.bottom - r.top) / s); if (out_scale) *out_scale = s;
    } else { if (out_w_pt) *out_w_pt = p->width; if (out_h_pt) *out_h_pt = p->height; if (out_scale) *out_scale = p->scale; }
}
uint64_t bp_ui_presenter_gpu_bytes(BpUiPresenter *p) { return p ? p->bytes : 0; }
bool bp_ui_presenter_prefers_reduced_motion(void) {
    BOOL anim = TRUE; if (!SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, &anim, 0)) {
        fprintf(stderr, "rastra UI: reduced-motion query failed: %lu\n", (unsigned long)GetLastError()); return true;
    } return !anim;
}
void bp_ui_presenter_set_title(BpUiPresenter *p, const char *title) {
    if (!p || !p->hwnd) return; const char *value = title ? title : "Rastra";
    int n = MultiByteToWideChar(CP_UTF8, 0, value, -1, NULL, 0); WCHAR *wide = n > 0 ? (WCHAR *)malloc((size_t)n * sizeof(WCHAR)) : NULL;
    if (wide) { if (MultiByteToWideChar(CP_UTF8, 0, value, -1, wide, n)) SetWindowTextW(p->hwnd, wide); free(wide); }
    else fprintf(stderr, "rastra UI: title allocation/conversion failed\n");
}
