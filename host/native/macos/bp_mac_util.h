#ifndef RASTRA_MAC_UTIL_H
#define RASTRA_MAC_UTIL_H

#include "bp_mac_fx_private.h"
#include <math.h>

static inline bool bp_mac_fx_is_spatial_animated(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock);
    bool active = fx->_active;
    float mode_f = fx->_params.v[0];
    float v2_glitch = fx->_params.v[17];
    float v2_matrix = fx->_params.v[19];
    float v2_liquid = fx->_params.v[26];
    float v2_vhs = fx->_params.v[28];
    float has_v2 = fx->_params.v[35];
    NSString *src = fx->_source;
    os_unfair_lock_unlock(&fx->_lock);
    if (!active) return false;
    int mode = isfinite(mode_f) ? (int)floorf(mode_f + 0.5f) : 0;
    if (mode == 9 || (mode >= 21 && mode <= 30)) return true;
    if (isfinite(has_v2) && has_v2 >= 0.5f) {
        if ((isfinite(v2_glitch) && v2_glitch > 0.0001f)
            || (isfinite(v2_matrix) && v2_matrix > 0.5f)
            || (isfinite(v2_liquid) && v2_liquid > 0.0001f)
            || (isfinite(v2_vhs) && v2_vhs > 0.0001f)) {
            return true;
        }
    }
    if (src.length > 0 && [src rangeOfString:@"fx_fs_main"].location == NSNotFound &&
        [src rangeOfString:@"time"].location != NSNotFound) {
        return true;
    }
    return false;
}

static inline bool bp_mac_fx_is_animated(BpMacFxState *fx) {
    if (!fx) return false;
    if (bp_mac_fx_is_spatial_animated(fx)) return true;
    os_unfair_lock_lock(&fx->_lock);
    bool active = fx->_active;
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

#endif
