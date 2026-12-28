#include "bp_mac_internal.h"
#include <IOKit/ps/IOPowerSources.h>

@interface BpLegacyPolicyContext : NSObject
@property (nonatomic, copy) void (^refresh)(BOOL sleeping);
@property (nonatomic, copy) void (^onScreenChange)(void);
@property (nonatomic, assign) BOOL sleeping;
@property (nonatomic, assign) BOOL screenSleeping;
@property (nonatomic, assign) BOOL screenLocked;
@property (nonatomic, assign) CFRunLoopSourceRef powerSource;
@end
@implementation BpLegacyPolicyContext
- (BOOL)isSuspended { return _sleeping || _screenSleeping || _screenLocked; }
- (void)dealloc {
    if (_powerSource) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), _powerSource, kCFRunLoopDefaultMode);
        CFRelease(_powerSource);
    }
}
@end
static void bp_mac_legacy_power_changed(void *context) {
    @autoreleasepool {
        BpLegacyPolicyContext *value = (__bridge BpLegacyPolicyContext *)context;
        if (value.refresh) value.refresh([value isSuspended]);
    }
}

static void bp_mac_close_legacy_windows(NSMutableArray<BpWallpaperWindow *> *windows) {
    for (BpWallpaperWindow *w in windows) {
        [w orderOut:nil];
        [w close];
    }
    [windows removeAllObjects];
}

static void bp_mac_sync_legacy_window_frames(NSArray<BpWallpaperWindow *> *windows) {
    NSArray<NSScreen *> *screens = [NSScreen screens];
    for (BpWallpaperWindow *w in windows) {
        for (NSScreen *scr in screens) {
            if ([bp_mac_screen_display_id(scr) isEqualToString:w.bpDisplayId]) {
                if (!NSEqualRects(w.frame, scr.frame)) [w setFrame:scr.frame display:YES];
                w.contentView.layer.contentsScale = scr.backingScaleFactor;
                break;
            }
        }
    }
}

static NSMutableArray<BpWallpaperWindow *> *bp_mac_create_legacy_windows(int32_t monitor_idx) {
    NSMutableArray<BpWallpaperWindow *> *windows = [NSMutableArray array];
    for (NSScreen *scr in bp_mac_target_screens_by_index(monitor_idx)) {
        BpWallpaperWindow *w = bp_mac_create_desktop_window(scr, bp_mac_screen_display_id(scr));
        [w orderFrontRegardless];
        [windows addObject:w];
    }
    return windows;
}

static void bp_mac_observe_policy(NSArray<BpWallpaperWindow *> *windows, bool pause_fs, bool pause_bat,
    void (^refresh)(BOOL sleeping), void (^onScreenChange)(void), NSMutableArray *observers) {
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    NSNotificationCenter *workspace = [NSWorkspace sharedWorkspace].notificationCenter;
    NSDistributedNotificationCenter *dist = [NSDistributedNotificationCenter defaultCenter];
    BpLegacyPolicyContext *context = [[BpLegacyPolicyContext alloc] init];
    context.refresh = refresh;
    context.onScreenChange = onScreenChange;
    NSArray *names = @[NSProcessInfoPowerStateDidChangeNotification, NSWindowDidChangeOcclusionStateNotification,
        NSWorkspaceWillSleepNotification, NSWorkspaceDidWakeNotification,
        NSWorkspaceScreensDidSleepNotification, NSWorkspaceScreensDidWakeNotification,
        NSApplicationDidChangeScreenParametersNotification, NSWorkspaceActiveSpaceDidChangeNotification];
    for (NSNotificationName name in names) {
        NSNotificationCenter *center = [name hasPrefix:@"NSWorkspace"] ? workspace : nc;
        [observers addObject:[center addObserverForName:name object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(NSNotification *note) {
            if ([note.name isEqualToString:NSWorkspaceWillSleepNotification]) context.sleeping = YES;
            else if ([note.name isEqualToString:NSWorkspaceDidWakeNotification]) {
                context.sleeping = NO; context.screenSleeping = NO;
                for (BpWallpaperWindow *w in windows) w.bpEverVisible = NO;
            } else if ([note.name isEqualToString:NSWorkspaceScreensDidSleepNotification]) context.screenSleeping = YES;
            else if ([note.name isEqualToString:NSWorkspaceScreensDidWakeNotification]) {
                context.screenSleeping = NO;
                for (BpWallpaperWindow *w in windows) w.bpEverVisible = NO;
            } else if ([note.name isEqualToString:NSApplicationDidChangeScreenParametersNotification]) {
                bp_mac_sync_legacy_window_frames(windows);
                if (context.onScreenChange) context.onScreenChange();
            }
            if (context.refresh) context.refresh([context isSuspended]);
        }]];
    }
    [observers addObject:[dist addObserverForName:@"com.apple.screenIsLocked" object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            context.screenLocked = YES; if (context.refresh) context.refresh([context isSuspended]);
        }]];
    [observers addObject:[dist addObserverForName:@"com.apple.screenIsUnlocked" object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            context.screenLocked = NO;
            for (BpWallpaperWindow *w in windows) w.bpEverVisible = NO;
            if (context.refresh) context.refresh([context isSuspended]);
        }]];
    CFRunLoopSourceRef power = IOPSNotificationCreateRunLoopSource(bp_mac_legacy_power_changed, (__bridge void *)context);
    if (power) { context.powerSource = power; CFRunLoopAddSource(CFRunLoopGetMain(), power, kCFRunLoopDefaultMode); }
    [observers addObject:context];
    if ((!pause_fs && !pause_bat) || windows.count == 0) return;
    refresh(NO);
}

static void bp_mac_remove_legacy_policy_observers(NSMutableArray *observers) {
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    NSNotificationCenter *workspace = [NSWorkspace sharedWorkspace].notificationCenter;
    NSDistributedNotificationCenter *dist = [NSDistributedNotificationCenter defaultCenter];
    for (id observer in observers) {
        [nc removeObserver:observer];
        [workspace removeObserver:observer];
        [dist removeObserver:observer];
    }
    [observers removeAllObjects];
}

static BpErr bp_mac_run_legacy_media_loop(
    NSMutableArray<BpWallpaperWindow *> *windows, BpMediaRenderer *renderer,
    int32_t pause_fs, int32_t pause_bat, int32_t duration_sec
) {
    NSMutableArray *bag = [NSMutableArray array];
    NSMutableArray *observers = [NSMutableArray array];
    bp_mac_observe_policy(windows, pause_fs != 0, pause_bat != 0, ^(BOOL sleeping) {
        bool g = sleeping || (pause_bat && (bp_mac_is_on_battery_only() || bp_mac_is_low_power_mode()));
        bp_mac_media_set_global_paused(renderer, g);
        if (!g && pause_fs) {
            for (BpWallpaperWindow *w in windows) {
                BOOL vis = (w.occlusionState & NSWindowOcclusionStateVisible) != 0;
                if (vis) w.bpEverVisible = YES;
                bp_mac_media_set_display_paused(renderer, w.bpDisplayId, (w.bpEverVisible && !vis) || bp_mac_screen_has_fullscreen_window(w.screen));
            }
        }
    }, ^{ bp_mac_media_set_render_scale(renderer, 1.0f); }, observers);
    bp_mac_install_exit_handlers(duration_sec, bag);
    [NSApp run];
    bp_mac_remove_legacy_policy_observers(observers);
    bp_mac_cleanup_exit_handlers(bag);
    bp_mac_media_teardown(renderer);
    bp_mac_close_legacy_windows(windows);
    return BP_OK;
}

BpErr bp_host_run_shader_msl(
    const char *msl_src, size_t msl_len, const uint8_t *params, size_t params_len,
    int32_t monitor_idx, int32_t fps_limit, int32_t pause_fs, int32_t pause_bat, int32_t duration_sec
) {
    if (!msl_src || msl_len == 0) return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        bp_mac_setup_app();
        NSString *source = [[NSString alloc] initWithBytes:msl_src length:msl_len encoding:NSUTF8StringEncoding];
        if (!source) return BP_ERR_INVALID_ARG;
        NSData *paramData = (params && params_len > 0) ? [NSData dataWithBytes:params length:params_len] : nil;

        NSMutableArray<BpWallpaperWindow *> *windows = bp_mac_create_legacy_windows(monitor_idx);
        BpErr err = BP_OK;
        BpMetalRenderer *renderer = bp_mac_metal_attach(windows, source, paramData, fps_limit, 1.0f, &err);
        if (!renderer) { bp_mac_close_legacy_windows(windows); return err; }

        NSMutableArray *bag = [NSMutableArray array];
        NSMutableArray *observers = [NSMutableArray array];
        bp_mac_observe_policy(windows, pause_fs != 0, pause_bat != 0, ^(BOOL sleeping) {
            bool g = sleeping || (pause_bat && (bp_mac_is_on_battery_only() || bp_mac_is_low_power_mode()));
            bp_mac_metal_set_global_paused(renderer, g);
            if (!g && pause_fs) {
                for (BpWallpaperWindow *w in windows) {
                    BOOL vis = (w.occlusionState & NSWindowOcclusionStateVisible) != 0;
                    if (vis) w.bpEverVisible = YES;
                    bp_mac_metal_set_display_paused(renderer, w.bpDisplayId, (w.bpEverVisible && !vis) || bp_mac_screen_has_fullscreen_window(w.screen));
                }
            }
        }, ^{ bp_mac_metal_resize(renderer, 1.0f); }, observers);
        bp_mac_install_exit_handlers(duration_sec, bag);
        [NSApp run];
        bp_mac_remove_legacy_policy_observers(observers);
        bp_mac_cleanup_exit_handlers(bag);
        bp_mac_metal_teardown(renderer);
        bp_mac_close_legacy_windows(windows);
        return BP_OK;
    }
}

BpErr bp_host_run_video(
    const char *path, int32_t monitor_idx, int32_t scale_mode, int32_t volume,
    int32_t muted, int32_t pause_fs, int32_t pause_bat, int32_t duration_sec
) {
    if (!path || path[0] == '\0') return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        bp_mac_setup_app();
        NSMutableArray<BpWallpaperWindow *> *windows = bp_mac_create_legacy_windows(monitor_idx);
        BpErr err = BP_OK;
        BpMediaRenderer *r = bp_mac_media_attach_video(windows, [NSString stringWithUTF8String:path], scale_mode, volume, muted != 0, &err);
        if (!r) { bp_mac_close_legacy_windows(windows); return err; }
        return bp_mac_run_legacy_media_loop(windows, r, pause_fs, pause_bat, duration_sec);
    }
}

BpErr bp_host_run_web(
    const char *url_or_path, const char *props_json, int32_t monitor_idx,
    int32_t pause_fs, int32_t pause_bat, int32_t duration_sec
) {
    if (!url_or_path || url_or_path[0] == '\0') return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        bp_mac_setup_app();
        NSMutableArray<BpWallpaperWindow *> *windows = bp_mac_create_legacy_windows(monitor_idx);
        NSString *props = (props_json && props_json[0] != '\0') ? [NSString stringWithUTF8String:props_json] : @"{}";
        BpErr err = BP_OK;
        BpMediaRenderer *r = bp_mac_media_attach_web(windows, [NSString stringWithUTF8String:url_or_path], props, &err);
        if (!r) { bp_mac_close_legacy_windows(windows); return err; }
        return bp_mac_run_legacy_media_loop(windows, r, pause_fs, pause_bat, duration_sec);
    }
}

BpErr bp_host_run_rgba_image(
    const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    int32_t monitor_idx, int32_t scale_mode, int32_t duration_sec
) {
    if (!rgba || width <= 0 || height <= 0) return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        bp_mac_setup_app();
        NSMutableArray<BpWallpaperWindow *> *windows = bp_mac_create_legacy_windows(monitor_idx);
        BpErr err = BP_OK;
        BpMediaRenderer *r = bp_mac_media_attach_rgba(windows, rgba, rgba_len, width, height, scale_mode, &err);
        if (!r) { bp_mac_close_legacy_windows(windows); return err; }
        return bp_mac_run_legacy_media_loop(windows, r, 0, 0, duration_sec);
    }
}
