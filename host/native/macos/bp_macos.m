#if !__has_feature(objc_arc)
#error "bp_macos.m requires -fobjc-arc"
#endif

#import <AppKit/AppKit.h>
#import <AVFoundation/AVFoundation.h>
#import <CoreGraphics/CoreGraphics.h>
#import <CoreMedia/CoreMedia.h>
#import <ImageIO/ImageIO.h>
#import <IOKit/ps/IOPSKeys.h>
#import <IOKit/ps/IOPowerSources.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <WebKit/WebKit.h>

#include <crt_externs.h>
#include <dispatch/dispatch.h>
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <libproc.h>
#include <mach-o/dyld.h>
#include <signal.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/proc_info.h>
#include <unistd.h>

#include "bp_host.h"

#ifndef POSIX_SPAWN_SETSID
#define POSIX_SPAWN_SETSID 0x0400
#endif

// 32-byte Frame uniform layout matching pkg/shader (`[[buffer(0)]]`).
typedef struct BpShaderFrame {
    float res_x;
    float res_y;
    float time;
    float dpr;
    float ptr_x;
    float ptr_y;
    float seed;
    float pad;
} BpShaderFrame;

_Static_assert(sizeof(BpShaderFrame) == 32, "BpShaderFrame must match WGSL/MSL 32-byte Frame");

static MTLCompileOptions *bp_make_mtl_compile_options(void) {
    MTLCompileOptions *opts = [[MTLCompileOptions alloc] init];
    if (@available(macOS 15.0, *)) {
        opts.mathMode = MTLMathModeSafe;
    } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        opts.fastMathEnabled = NO;
#pragma clang diagnostic pop
    }
    return opts;
}

static void bp_copy_cstr(char *dst, size_t cap, const char *src) {
    if (cap == 0) return;
    if (!src) {
        dst[0] = '\0';
        return;
    }
    size_t n = strnlen(src, cap - 1);
    memcpy(dst, src, n);
    dst[n] = '\0';
}

static bool bp_write_png_rgba(const uint8_t *rgba, int32_t width, int32_t height, const char *out_path) {
    if (!rgba || width <= 0 || height <= 0 || !out_path || out_path[0] == '\0') return false;
    size_t row_bytes = (size_t)width * 4u;
    size_t total = row_bytes * (size_t)height;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    if (!cs) return false;
    CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, rgba, total, NULL);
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
    if (!url) {
        CGImageRelease(image);
        return false;
    }
    CGImageDestinationRef dest = CGImageDestinationCreateWithURL(
        (__bridge CFURLRef)url,
        (__bridge CFStringRef)UTTypePNG.identifier,
        1,
        NULL
    );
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

static bool bp_screen_has_fullscreen_window(NSScreen *screen) {
    if (!screen) return false;
    NSNumber *screen_number = screen.deviceDescription[@"NSScreenNumber"];
    if (!screen_number) return false;
    CGDirectDisplayID display_id = [screen_number unsignedIntValue];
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
        CGFloat overlap_area = overlap.size.width * overlap.size.height;
        if (overlap_area >= display_area * 0.95) {
            found = true;
            break;
        }
    }
    CFRelease(list);
    return found;
}

static bool bp_is_on_battery_internal(void) {
    if (@available(macOS 12.0, *)) {
        if ([[NSProcessInfo processInfo] isLowPowerModeEnabled]) return true;
    }
    CFTypeRef info = IOPSCopyPowerSourcesInfo();
    if (!info) return false;
    CFStringRef src = IOPSGetProvidingPowerSourceType(info);
    bool on_battery = (src != NULL && CFStringCompare(src, CFSTR(kIOPSBatteryPowerValue), 0) == kCFCompareEqualTo);
    CFRelease(info);
    return on_battery;
}

// -----------------------------------------------------------------------------
// Query APIs (safe inside pkg/ui GUI process)
// -----------------------------------------------------------------------------

int32_t bp_host_platform_os(void) {
    return BP_OS_MACOS;
}

int32_t bp_host_monitor_count(void) {
    @autoreleasepool {
        NSArray<NSScreen *> *screens = [NSScreen screens];
        return (int32_t)screens.count;
    }
}

int32_t bp_host_monitor_info(int32_t index, BpMonitorInfo *out) {
    if (!out || index < 0) return -1;
    @autoreleasepool {
        NSArray<NSScreen *> *screens = [NSScreen screens];
        if ((NSUInteger)index >= screens.count) return -1;
        NSScreen *s = screens[(NSUInteger)index];
        NSRect f = s.frame;
        CGFloat scale = s.backingScaleFactor;
        out->index = index;
        out->x = (int32_t)f.origin.x;
        out->y = (int32_t)f.origin.y;
        out->width = (int32_t)f.size.width;
        out->height = (int32_t)f.size.height;
        out->scale_milli = (int32_t)(scale * 1000.0 + 0.5);
        out->is_primary = (index == 0) ? 1 : 0;
        const char *name = "Display";
        if (s.localizedName && s.localizedName.UTF8String) {
            name = s.localizedName.UTF8String;
        }
        bp_copy_cstr(out->name, sizeof(out->name), name);
        return 0;
    }
}

int32_t bp_host_is_fullscreen_active(void) {
    @autoreleasepool {
        for (NSScreen *s in [NSScreen screens]) {
            if (bp_screen_has_fullscreen_window(s)) return 1;
        }
        return 0;
    }
}

int32_t bp_host_is_on_battery(void) {
    @autoreleasepool {
        return bp_is_on_battery_internal() ? 1 : 0;
    }
}

int32_t bp_host_current_exe_path(uint8_t *out_buf, size_t out_cap) {
    if (!out_buf || out_cap == 0) return -1;
    uint32_t sz = (uint32_t)out_cap;
    if (_NSGetExecutablePath((char *)out_buf, &sz) != 0) {
        return -1;
    }
    size_t len = strnlen((const char *)out_buf, out_cap);
    return (int32_t)len;
}

// -----------------------------------------------------------------------------
// Offscreen Metal GPU shader renderer & PNG helper
// -----------------------------------------------------------------------------

int32_t bp_host_save_rgba_png(const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height, const char *out_png_path) {
    if (!rgba || width <= 0 || height <= 0 || rgba_len < (size_t)width * (size_t)height * 4u) return -1;
    @autoreleasepool {
        return bp_write_png_rgba(rgba, width, height, out_png_path) ? 0 : -1;
    }
}

int32_t bp_host_render_shader_png(
    const char    *msl_src,
    size_t         msl_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        width,
    int32_t        height,
    float          time_sec,
    const char    *out_png_path
) {
    if (!msl_src || msl_len == 0 || width <= 0 || height <= 0 || !out_png_path) return -1;
    @autoreleasepool {
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) {
            fprintf(stderr, "bloodpaper: no Metal device available\n");
            return -2;
        }
        NSString *source = [[NSString alloc] initWithBytes:msl_src length:msl_len encoding:NSUTF8StringEncoding];
        if (!source) return -3;

        NSError *err = nil;
        MTLCompileOptions *opts = bp_make_mtl_compile_options();
        id<MTLLibrary> lib = [device newLibraryWithSource:source options:opts error:&err];
        if (!lib) {
            fprintf(stderr, "bloodpaper: MSL compile error: %s\n", err.localizedDescription.UTF8String ?: "unknown");
            return -4;
        }
        id<MTLFunction> vs = [lib newFunctionWithName:@"shader_vs"];
        id<MTLFunction> fs = [lib newFunctionWithName:@"shader_fs"];
        if (!vs || !fs) {
            fprintf(stderr, "bloodpaper: missing shader_vs or shader_fs entry points\n");
            return -5;
        }
        MTLRenderPipelineDescriptor *pdesc = [[MTLRenderPipelineDescriptor alloc] init];
        pdesc.vertexFunction = vs;
        pdesc.fragmentFunction = fs;
        pdesc.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
        id<MTLRenderPipelineState> pso = [device newRenderPipelineStateWithDescriptor:pdesc error:&err];
        if (!pso) {
            fprintf(stderr, "bloodpaper: pipeline error: %s\n", err.localizedDescription.UTF8String ?: "unknown");
            return -6;
        }

        MTLTextureDescriptor *tdesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                                         width:(NSUInteger)width
                                                                                        height:(NSUInteger)height
                                                                                     mipmapped:NO];
        tdesc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        tdesc.storageMode = MTLStorageModeShared;
        id<MTLTexture> tex = [device newTextureWithDescriptor:tdesc];
        if (!tex) return -7;

        id<MTLCommandQueue> queue = [device newCommandQueue];
        if (!queue) return -8;
        id<MTLCommandBuffer> cmd = [queue commandBuffer];
        MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
        rpd.colorAttachments[0].texture = tex;
        rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
        rpd.colorAttachments[0].clearColor = MTLClearColorMake(0.0, 0.0, 0.0, 1.0);
        rpd.colorAttachments[0].storeAction = MTLStoreActionStore;

        id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
        [enc setRenderPipelineState:pso];

        BpShaderFrame frame = {
            .res_x = (float)width,
            .res_y = (float)height,
            .time = time_sec,
            .dpr = 1.0f,
            .ptr_x = 0.5f,
            .ptr_y = 0.5f,
            .seed = 0.0f,
            .pad = 0.0f,
        };
        [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
        [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];

        uint8_t zero_params[16] = {0};
        const void *pbytes = (params && params_len > 0) ? (const void *)params : (const void *)zero_params;
        NSUInteger plen = (params && params_len > 0) ? (NSUInteger)params_len : sizeof(zero_params);
        [enc setFragmentBytes:pbytes length:plen atIndex:1];

        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [enc endEncoding];
        [cmd commit];
        [cmd waitUntilCompleted];

        if (cmd.status != MTLCommandBufferStatusCompleted) {
            fprintf(stderr, "bloodpaper: Metal command buffer failed\n");
            return -9;
        }

        size_t row_bytes = (size_t)width * 4u;
        size_t total = row_bytes * (size_t)height;
        uint8_t *rgba = (uint8_t *)malloc(total);
        if (!rgba) return -10;
        [tex getBytes:rgba
          bytesPerRow:row_bytes
           fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height)
          mipmapLevel:0];
        bool ok = bp_write_png_rgba(rgba, width, height, out_png_path);
        free(rgba);
        return ok ? 0 : -11;
    }
}

// -----------------------------------------------------------------------------
// Process lifecycle helpers
// -----------------------------------------------------------------------------

int32_t bp_host_spawn_detached(const char *exe_path, const char *args_nul_sep, size_t args_len, int64_t *out_pid) {
    if (!exe_path || exe_path[0] == '\0' || !out_pid) return -1;
    *out_pid = 0;

    // Count NUL-separated arguments inside args_nul_sep[0..args_len).
    size_t argc = 1; // argv[0] = exe_path
    size_t pos = 0;
    while (args_nul_sep && pos < args_len) {
        size_t len = strnlen(args_nul_sep + pos, args_len - pos);
        if (len > 0) argc++;
        pos += len + 1;
    }

    char **argv = (char **)calloc(argc + 1, sizeof(char *));
    if (!argv) return -2;
    size_t idx = 0;
    argv[idx++] = strdup(exe_path);
    pos = 0;
    while (args_nul_sep && pos < args_len && idx < argc) {
        size_t len = strnlen(args_nul_sep + pos, args_len - pos);
        if (len > 0) {
            char *copy = (char *)malloc(len + 1);
            if (!copy) {
                for (size_t i = 0; i < idx; i++) free(argv[i]);
                free(argv);
                return -2;
            }
            memcpy(copy, args_nul_sep + pos, len);
            copy[len] = '\0';
            argv[idx++] = copy;
        }
        pos += len + 1;
    }
    argv[idx] = NULL;

    posix_spawnattr_t attr;
    posix_spawnattr_init(&attr);
    posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETSID);

    posix_spawn_file_actions_t fa;
    posix_spawn_file_actions_init(&fa);
    posix_spawn_file_actions_addopen(&fa, STDIN_FILENO, "/dev/null", O_RDONLY, 0);
    posix_spawn_file_actions_addopen(&fa, STDOUT_FILENO, "/dev/null", O_WRONLY, 0);
    posix_spawn_file_actions_addopen(&fa, STDERR_FILENO, "/dev/null", O_WRONLY, 0);

    pid_t pid = 0;
    char **envp = *_NSGetEnviron();
    int rc = posix_spawn(&pid, exe_path, &fa, &attr, argv, envp);

    posix_spawn_file_actions_destroy(&fa);
    posix_spawnattr_destroy(&attr);
    for (size_t i = 0; i < idx; i++) free(argv[i]);
    free(argv);

    if (rc != 0) return -rc;
    *out_pid = (int64_t)pid;
    return 0;
}

int32_t bp_host_terminate_pid(int64_t pid) {
    if (pid <= 1 || pid > INT32_MAX || (pid_t)pid == getpid()) return -EINVAL;

    char current_raw[PATH_MAX];
    uint32_t current_size = (uint32_t)sizeof(current_raw);
    if (_NSGetExecutablePath(current_raw, &current_size) != 0) return -ENAMETOOLONG;
    char current_path[PATH_MAX];
    if (!realpath(current_raw, current_path)) return -errno;

    char target_raw[PROC_PIDPATHINFO_MAXSIZE];
    errno = 0;
    int target_len = proc_pidpath((pid_t)pid, target_raw, sizeof(target_raw));
    if (target_len <= 0) {
        if (errno == ESRCH) return 0;
        return errno != 0 ? -errno : -EIO;
    }
    if ((size_t)target_len >= sizeof(target_raw)) return -ENAMETOOLONG;
    target_raw[target_len] = '\0';
    char target_path[PATH_MAX];
    if (!realpath(target_raw, target_path)) {
        int saved = errno;
        if (kill((pid_t)pid, 0) != 0 && errno == ESRCH) return 0;
        return -saved;
    }
    if (strcmp(current_path, target_path) != 0) return -EPERM;

    if (kill((pid_t)pid, SIGTERM) == 0) return 0;
    if (errno == ESRCH) return 0;
    return -errno;
}

// -----------------------------------------------------------------------------
// Desktop wallpaper window & runners (executed in dedicated wallpaper process)
// -----------------------------------------------------------------------------

@interface BpWallpaperWindow : NSWindow
@end

@implementation BpWallpaperWindow
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

static NSArray<NSScreen *> *bp_target_screens(int32_t monitor_idx) {
    NSArray<NSScreen *> *all = [NSScreen screens];
    if (monitor_idx >= 0 && (NSUInteger)monitor_idx < all.count) {
        return @[ all[(NSUInteger)monitor_idx] ];
    }
    return all;
}

static BpWallpaperWindow *bp_create_desktop_window(NSScreen *screen) {
    BpWallpaperWindow *win = [[BpWallpaperWindow alloc]
        initWithContentRect:screen.frame
                  styleMask:NSWindowStyleMaskBorderless
                    backing:NSBackingStoreBuffered
                      defer:NO];
    win.level = (NSWindowLevel)(CGWindowLevelForKey(kCGDesktopWindowLevelKey) + 1);
    win.collectionBehavior =
        NSWindowCollectionBehaviorCanJoinAllSpaces |
        NSWindowCollectionBehaviorStationary |
        NSWindowCollectionBehaviorIgnoresCycle;
    win.ignoresMouseEvents = YES;
    win.opaque = YES;
    win.hasShadow = NO;
    win.backgroundColor = [NSColor blackColor];
    win.contentView.wantsLayer = YES;
    [win setFrame:screen.frame display:YES];
    return win;
}

static void bp_install_exit_handlers(int32_t duration_sec, NSMutableArray *retain_bag) {
    signal(SIGTERM, SIG_IGN);
    signal(SIGINT, SIG_IGN);

    dispatch_source_t sigterm = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, SIGTERM, 0, dispatch_get_main_queue());
    dispatch_source_set_event_handler(sigterm, ^{
        [NSApp stop:nil];
        NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                           location:NSZeroPoint
                                      modifierFlags:0
                                          timestamp:0
                                       windowNumber:0
                                            context:nil
                                            subtype:0
                                              data1:0
                                              data2:0];
        [NSApp postEvent:wake atStart:YES];
    });
    dispatch_resume(sigterm);
    [retain_bag addObject:sigterm];

    dispatch_source_t sigint = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, SIGINT, 0, dispatch_get_main_queue());
    dispatch_source_set_event_handler(sigint, ^{
        [NSApp stop:nil];
        NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                           location:NSZeroPoint
                                      modifierFlags:0
                                          timestamp:0
                                       windowNumber:0
                                            context:nil
                                            subtype:0
                                              data1:0
                                              data2:0];
        [NSApp postEvent:wake atStart:YES];
    });
    dispatch_resume(sigint);
    [retain_bag addObject:sigint];

    if (duration_sec > 0) {
        NSTimer *exitTimer = [NSTimer scheduledTimerWithTimeInterval:(NSTimeInterval)duration_sec
                                                             repeats:NO
                                                               block:^(__unused NSTimer *t) {
            [NSApp stop:nil];
            NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                               location:NSZeroPoint
                                          modifierFlags:0
                                              timestamp:0
                                           windowNumber:0
                                                context:nil
                                                subtype:0
                                                  data1:0
                                                  data2:0];
            [NSApp postEvent:wake atStart:YES];
        }];
        [retain_bag addObject:exitTimer];
    }
}

static void bp_setup_app(void) {
    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
    [app finishLaunching];
}

int32_t bp_host_run_video(
    const char *path,
    int32_t     monitor_idx,
    int32_t     scale_mode,
    int32_t     volume,
    int32_t     muted,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
) {
    if (!path || path[0] == '\0') return -1;
    @autoreleasepool {
        bp_setup_app();
        NSString *nsPath = [NSString stringWithUTF8String:path];
        NSURL *url = nsPath ? [NSURL fileURLWithPath:nsPath] : nil;
        if (!url) return -2;

        NSMutableArray *windows = [NSMutableArray array];
        NSMutableArray *players = [NSMutableArray array];
        NSMutableArray *loopers = [NSMutableArray array];
        NSMutableArray *bag = [NSMutableArray array];

        AVLayerVideoGravity gravity = AVLayerVideoGravityResizeAspectFill;
        if (scale_mode == BP_SCALE_FIT) gravity = AVLayerVideoGravityResizeAspect;
        else if (scale_mode == BP_SCALE_STRETCH) gravity = AVLayerVideoGravityResize;

        float vol = (float)volume / 100.0f;
        if (vol < 0.0f) vol = 0.0f;
        if (vol > 1.0f) vol = 1.0f;

        NSArray<NSScreen *> *screens = bp_target_screens(monitor_idx);
        for (NSUInteger i = 0; i < screens.count; i++) {
            NSScreen *screen = screens[i];
            BpWallpaperWindow *win = bp_create_desktop_window(screen);
            AVPlayerItem *item = [AVPlayerItem playerItemWithURL:url];
            AVQueuePlayer *player = [[AVQueuePlayer alloc] init];
            AVPlayerLooper *looper = [AVPlayerLooper playerLooperWithPlayer:player templateItem:item];
            player.muted = (muted != 0) || (i > 0);
            player.volume = vol;

            AVPlayerLayer *layer = [AVPlayerLayer playerLayerWithPlayer:player];
            layer.videoGravity = gravity;
            layer.frame = win.contentView.bounds;
            layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
            [win.contentView.layer addSublayer:layer];
            [win orderBack:nil];
            [win makeKeyAndOrderFront:nil];
            [win orderFrontRegardless];
            [player play];

            [windows addObject:win];
            [players addObject:player];
            [loopers addObject:looper];
        }

        if (pause_fs || pause_bat) {
            NSTimer *policyTimer = [NSTimer scheduledTimerWithTimeInterval:1.0 repeats:YES block:^(__unused NSTimer *t) {
                bool on_bat = pause_bat && bp_is_on_battery_internal();
                for (NSUInteger i = 0; i < windows.count; i++) {
                    BpWallpaperWindow *win = windows[i];
                    AVQueuePlayer *player = players[i];
                    bool fs = pause_fs && bp_screen_has_fullscreen_window(win.screen);
                    if (fs || on_bat) {
                        if (player.rate > 0.0f) [player pause];
                    } else {
                        if (player.rate == 0.0f) [player play];
                    }
                }
            }];
            [bag addObject:policyTimer];
        }

        bp_install_exit_handlers(duration_sec, bag);
        [NSApp run];
        for (AVQueuePlayer *p in players) [p pause];
        return 0;
    }
}

@interface BpShaderViewState : NSObject
@property (nonatomic, strong) BpWallpaperWindow *window;
@property (nonatomic, strong) CAMetalLayer *layer;
@property (nonatomic, strong) id<MTLRenderPipelineState> pipeline;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, assign) BOOL paused_fs;
@end

@implementation BpShaderViewState
@end

int32_t bp_host_run_shader_msl(
    const char    *msl_src,
    size_t         msl_len,
    const uint8_t *params,
    size_t         params_len,
    int32_t        monitor_idx,
    int32_t        fps_limit,
    int32_t        pause_fs,
    int32_t        pause_bat,
    int32_t        duration_sec
) {
    if (!msl_src || msl_len == 0) return -1;
    @autoreleasepool {
        bp_setup_app();
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return -2;

        NSString *source = [[NSString alloc] initWithBytes:msl_src length:msl_len encoding:NSUTF8StringEncoding];
        if (!source) return -3;
        NSError *err = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:source options:bp_make_mtl_compile_options() error:&err];
        if (!lib) {
            fprintf(stderr, "bloodpaper: MSL compile error: %s\n", err.localizedDescription.UTF8String ?: "unknown");
            return -4;
        }
        id<MTLFunction> vs = [lib newFunctionWithName:@"shader_vs"];
        id<MTLFunction> fs = [lib newFunctionWithName:@"shader_fs"];
        if (!vs || !fs) return -5;

        MTLRenderPipelineDescriptor *pdesc = [[MTLRenderPipelineDescriptor alloc] init];
        pdesc.vertexFunction = vs;
        pdesc.fragmentFunction = fs;
        pdesc.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
        id<MTLRenderPipelineState> pso = [device newRenderPipelineStateWithDescriptor:pdesc error:&err];
        if (!pso) return -6;

        uint8_t zero_params[16] = {0};
        NSData *paramData = (params && params_len > 0)
            ? [NSData dataWithBytes:params length:params_len]
            : [NSData dataWithBytes:zero_params length:sizeof(zero_params)];

        NSMutableArray<BpShaderViewState *> *states = [NSMutableArray array];
        NSMutableArray *bag = [NSMutableArray array];
        for (NSScreen *screen in bp_target_screens(monitor_idx)) {
            BpWallpaperWindow *win = bp_create_desktop_window(screen);
            CAMetalLayer *ml = [CAMetalLayer layer];
            ml.device = device;
            ml.pixelFormat = MTLPixelFormatBGRA8Unorm;
            ml.framebufferOnly = YES;
            ml.frame = win.contentView.bounds;
            ml.contentsScale = screen.backingScaleFactor;
            ml.drawableSize = CGSizeMake(
                screen.frame.size.width * screen.backingScaleFactor,
                screen.frame.size.height * screen.backingScaleFactor
            );
            ml.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
            [win.contentView.layer addSublayer:ml];
            [win orderFrontRegardless];

            BpShaderViewState *st = [[BpShaderViewState alloc] init];
            st.window = win;
            st.layer = ml;
            st.pipeline = pso;
            st.queue = [device newCommandQueue];
            [states addObject:st];
        }

        double fps = (fps_limit >= 15 && fps_limit <= 120) ? (double)fps_limit : 60.0;
        NSDate *start = [NSDate date];
        __block bool cached_on_bat = false;
        __block CFAbsoluteTime last_policy_check = 0.0;
        NSTimer *frameTimer = [NSTimer scheduledTimerWithTimeInterval:(1.0 / fps)
                                                              repeats:YES
                                                                block:^(__unused NSTimer *t) {
            CFAbsoluteTime now = CFAbsoluteTimeGetCurrent();
            if (now - last_policy_check >= 1.0) {
                cached_on_bat = pause_bat && bp_is_on_battery_internal();
                for (BpShaderViewState *st in states) {
                    st.paused_fs = pause_fs && bp_screen_has_fullscreen_window(st.window.screen);
                }
                last_policy_check = now;
            }
            if (cached_on_bat) return;
            float elapsed = (float)[[NSDate date] timeIntervalSinceDate:start];
            NSPoint mouse = [NSEvent mouseLocation];

            for (BpShaderViewState *st in states) {
                if (st.paused_fs) continue;
                id<CAMetalDrawable> drawable = [st.layer nextDrawable];
                if (!drawable) continue;

                NSRect sf = st.window.screen.frame;
                float px_n = sf.size.width > 0 ? (float)((mouse.x - sf.origin.x) / sf.size.width) : 0.5f;
                float py_n = sf.size.height > 0 ? (float)(1.0 - (mouse.y - sf.origin.y) / sf.size.height) : 0.5f;
                if (px_n < 0.0f) px_n = 0.0f;
                if (px_n > 1.0f) px_n = 1.0f;
                if (py_n < 0.0f) py_n = 0.0f;
                if (py_n > 1.0f) py_n = 1.0f;

                BpShaderFrame fr = {
                    .res_x = (float)drawable.texture.width,
                    .res_y = (float)drawable.texture.height,
                    .time = elapsed,
                    .dpr = (float)st.layer.contentsScale,
                    .ptr_x = px_n,
                    .ptr_y = py_n,
                    .seed = 0.0f,
                    .pad = 0.0f,
                };

                id<MTLCommandBuffer> cmd = [st.queue commandBuffer];
                MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
                rpd.colorAttachments[0].texture = drawable.texture;
                rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
                rpd.colorAttachments[0].storeAction = MTLStoreActionStore;

                id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
                [enc setRenderPipelineState:st.pipeline];
                [enc setVertexBytes:&fr length:sizeof(fr) atIndex:0];
                [enc setFragmentBytes:&fr length:sizeof(fr) atIndex:0];
                [enc setFragmentBytes:paramData.bytes length:paramData.length atIndex:1];
                [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
                [enc endEncoding];
                [cmd presentDrawable:drawable];
                [cmd commit];
            }
        }];
        [bag addObject:frameTimer];

        bp_install_exit_handlers(duration_sec, bag);
        [NSApp run];
        return 0;
    }
}

int32_t bp_host_run_web(
    const char *url_or_path,
    const char *props_json,
    int32_t     monitor_idx,
    int32_t     pause_fs,
    int32_t     pause_bat,
    int32_t     duration_sec
) {
    if (!url_or_path || url_or_path[0] == '\0') return -1;
    @autoreleasepool {
        bp_setup_app();
        NSString *target = [NSString stringWithUTF8String:url_or_path];
        if (!target) return -2;
        bool is_http = [target hasPrefix:@"http://"] || [target hasPrefix:@"https://"];
        NSURL *url = is_http ? [NSURL URLWithString:target] : [NSURL fileURLWithPath:target];
        if (!url) return -2;

        NSData *props_data = [(props_json && props_json[0] != '\0') ? [NSString stringWithUTF8String:props_json] : @"{}" dataUsingEncoding:NSUTF8StringEncoding];
        NSError *json_error = nil;
        id props_object = props_data ? [NSJSONSerialization JSONObjectWithData:props_data options:0 error:&json_error] : nil;
        if (!props_object || (![props_object isKindOfClass:[NSDictionary class]] && ![props_object isKindOfClass:[NSArray class]])) {
            fprintf(stderr, "bloodpaper: invalid web props JSON, using empty object\n");
            props_object = @{};
        }
        NSData *safe_props_data = [NSJSONSerialization dataWithJSONObject:props_object options:0 error:&json_error];
        if (!safe_props_data) {
            fprintf(stderr, "bloodpaper: failed to serialize web props JSON, using empty object\n");
            safe_props_data = [NSJSONSerialization dataWithJSONObject:@{} options:0 error:NULL];
        }
        NSString *safe_props = [[NSString alloc] initWithData:safe_props_data encoding:NSUTF8StringEncoding] ?: @"{}";
        NSString *escaped_props = [safe_props stringByReplacingOccurrencesOfString:@"\\" withString:@"\\\\"];
        escaped_props = [escaped_props stringByReplacingOccurrencesOfString:@"'" withString:@"\\'"];
        escaped_props = [escaped_props stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"];
        escaped_props = [escaped_props stringByReplacingOccurrencesOfString:@"\r" withString:@"\\r"];
        escaped_props = [escaped_props stringByReplacingOccurrencesOfString:[NSString stringWithFormat:@"%C", (unichar)0x2028] withString:@"\\u2028"];
        escaped_props = [escaped_props stringByReplacingOccurrencesOfString:[NSString stringWithFormat:@"%C", (unichar)0x2029] withString:@"\\u2029"];
        escaped_props = [escaped_props stringByReplacingOccurrencesOfString:@"</" withString:@"<\\/"];
        NSString *bridgeJs = [NSString stringWithFormat:
            @"window.__bpProps = JSON.parse('%@');"
            @"window.wallpaperPropertyListener = window.wallpaperPropertyListener || {};"
            @"window.addEventListener('DOMContentLoaded', function() {"
            @"  if (typeof window.wallpaperPropertyListener.applyUserProperties === 'function') {"
            @"    window.wallpaperPropertyListener.applyUserProperties(window.__bpProps);"
            @"  }"
            @"});", escaped_props];

        NSMutableArray *windows = [NSMutableArray array];
        NSMutableArray<WKWebView *> *webviews = [NSMutableArray array];
        NSMutableArray<NSScreen *> *target_screens = [NSMutableArray array];
        NSMutableArray<NSNumber *> *paused_states = [NSMutableArray array];
        NSMutableArray *bag = [NSMutableArray array];
        for (NSScreen *screen in bp_target_screens(monitor_idx)) {
            BpWallpaperWindow *win = bp_create_desktop_window(screen);
            WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
            WKUserScript *script = [[WKUserScript alloc] initWithSource:bridgeJs
                                                          injectionTime:WKUserScriptInjectionTimeAtDocumentStart
                                                       forMainFrameOnly:YES];
            [cfg.userContentController addUserScript:script];
            @try {
                [cfg.preferences setValue:@YES forKey:@"allowFileAccessFromFileURLs"];
            } @catch (NSException *ex) {
                fprintf(stderr, "bloodpaper: could not enable WKWebView file access: %s\n", ex.reason.UTF8String ?: "unknown");
            }
            WKWebView *web = [[WKWebView alloc] initWithFrame:win.contentView.bounds configuration:cfg];
            web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
            if (is_http) {
                [web loadRequest:[NSURLRequest requestWithURL:url]];
            } else {
                [web loadFileURL:url allowingReadAccessToURL:[url URLByDeletingLastPathComponent]];
            }
            [win.contentView addSubview:web];
            [win orderFrontRegardless];
            [windows addObject:win];
            [webviews addObject:web];
            [target_screens addObject:screen];
            [paused_states addObject:@NO];
        }

        if (pause_fs || pause_bat) {
            NSTimer *policyTimer = [NSTimer scheduledTimerWithTimeInterval:1.0 repeats:YES block:^(__unused NSTimer *t) {
                bool on_bat = pause_bat && bp_is_on_battery_internal();
                for (NSUInteger i = 0; i < windows.count; i++) {
                    BpWallpaperWindow *win = windows[i];
                    WKWebView *web = webviews[i];
                    NSScreen *scr = win.screen ?: target_screens[i];
                    bool paused = on_bat || (pause_fs && bp_screen_has_fullscreen_window(scr));
                    if (paused == paused_states[i].boolValue) continue;
                    paused_states[i] = @(paused);
                    [web evaluateJavaScript:paused ? @"window.wallpaperPropertyListener && window.wallpaperPropertyListener.setPaused && window.wallpaperPropertyListener.setPaused(true);" : @"window.wallpaperPropertyListener && window.wallpaperPropertyListener.setPaused && window.wallpaperPropertyListener.setPaused(false);" completionHandler:nil];
                    if (paused) {
                        [win orderOut:nil];
                    } else {
                        [win orderFrontRegardless];
                    }
                }
            }];
            [bag addObject:policyTimer];
        }

        bp_install_exit_handlers(duration_sec, bag);
        [NSApp run];
        return 0;
    }
}

int32_t bp_host_run_rgba_image(
    const uint8_t *rgba,
    size_t         rgba_len,
    int32_t        width,
    int32_t        height,
    int32_t        monitor_idx,
    int32_t        scale_mode,
    int32_t        duration_sec
) {
    if (!rgba || width <= 0 || height <= 0 || rgba_len < (size_t)width * (size_t)height * 4u) return -1;
    @autoreleasepool {
        bp_setup_app();
        size_t row_bytes = (size_t)width * 4u;
        size_t total = row_bytes * (size_t)height;
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGDataProviderRef provider = CGDataProviderCreateWithData(NULL, rgba, total, NULL);
        CGImageRef img = CGImageCreate(
            (size_t)width, (size_t)height, 8, 32, row_bytes, cs,
            (CGBitmapInfo)kCGImageAlphaLast | kCGBitmapByteOrderDefault,
            provider, NULL, false, kCGRenderingIntentDefault
        );
        CGDataProviderRelease(provider);
        CGColorSpaceRelease(cs);
        if (!img) return -2;

        CALayerContentsGravity gravity = kCAGravityResizeAspectFill;
        if (scale_mode == BP_SCALE_FIT) gravity = kCAGravityResizeAspect;
        else if (scale_mode == BP_SCALE_STRETCH) gravity = kCAGravityResize;

        NSMutableArray *windows = [NSMutableArray array];
        NSMutableArray *bag = [NSMutableArray array];
        for (NSScreen *screen in bp_target_screens(monitor_idx)) {
            BpWallpaperWindow *win = bp_create_desktop_window(screen);
            CALayer *layer = [CALayer layer];
            layer.frame = win.contentView.bounds;
            layer.contents = (__bridge id)img;
            layer.contentsGravity = gravity;
            layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
            [win.contentView.layer addSublayer:layer];
            [win orderFrontRegardless];
            [windows addObject:win];
        }
        CGImageRelease(img);

        bp_install_exit_handlers(duration_sec, bag);
        [NSApp run];
        return 0;
    }
}
