#include "bp_win_internal.h"

#include <wincodec.h>
#include <stdlib.h>

BpErr bp_win_load_image_rgba(const char *path, uint8_t **out_pixels, int32_t *out_width, int32_t *out_height) {
    if (!path || !out_pixels || !out_width || !out_height) return BP_ERR_INVALID_ARG;
    *out_pixels = NULL;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return BP_ERR_INVALID_ARG;
    HRESULT hr = CoInitializeEx(NULL, COINIT_MULTITHREADED);
    bool uninit = SUCCEEDED(hr) || hr == RPC_E_CHANGED_MODE;
    if (FAILED(hr) && hr != RPC_E_CHANGED_MODE) { free(wide); return BP_ERR_IO; }
    IWICImagingFactory *factory = NULL;
    IWICBitmapDecoder *decoder = NULL;
    IWICBitmapFrameDecode *frame = NULL;
    IWICFormatConverter *converter = NULL;
    uint8_t *pixels = NULL;
    UINT width = 0, height = 0;
    hr = CoCreateInstance(&CLSID_WICImagingFactory, NULL, CLSCTX_INPROC_SERVER,
        &IID_IWICImagingFactory, (void **)&factory);
    if (SUCCEEDED(hr) && factory) hr = IWICImagingFactory_CreateDecoderFromFilename(factory,
        wide, NULL, GENERIC_READ, WICDecodeMetadataCacheOnDemand, &decoder);
    if (SUCCEEDED(hr) && decoder) hr = IWICBitmapDecoder_GetFrame(decoder, 0, &frame);
    if (SUCCEEDED(hr) && frame) hr = IWICImagingFactory_CreateFormatConverter(factory, &converter);
    WICPixelFormatGUID rgba = GUID_WICPixelFormat32bppRGBA;
    if (SUCCEEDED(hr) && converter) hr = IWICFormatConverter_Initialize(converter,
        (IWICBitmapSource *)frame, &rgba, WICBitmapDitherTypeNone, NULL, 0.0, WICBitmapPaletteTypeCustom);
    if (SUCCEEDED(hr) && converter) hr = IWICFormatConverter_GetSize(converter, &width, &height);
    if (SUCCEEDED(hr) && width && height && (size_t)width * height <= SIZE_MAX / 4u) {
        pixels = (uint8_t *)malloc((size_t)width * height * 4u);
        if (pixels) hr = IWICFormatConverter_CopyPixels(converter, NULL, width * 4u,
            width * height * 4u, pixels);
        else hr = E_OUTOFMEMORY;
    } else if (SUCCEEDED(hr)) hr = E_INVALIDARG;
    if (converter) IWICFormatConverter_Release(converter);
    if (frame) IWICBitmapFrameDecode_Release(frame);
    if (decoder) IWICBitmapDecoder_Release(decoder);
    if (factory) IWICImagingFactory_Release(factory);
    if (uninit) CoUninitialize();
    free(wide);
    if (FAILED(hr) || !pixels) { free(pixels); return BP_ERR_IO; }
    *out_pixels = pixels;
    *out_width = (int32_t)width;
    *out_height = (int32_t)height;
    return BP_OK;
}
