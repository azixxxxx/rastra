#include "bp_mac_internal.h"
#include <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <IOKit/ps/IOPSKeys.h>
#include <IOKit/ps/IOPowerSources.h>

#include <mach/mach.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

BpErr bp_mac_errno_to_err(int err_num) {
    switch (err_num) {
        case 0: return BP_OK;
        case EINVAL:
        case ENAMETOOLONG: return BP_ERR_INVALID_ARG;
        case ENOENT:
        case ESRCH: return BP_ERR_NOT_FOUND;
        case EPERM:
        case EACCES: return BP_ERR_PERMISSION;
        case EAGAIN:
        case EBUSY:
        case ETIMEDOUT: return BP_ERR_IPC_BUSY;
        case EPIPE:
        case ECONNRESET:
        case ECONNREFUSED:
        case ENOTCONN: return BP_ERR_IPC_DISCONNECT;
        case ENOTSUP: return BP_ERR_UNSUPPORTED;
        default: return BP_ERR_IO;
    }
}

const char *bp_mac_err_code_str(BpErr err) {
    switch (err) {
        case BP_OK: return "BP_OK";
        case BP_ERR_INVALID_ARG: return "BP_ERR_INVALID_ARG";
        case BP_ERR_UNSUPPORTED: return "BP_ERR_UNSUPPORTED";
        case BP_ERR_NOT_FOUND: return "BP_ERR_NOT_FOUND";
        case BP_ERR_PERMISSION: return "BP_ERR_PERMISSION";
        case BP_ERR_IO: return "BP_ERR_IO";
        case BP_ERR_COMPILE_FAILED: return "BP_ERR_COMPILE_FAILED";
        case BP_ERR_DEVICE_LOST: return "BP_ERR_DEVICE_LOST";
        case BP_ERR_IPC_BUSY: return "BP_ERR_IPC_BUSY";
        case BP_ERR_IPC_DISCONNECT: return "BP_ERR_IPC_DISCONNECT";
        case BP_ERR_CANCELLED: return "BP_ERR_CANCELLED";
        case BP_ERR_TOO_LARGE: return "BP_ERR_TOO_LARGE";
        case BP_ERR_TIMEOUT: return "BP_ERR_TIMEOUT";
        case BP_ERR_INTEGRITY: return "BP_ERR_INTEGRITY";
        default: return "BP_ERR_INTERNAL";
    }
}

void bp_mac_copy_cstr(char *dst, size_t cap, const char *src) {
    if (!dst || cap == 0) return;
    if (!src) {
        dst[0] = '\0';
        return;
    }
    size_t n = strnlen(src, cap - 1);
    memcpy(dst, src, n);
    dst[n] = '\0';
}

uint64_t bp_mac_monotonic_ns(void) {
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW);
}

uint64_t bp_mac_current_rss_bytes(void) {
    struct mach_task_basic_info info;
    mach_msg_type_number_t count = MACH_TASK_BASIC_INFO_COUNT;
    kern_return_t kr = task_info(mach_task_self(), MACH_TASK_BASIC_INFO, (task_info_t)&info, &count);
    return (kr == KERN_SUCCESS) ? (uint64_t)info.resident_size : 0;
}

static NSString *bp_mac_cg_display_id(CGDirectDisplayID did) {
    CFUUIDRef uuid = CGDisplayCreateUUIDFromDisplayID(did);
    if (uuid) {
        CFStringRef uuidStr = CFUUIDCreateString(kCFAllocatorDefault, uuid);
        CFRelease(uuid);
        if (uuidStr) {
            NSString *res = [(__bridge NSString *)uuidStr copy];
            CFRelease(uuidStr);
            if (res.length > 0) return res;
        }
    }
    return [NSString stringWithFormat:@"cg-%u", (unsigned int)did];
}

NSString *bp_mac_screen_display_id(NSScreen *screen) {
    if (!screen) return @"cg-0";
    NSNumber *num = screen.deviceDescription[@"NSScreenNumber"];
    CGDirectDisplayID did = num ? [num unsignedIntValue] : 0;
    return bp_mac_cg_display_id(did);
}

static bool bp_mac_display_has_fullscreen_window(CGDirectDisplayID display_id) {
    CGRect display_bounds = CGDisplayBounds(display_id);
    CGFloat display_area = display_bounds.size.width * display_bounds.size.height;
    if (display_area <= 0.0) return false;
    CFArrayRef list = CGWindowListCopyWindowInfo(
        kCGWindowListOptionOnScreenOnly | kCGWindowListExcludeDesktopElements,
        kCGNullWindowID
    );
    if (!list) return false;
    pid_t my_pid = getpid();
    bool found = false;
    CFIndex count = CFArrayGetCount(list);
    for (CFIndex i = 0; i < count; i++) {
        CFDictionaryRef dict = (CFDictionaryRef)CFArrayGetValueAtIndex(list, i);
        if (!dict) continue;
        CFNumberRef layerRef = (CFNumberRef)CFDictionaryGetValue(dict, kCGWindowLayer);
        int layer = -1;
        if (layerRef) CFNumberGetValue(layerRef, kCFNumberIntType, &layer);
        if (layer != 0) continue;

        CFNumberRef pidRef = (CFNumberRef)CFDictionaryGetValue(dict, kCGWindowOwnerPID);
        int owner_pid = 0;
        if (pidRef) CFNumberGetValue(pidRef, kCFNumberIntType, &owner_pid);
        if (owner_pid == (int)my_pid) continue;

        CFNumberRef alphaRef = (CFNumberRef)CFDictionaryGetValue(dict, kCGWindowAlpha);
        double alpha = 1.0;
        if (alphaRef) CFNumberGetValue(alphaRef, kCFNumberDoubleType, &alpha);
        if (alpha < 0.9) continue;

        CFDictionaryRef boundsDict = (CFDictionaryRef)CFDictionaryGetValue(dict, kCGWindowBounds);
        CGRect bounds = CGRectZero;
        if (!boundsDict || !CGRectMakeWithDictionaryRepresentation(boundsDict, &bounds)) continue;
        CGRect overlap = CGRectIntersection(bounds, display_bounds);
        if (CGRectIsNull(overlap) || CGRectIsEmpty(overlap)) continue;
        if ((overlap.size.width * overlap.size.height) >= display_area * 0.95) {
            found = true;
            break;
        }
    }
    CFRelease(list);
    return found;
}

bool bp_mac_screen_has_fullscreen_window(NSScreen *screen) {
    if (!screen) return false;
    NSNumber *screen_number = screen.deviceDescription[@"NSScreenNumber"];
    if (!screen_number) return false;
    return bp_mac_display_has_fullscreen_window([screen_number unsignedIntValue]);
}

bool bp_mac_is_on_battery_only(void) {
    CFTypeRef info = IOPSCopyPowerSourcesInfo();
    if (!info) return false;
    CFStringRef src = IOPSGetProvidingPowerSourceType(info);
    bool on_battery = (src != NULL && CFStringCompare(src, CFSTR(kIOPSBatteryPowerValue), 0) == kCFCompareEqualTo);
    CFRelease(info);
    return on_battery;
}

bool bp_mac_is_low_power_mode(void) {
    if (@available(macOS 12.0, *)) {
        return [[NSProcessInfo processInfo] isLowPowerModeEnabled] ? true : false;
    }
    return false;
}

bool bp_mac_write_png_rgba(const uint8_t *rgba, int32_t width, int32_t height, const char *out_path) {
    if (!rgba || width <= 0 || height <= 0 || !out_path || out_path[0] == '\0') return false;
    size_t row_bytes = (size_t)width * 4u;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    if (!cs) return false;
    CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, rgba, row_bytes * (size_t)height, NULL);
    if (!provider) {
        CGColorSpaceRelease(cs);
        return false;
    }
    CGBitmapInfo info = (CGBitmapInfo)kCGImageAlphaLast | kCGBitmapByteOrderDefault;
    CGImageRef image = CGImageCreate(
        (size_t)width, (size_t)height, 8, 32, row_bytes,
        cs, info, provider, NULL, false, kCGRenderingIntentDefault
    );
    CGDataProviderRelease(provider);
    CGColorSpaceRelease(cs);
    if (!image) return false;

    NSString *pathStr = [NSString stringWithUTF8String:out_path];
    NSURL *url = pathStr ? [NSURL fileURLWithPath:pathStr] : nil;
    CGImageDestinationRef dest = url
        ? CGImageDestinationCreateWithURL((__bridge CFURLRef)url, (__bridge CFStringRef)UTTypePNG.identifier, 1, NULL)
        : NULL;
    if (!dest) {
        CGImageRelease(image);
        return false;
    }
    CGImageDestinationAddImage(dest, image, NULL);
    bool ok = CGImageDestinationFinalize(dest);
    CFRelease(dest);
    CGImageRelease(image);
    return ok;
}

// -----------------------------------------------------------------------------
// Public [GUI-SAFE] query APIs
// -----------------------------------------------------------------------------

uint64_t bp_host_caps(void) {
    @autoreleasepool {
        uint64_t caps = BP_CAP_VIDEO_LOOP | BP_CAP_WEBVIEW | BP_CAP_IPC_NATIVE
            | BP_CAP_SCALED_DECODE | BP_CAP_HTTP_STREAM | BP_CAP_FILE_DIALOG
            | BP_CAP_HAPTIC | BP_CAP_TRAY;
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (device) {
            caps |= BP_CAP_LIVE_SHADERS | BP_CAP_OFFSCREEN_GPU | BP_CAP_GPU_COMPOSITOR | BP_CAP_PREVIEW_RGBA | BP_CAP_TRANSITION;
        }
        if (@available(macOS 15.0, *)) {
            if (device) caps |= BP_CAP_DISPLAY_LINK;
        }
        return caps;
    }
}

int32_t bp_host_platform_os(void) { return BP_OS_MACOS; }

int32_t bp_host_monitor_count(void) {
    @autoreleasepool {
        if ([NSThread isMainThread]) return (int32_t)[NSScreen screens].count;
        uint32_t count = 0;
        if (CGGetActiveDisplayList(0, NULL, &count) != kCGErrorSuccess) return 0;
        return (int32_t)count;
    }
}

BpErr bp_host_monitor_info(int32_t index, BpMonitorInfo *out) {
    if (!out || index < 0) return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        if ([NSThread isMainThread]) {
            NSArray<NSScreen *> *screens = [NSScreen screens];
            if ((NSUInteger)index >= screens.count) return BP_ERR_NOT_FOUND;
            NSScreen *s = screens[(NSUInteger)index];
            NSRect f = s.frame;
            CGFloat scale = s.backingScaleFactor;
            memset(out, 0, sizeof(*out));
            out->index = index;
            out->x = (int32_t)f.origin.x;
            out->y = (int32_t)f.origin.y;
            out->width = (int32_t)f.size.width;
            out->height = (int32_t)f.size.height;
            out->scale_milli = (int32_t)(scale * 1000.0 + 0.5);
            out->is_primary = (index == 0) ? 1 : 0;
            const char *name = (s.localizedName && s.localizedName.UTF8String) ? s.localizedName.UTF8String : "Display";
            bp_mac_copy_cstr(out->name, sizeof(out->name), name);
            NSString *did = bp_mac_screen_display_id(s);
            bp_mac_copy_cstr(out->display_id, sizeof(out->display_id), did.UTF8String ?: "cg-0");
            return BP_OK;
        }
        CGDirectDisplayID displays[32];
        uint32_t count = 0;
        if (CGGetActiveDisplayList(32, displays, &count) != kCGErrorSuccess) return BP_ERR_IO;
        if ((uint32_t)index >= count) return BP_ERR_NOT_FOUND;
        CGDirectDisplayID did = displays[(uint32_t)index];
        CGRect mainB = CGDisplayBounds(CGMainDisplayID());
        CGRect b = CGDisplayBounds(did);
        CGDisplayModeRef mode = CGDisplayCopyDisplayMode(did);
        double scale = 1.0;
        if (mode) {
            size_t lw = CGDisplayModeGetWidth(mode), pw = CGDisplayModeGetPixelWidth(mode);
            if (lw > 0 && pw >= lw) scale = (double)pw / (double)lw;
            CGDisplayModeRelease(mode);
        }
        memset(out, 0, sizeof(*out));
        out->index = index;
        out->x = (int32_t)b.origin.x;
        out->y = (int32_t)(mainB.size.height - b.origin.y - b.size.height);
        out->width = (int32_t)b.size.width;
        out->height = (int32_t)b.size.height;
        out->scale_milli = (int32_t)(scale * 1000.0 + 0.5);
        out->is_primary = CGDisplayIsMain(did) ? 1 : 0;
        bp_mac_copy_cstr(out->name, sizeof(out->name), "Display");
        NSString *uuid = bp_mac_cg_display_id(did);
        bp_mac_copy_cstr(out->display_id, sizeof(out->display_id), uuid.UTF8String ?: "cg-0");
        return BP_OK;
    }
}

int32_t bp_host_is_fullscreen_active(void) {
    @autoreleasepool {
        CGDirectDisplayID displays[32];
        uint32_t count = 0;
        if (CGGetActiveDisplayList(32, displays, &count) != kCGErrorSuccess) return 0;
        for (uint32_t i = 0; i < count; i++) {
            if (bp_mac_display_has_fullscreen_window(displays[i])) return 1;
        }
        return 0;
    }
}

int32_t bp_host_is_on_battery(void) {
    @autoreleasepool { return bp_mac_is_on_battery_only() ? 1 : 0; }
}

int32_t bp_host_is_low_power_mode(void) {
    @autoreleasepool { return bp_mac_is_low_power_mode() ? 1 : 0; }
}

BpErr bp_host_save_rgba_png(
    const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height, const char *out_png_path
) {
    if (!rgba || width <= 0 || height <= 0 || !out_png_path || out_png_path[0] == '\0') return BP_ERR_INVALID_ARG;
    if (rgba_len < (size_t)width * (size_t)height * 4u) return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        return bp_mac_write_png_rgba(rgba, width, height, out_png_path) ? BP_OK : BP_ERR_IO;
    }
}
