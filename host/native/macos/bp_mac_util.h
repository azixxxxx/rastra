#ifndef RASTRA_MAC_UTIL_H
#define RASTRA_MAC_UTIL_H

#include "bp_mac_fx_private.h"
#include <errno.h>
#include <mach/mach.h>
#include <mach/vm_purgable.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>

static inline void bp_mac_purge_volatile_memory(void) {
    int pstate = 0;
    kern_return_t kr = vm_purgable_control(mach_task_self(), 0, VM_PURGABLE_PURGE_ALL, &pstate);
    if (kr != KERN_SUCCESS) {
        fprintf(stderr, "rastra: vm_purgable_control(PURGE_ALL) failed: %d\n", (int)kr);
    }
}

static inline uint8_t *bp_mac_vm_alloc(size_t bytes) {
    if (bytes == 0) return NULL;
    void *p = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
    return (p == MAP_FAILED) ? NULL : (uint8_t *)p;
}

static inline void bp_mac_vm_free(void *ptr, size_t bytes) {
    if (ptr && bytes > 0 && munmap(ptr, bytes) != 0) {
        fprintf(stderr, "rastra: munmap(%zu bytes) failed: %s\n", bytes, strerror(errno));
    }
}

static inline bool bp_mac_fx_is_spatial_animated(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock);
    bool active = atomic_load_explicit(&fx->_active, memory_order_acquire);
    float mode_f = fx->_params.v[0];
    float packed_bg = fx->_params.v[15];
    float v2_glitch = fx->_params.v[17];
    float v2_matrix = fx->_params.v[19];
    float v2_liquid = fx->_params.v[26];
    float v2_vhs = fx->_params.v[28];
    float has_v2 = fx->_params.v[35];
    float motion = fx->_params.v[58];
    float living[6];
    memcpy(living, &fx->_params.v[52], sizeof(living));
    NSString *src = fx->_source;
    os_unfair_lock_unlock(&fx->_lock);
    if (!active) return false;
    if (isfinite(packed_bg) && floorf(packed_bg / 65536.0f) >= 1.0f) return true;
    int mode = isfinite(mode_f) ? (int)floorf(mode_f + 0.5f) : 0;
    if (mode == 9 || (mode >= 21 && mode <= 30)) return true;
    if (isfinite(has_v2) && has_v2 >= 0.5f) {
        if (mode >= 31 && isfinite(motion) && motion > 0.001f) return true;
        if ((isfinite(v2_glitch) && v2_glitch > 0.0001f)
            || (isfinite(v2_matrix) && v2_matrix > 0.5f)
            || (isfinite(v2_liquid) && v2_liquid > 0.0001f)
            || (isfinite(v2_vhs) && v2_vhs > 0.0001f)) {
            return true;
        }
        for (int i = 0; i < 6; i++) if (isfinite(living[i]) && living[i] > 0.0001f) return true;
    }
    if (src.length > 0 && [src rangeOfString:@"fx_fs_main"].location == NSNotFound &&
        ([src rangeOfString:@"frame.time"].location != NSNotFound
            || [src rangeOfString:@"f.time"].location != NSNotFound)) {
        return true;
    }
    return false;
}

static inline bool bp_mac_fx_is_animated(BpMacFxState *fx) {
    if (!fx) return false;
    if (bp_mac_fx_is_spatial_animated(fx)) return true;
    os_unfair_lock_lock(&fx->_lock);
    bool active = atomic_load_explicit(&fx->_active, memory_order_acquire);
    float grain = fx->_params.v[7];
    float packed_bg = fx->_params.v[15];
    float has_v2 = fx->_params.v[35];
    os_unfair_lock_unlock(&fx->_lock);
    if (!active) return false;
    if (isfinite(grain) && grain > 0.0001f) return true;
    if (!(isfinite(has_v2) && has_v2 >= 0.5f) && isfinite(packed_bg) && floorf(packed_bg / 256.0f) >= 1.0f) {
        return true;
    }
    return false;
}

static inline bool bp_mac_image_source_dims_ok(CGImageSourceRef src) {
    if (!src) return false;
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(src, 0, NULL);
    if (!props) return false;
    CFTypeRef wRef = CFDictionaryGetValue(props, kCGImagePropertyPixelWidth);
    CFTypeRef hRef = CFDictionaryGetValue(props, kCGImagePropertyPixelHeight);
    int64_t w = 0, h = 0;
    bool ok = wRef && hRef && CFGetTypeID(wRef) == CFNumberGetTypeID() &&
        CFGetTypeID(hRef) == CFNumberGetTypeID() &&
        CFNumberGetValue((CFNumberRef)wRef, kCFNumberSInt64Type, &w) &&
        CFNumberGetValue((CFNumberRef)hRef, kCFNumberSInt64Type, &h) &&
        w > 0 && h > 0 && (uint64_t)w <= BP_HOST_MAX_IMAGE_DIM &&
        (uint64_t)h <= BP_HOST_MAX_IMAGE_DIM &&
        (uint64_t)w * (uint64_t)h <= 67108864ULL;
    CFRelease(props);
    return ok;
}

static inline CGImageRef bp_mac_decode_desktop_cgimage(
    NSString *path, NSArray<BpWallpaperWindow *> *windows, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return NULL;
    }
    NSURL *url = [NSURL fileURLWithPath:path];
    NSDictionary *srcOpts = @{ (__bridge id)kCGImageSourceShouldCache : @NO };
    CGImageSourceRef src = url ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, (__bridge CFDictionaryRef)srcOpts) : NULL;
    bool hadSrc = (src != NULL);
    if (!bp_mac_image_source_dims_ok(src)) {
        if (src) CFRelease(src);
        if (out_err) *out_err = hadSrc ? BP_ERR_TOO_LARGE : BP_ERR_IO;
        return NULL;
    }
    NSUInteger maxPx = 0;
    for (BpWallpaperWindow *win in windows) {
        CGFloat backing = win.screen ? win.screen.backingScaleFactor : 1.0;
        if (backing < 1.0) backing = 1.0;
        NSUInteger pw = (NSUInteger)llround(fmax(1.0, win.frame.size.width * backing));
        NSUInteger ph = (NSUInteger)llround(fmax(1.0, win.frame.size.height * backing));
        if (pw > maxPx) maxPx = pw;
        if (ph > maxPx) maxPx = ph;
    }
    if (maxPx == 0) maxPx = 1920;
    if (maxPx > BP_HOST_MAX_IMAGE_DIM) maxPx = BP_HOST_MAX_IMAGE_DIM;
    NSDictionary *thumbOpts = @{
        (__bridge id)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
        (__bridge id)kCGImageSourceCreateThumbnailWithTransform : @YES,
        (__bridge id)kCGImageSourceShouldCache : @NO,
        (__bridge id)kCGImageSourceShouldCacheImmediately : @NO,
        (__bridge id)kCGImageSourceThumbnailMaxPixelSize : @(maxPx),
    };
    CGImageRef img = CGImageSourceCreateThumbnailAtIndex(src, 0, (__bridge CFDictionaryRef)thumbOpts);
    CFRelease(src);
    if (!img && out_err) *out_err = BP_ERR_IO;
    return img;
}

static inline uint8_t *bp_mac_cgimage_to_rgba_bytes(CGImageRef img, uint32_t *out_w, uint32_t *out_h) {
    if (!img || !out_w || !out_h) return NULL;
    size_t w = CGImageGetWidth(img), h = CGImageGetHeight(img);
    if (w == 0 || h == 0 || w > BP_HOST_MAX_IMAGE_DIM || h > BP_HOST_MAX_IMAGE_DIM) return NULL;
    size_t bpc = CGImageGetBitsPerComponent(img), bpp = CGImageGetBitsPerPixel(img), sbpr = CGImageGetBytesPerRow(img);
    CGBitmapInfo bi = CGImageGetBitmapInfo(img);
    CGImageAlphaInfo ai = CGImageGetAlphaInfo(img);
    uint32_t bo = bi & kCGBitmapByteOrderMask;
    size_t dstRow = w * 4u, totalBytes = dstRow * h;
    uint8_t *rgba = bp_mac_vm_alloc(totalBytes);
    if (!rgba) return NULL;
    if ((bi & kCGBitmapFloatComponents) == 0 && bpc == 8u && (bpp == 32u || bpp == 24u)) {
        CFDataRef raw = CGDataProviderCopyData(CGImageGetDataProvider(img));
        if (raw && (size_t)CFDataGetLength(raw) >= sbpr * h) {
            const uint8_t *src = CFDataGetBytePtr(raw);
            bool le32 = (bo == kCGBitmapByteOrder32Little);
            bool firstA = (ai == kCGImageAlphaFirst || ai == kCGImageAlphaPremultipliedFirst || ai == kCGImageAlphaNoneSkipFirst);
            bool noA = (ai == kCGImageAlphaNone || ai == kCGImageAlphaNoneSkipFirst || ai == kCGImageAlphaNoneSkipLast);
            for (size_t y = 0; y < h; y++) {
                const uint8_t *sr = src + y * sbpr; uint8_t *dr = rgba + y * dstRow;
                if (bpp == 24u) {
                    for (size_t x = 0; x < w; x++) { dr[x*4]=sr[x*3]; dr[x*4+1]=sr[x*3+1]; dr[x*4+2]=sr[x*3+2]; dr[x*4+3]=255u; }
                } else if (le32 && firstA) {
                    for (size_t x = 0; x < w; x++) { dr[x*4]=sr[x*4+2]; dr[x*4+1]=sr[x*4+1]; dr[x*4+2]=sr[x*4]; dr[x*4+3]=noA?255u:sr[x*4+3]; }
                } else if (!le32 && firstA) {
                    for (size_t x = 0; x < w; x++) { dr[x*4]=sr[x*4+1]; dr[x*4+1]=sr[x*4+2]; dr[x*4+2]=sr[x*4+3]; dr[x*4+3]=noA?255u:sr[x*4]; }
                } else if (le32 && !firstA) {
                    for (size_t x = 0; x < w; x++) { dr[x*4]=sr[x*4+3]; dr[x*4+1]=sr[x*4+2]; dr[x*4+2]=sr[x*4+1]; dr[x*4+3]=noA?255u:sr[x*4]; }
                } else {
                    for (size_t x = 0; x < w; x++) { dr[x*4]=sr[x*4]; dr[x*4+1]=sr[x*4+1]; dr[x*4+2]=sr[x*4+2]; dr[x*4+3]=noA?255u:sr[x*4+3]; }
                }
            }
            CFRelease(raw); *out_w = (uint32_t)w; *out_h = (uint32_t)h; return rgba;
        }
        if (raw) CFRelease(raw);
    }
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = cs ? CGBitmapContextCreate(rgba, w, h, 8, dstRow, cs, kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big) : NULL;
    if (ctx) { CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), img); CGContextRelease(ctx); }
    if (cs) CGColorSpaceRelease(cs);
    if (!ctx) { bp_mac_vm_free(rgba, totalBytes); return NULL; }
    *out_w = (uint32_t)w; *out_h = (uint32_t)h; return rgba;
}

static inline void bp_mac_blit_rgba_to_bgra_rect(const uint8_t *src, uint32_t sw, uint32_t sh,
    uint8_t *dst, NSUInteger dw, NSUInteger dh, CGRect draw) {
    size_t row = dw * 4u;
    if (draw.size.width <= 0.0 || draw.size.height <= 0.0) return;
    for (NSUInteger dy = 0; dy < dh; dy++) {
        double fy = ((double)dy + 0.5 - draw.origin.y) / draw.size.height;
        if (fy < 0.0 || fy >= 1.0) continue;
        uint32_t syi = (uint32_t)fmin((double)(sh - 1u), floor(fy * (double)sh));
        const uint8_t *sr = src + (size_t)syi * sw * 4u; uint8_t *dr = dst + dy * row;
        for (NSUInteger dx = 0; dx < dw; dx++) {
            double fx = ((double)dx + 0.5 - draw.origin.x) / draw.size.width;
            if (fx < 0.0 || fx >= 1.0) continue;
            uint32_t sxi = (uint32_t)fmin((double)(sw - 1u), floor(fx * (double)sw));
            dr[dx*4+0] = sr[sxi*4+2]; dr[dx*4+1] = sr[sxi*4+1]; dr[dx*4+2] = sr[sxi*4+0]; dr[dx*4+3] = sr[sxi*4+3];
        }
    }
}

#endif
