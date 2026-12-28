#include "bp_win_private.h"
#include "bp_win_static_pixels.h"
#include <stdio.h>
#include <stdlib.h>

static void bp_static_warp_trim(ID3D11Device *dev, ID3D11DeviceContext *ctx) {
    if (ctx) {
        ID3D11DeviceContext_ClearState(ctx);
        ID3D11DeviceContext_Flush(ctx);
    }
    if (!dev) return;
    IDXGIDevice3 *dxgi3 = NULL;
    if (SUCCEEDED(ID3D11Device_QueryInterface(dev, &IID_IDXGIDevice3, (void **)&dxgi3)) && dxgi3) {
        IDXGIDevice3_Trim(dxgi3);
        IDXGIDevice3_Release(dxgi3);
    }
}

bool bp_win_static_dcomp_healthy(const BpWinDisplay *d) {
    if (!d || !d->static_dcomp) return true;
    if (d->device_lost || !d->device || !d->dcomp || !d->swapchain || !d->hwnd || !IsWindow(d->hwnd))
        return false;
    return ID3D11Device_GetDeviceRemovedReason(d->device) == S_OK;
}

BpErr bp_win_static_dcomp_create(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu,
    HWND parent, HWND after, bool raised) {
    if (!d || !m || (!gpu && (!rgba || width <= 0 || height <= 0)) || m->width <= 0 || m->height <= 0)
        return BP_ERR_INVALID_ARG;
    if (scale_mode < BP_SCALE_FILL || scale_mode > BP_SCALE_STRETCH) return BP_ERR_INVALID_ARG;
    if ((uint64_t)m->width * (uint64_t)m->height > 67108864ULL) return BP_ERR_TOO_LARGE;
    if (!bp_win_dll_ready(L"d3d11.dll") || !bp_win_dll_ready(L"dxgi.dll")) return BP_ERR_UNSUPPORTED;

    size_t row = (size_t)m->width * 4u;
    uint8_t *bgra = (uint8_t *)malloc(row * (size_t)m->height);
    if (!bgra) return BP_ERR_INTERNAL;
    BpErr err = gpu ? bp_win_static_readback(gpu, (UINT)m->width, (UINT)m->height, bgra) : BP_OK;
    if (!gpu) bp_static_pixels(bgra, m->width, m->height, rgba, width, height, scale_mode);
    if (err != BP_OK) { free(bgra); return err; }

    err = bp_win_display_window_target(d, m, 1.0f, scale_mode, false, parent, after, raised);
    if (err != BP_OK) { free(bgra); return err; }
    // Mark static_dcomp before WARP creation so any error path releases the local device directly.
    d->static_dcomp = true;

    IDXGIDevice *dxgi = NULL;
    IDXGIAdapter *adapter = NULL;
    IDXGIFactory2 *factory = NULL;
    ID3D11Texture2D *back = NULL;
    static const D3D_FEATURE_LEVEL levels[] = { D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0 };
    D3D_FEATURE_LEVEL level = D3D_FEATURE_LEVEL_11_0;
    HRESULT hr = D3D11CreateDevice(NULL, D3D_DRIVER_TYPE_WARP, NULL,
        D3D11_CREATE_DEVICE_BGRA_SUPPORT, levels, 2u, D3D11_SDK_VERSION,
        &d->device, &level, &d->context);
    if (SUCCEEDED(hr) && (!d->device || !d->context)) hr = E_FAIL;
    if (SUCCEEDED(hr)) hr = ID3D11Device_QueryInterface(d->device, &IID_IDXGIDevice, (void **)&dxgi);
    if (SUCCEEDED(hr)) hr = IDXGIDevice_GetParent(dxgi, &IID_IDXGIAdapter, (void **)&adapter);
    if (SUCCEEDED(hr)) hr = IDXGIAdapter_GetParent(adapter, &IID_IDXGIFactory2, (void **)&factory);
    if (SUCCEEDED(hr)) {
        DXGI_SWAP_CHAIN_DESC1 desc = {
            .Width = d->width,
            .Height = d->height,
            .Format = DXGI_FORMAT_B8G8R8A8_UNORM,
            .SampleDesc.Count = 1,
            .BufferUsage = DXGI_USAGE_RENDER_TARGET_OUTPUT,
            .BufferCount = 2,
            .SwapEffect = DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
            .AlphaMode = DXGI_ALPHA_MODE_IGNORE,
        };
        hr = IDXGIFactory2_CreateSwapChainForComposition(factory,
            (IUnknown *)d->device, &desc, NULL, &d->swapchain);
    }
    if (SUCCEEDED(hr)) hr = bp_win_create_dcomp_device((IUnknown *)dxgi, &d->dcomp);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateTargetForHwnd(d->dcomp, d->hwnd, TRUE, &d->dcomp_target);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_CreateVisual(d->dcomp, &d->visual);
    if (SUCCEEDED(hr)) hr = IDCompositionVisual_SetContent(d->visual, (IUnknown *)d->swapchain);
    if (SUCCEEDED(hr)) hr = IDCompositionTarget_SetRoot(d->dcomp_target, d->visual);
    if (SUCCEEDED(hr)) hr = IDXGISwapChain_GetBuffer(d->swapchain, 0, &IID_ID3D11Texture2D, (void **)&back);
    if (SUCCEEDED(hr) && back) {
        ID3D11DeviceContext_UpdateSubresource(d->context, (ID3D11Resource *)back, 0u, NULL,
            bgra, (UINT)row, (UINT)(row * (size_t)m->height));
        ID3D11Texture2D_Release(back);
        back = NULL;
    }
    free(bgra);
    bgra = NULL;
    if (SUCCEEDED(hr)) hr = IDXGISwapChain_Present(d->swapchain, 0, 0);
    if (SUCCEEDED(hr)) hr = IDCompositionDevice_Commit(d->dcomp);
    if (SUCCEEDED(hr)) hr = d->dcomp->lpVtbl->WaitForCommitCompletion(d->dcomp);
    if (SUCCEEDED(hr)) d->dcomp_committed = true;
    if (factory) IDXGIFactory2_Release(factory);
    if (adapter) IDXGIAdapter_Release(adapter);
    if (dxgi) IDXGIDevice_Release(dxgi);
    if (back) ID3D11Texture2D_Release(back);
    if (FAILED(hr)) {
        fprintf(stderr, "rastra: static WARP DComp presenter failed: 0x%08lx\n", (unsigned long)hr);
        bp_win_display_destroy(d);
        return bp_win_hr(hr);
    }
    bp_static_warp_trim(d->device, d->context);
    return BP_OK;
}
