#ifndef RASTRA_MAC_UTIL_H
#define RASTRA_MAC_UTIL_H

#include "bp_mac_fx_private.h"
#include <math.h>

static inline bool bp_mac_fx_is_animated(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock);
    bool active = fx->_active;
    float grain = fx->_params.v[7];
    float packed_bg = fx->_params.v[15];
    NSString *src = fx->_source;
    os_unfair_lock_unlock(&fx->_lock);
    if (!active) return false;
    if (isfinite(grain) && grain > 0.0001f) return true;
    if (isfinite(packed_bg) && floorf(packed_bg / 256.0f) >= 1.0f) return true;
    if (src.length > 0 && [src rangeOfString:@"fx_fs_main"].location == NSNotFound &&
        [src rangeOfString:@"time"].location != NSNotFound) {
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
