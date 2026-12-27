#include "bp_win_private.h"
#include "bp_win_static_pixels.h"
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static BpErr bp_static_readback(BpWinDisplay *gpu, BpWinDisplay *d) {
    if (gpu->width != d->width || gpu->height != d->height) return BP_ERR_INVALID_ARG;
    ID3D11Resource *back = NULL;
    ID3D11RenderTargetView_GetResource(gpu->rtv, &back);
    if (!back) return BP_ERR_DEVICE_LOST;
    D3D11_TEXTURE2D_DESC desc = { d->width, d->height, 1, 1, DXGI_FORMAT_B8G8R8A8_UNORM, {1, 0},
        D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ, 0 };
    ID3D11Texture2D *staging = NULL;
    HRESULT hr = ID3D11Device_CreateTexture2D(gpu->device, &desc, NULL, &staging);
    if (SUCCEEDED(hr)) {
        ID3D11DeviceContext_OMSetRenderTargets(gpu->context, 0, NULL, NULL);
        ID3D11DeviceContext_CopyResource(gpu->context, (ID3D11Resource *)staging, back);
        D3D11_MAPPED_SUBRESOURCE map;
        hr = ID3D11DeviceContext_Map(gpu->context, (ID3D11Resource *)staging, 0, D3D11_MAP_READ, 0, &map);
        if (SUCCEEDED(hr)) {
            size_t row = (size_t)d->width * 4u;
            for (UINT y = 0; y < d->height; y++)
                memcpy((uint8_t *)d->dib_bits + y * row, (uint8_t *)map.pData + (size_t)y * map.RowPitch, row);
            ID3D11DeviceContext_Unmap(gpu->context, (ID3D11Resource *)staging, 0);
        }
        ID3D11Texture2D_Release(staging);
    }
    ID3D11Resource_Release(back);
    return bp_win_hr(hr);
}

static bool bp_static_blit(BpWinDisplay *d, HDC dc) {
    HDC src = CreateCompatibleDC(dc);
    if (!src) return false;
    HGDIOBJ prev = SelectObject(src, d->dib);
    bool ok = prev && BitBlt(dc, 0, 0, d->monitor.width, d->monitor.height, src, 0, 0, SRCCOPY);
    if (prev && !SelectObject(src, prev)) ok = false;
    if (!DeleteDC(src)) ok = false;
    return ok;
}

void bp_win_static_paint(BpWinDisplay *d) {
    PAINTSTRUCT ps;
    HDC dc = BeginPaint(d->hwnd, &ps);
    bool ok = dc && bp_static_blit(d, dc);
    if (!EndPaint(d->hwnd, &ps) || !ok) {
        d->paint_failed = true;
        fprintf(stderr, "rastra: static paint failed: %lu\n", GetLastError());
    }
}

BpErr bp_win_static_create(BpWinDisplay *d, const BpMonitorInfo *m, int32_t scale_mode,
    const uint8_t *rgba, int32_t width, int32_t height, BpWinDisplay *gpu) {
    if ((!gpu && (!rgba || width <= 0 || height <= 0)) || m->width <= 0 || m->height <= 0) return BP_ERR_INVALID_ARG;
    if ((uint64_t)m->width * m->height > 67108864ULL) return BP_ERR_TOO_LARGE;
    BpErr err = bp_win_display_window(d, m, 1.0f, scale_mode, true);
    if (err != BP_OK) return err;
    BITMAPINFO info = { .bmiHeader = { .biSize = sizeof(BITMAPINFOHEADER), .biWidth = m->width,
        .biHeight = -m->height, .biPlanes = 1, .biBitCount = 32, .biCompression = BI_RGB } };
    d->dib = CreateDIBSection(NULL, &info, DIB_RGB_COLORS, &d->dib_bits, NULL, 0);
    if (!d->dib || !d->dib_bits) return BP_ERR_IO;
    if (gpu) err = bp_static_readback(gpu, d);
    else bp_static_pixels(d->dib_bits, m->width, m->height, rgba, width, height, scale_mode);
    if (err != BP_OK) return err;
    HDC dc = GetDC(d->hwnd);
    if (!dc) return BP_ERR_IO;
    bool ok = bp_static_blit(d, dc);
    if (!ReleaseDC(d->hwnd, dc) || !ok) return BP_ERR_IO;
    return BP_OK;
}

BpErr bp_win_display_show(BpWinDisplay *d) {
    if (d->dcomp && FAILED(d->dcomp->lpVtbl->WaitForCommitCompletion(d->dcomp))) return BP_ERR_IO;
    if (!SetWindowPos(d->hwnd, NULL, 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER))
        return BP_ERR_IO;
    if (d->dib && (!RedrawWindow(d->hwnd, NULL, NULL, RDW_INVALIDATE | RDW_UPDATENOW | RDW_NOERASE) || d->paint_failed))
        return BP_ERR_IO;
    return BP_OK;
}

// The final pixels and hidden GDI window were prepared before committing
// the transition. A failed show keeps the rendered GPU frame available.
void bp_win_static_finish(BpWinDisplay *d) {
    BpWinDisplay *next = d->after_transition;
    if (!next) return;
    d->after_transition = NULL;
    if (bp_win_display_show(next) == BP_OK) {
        next->paused = d->paused;
        bp_win_display_destroy(d);
        *d = *next;
        SetWindowLongPtrW(d->hwnd, GWLP_USERDATA, (LONG_PTR)d);
    } else {
        fprintf(stderr, "rastra: keeping GPU display after static handoff failure\n");
        bp_win_display_destroy(next);
    }
    free(next);
}
