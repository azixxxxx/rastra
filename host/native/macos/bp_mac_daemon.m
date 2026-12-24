#include "bp_mac_internal.h"

#include <signal.h>

@implementation BpWallpaperWindow
- (BOOL)canBecomeKeyWindow { return NO; }
- (BOOL)canBecomeMainWindow { return NO; }
@end

@implementation BpDaemonState
- (instancetype)init {
    if ((self = [super init])) {
        _windowsByDisplay = [NSMutableDictionary dictionary];
        _retiredWindows = [NSMutableArray array];
        _mode = BP_MODE_IDLE;
        _activeTarget = @"";
        _targetDisplay = @"all";
        _scaleMode = BP_SCALE_FILL;
        _fpsLimit = 60;
        _renderScale = 0.75f;
        _volume = 50;
        _muted = YES;
        _pauseFs = YES;
        _pauseBat = YES;
        _startTimeNs = bp_mac_monotonic_ns();
    }
    return self;
}
@end

void bp_mac_setup_app(void) {
    NSApplication *app = [NSApplication sharedApplication];
    [app setActivationPolicy:NSApplicationActivationPolicyAccessory];
    [app finishLaunching];
}

BpWallpaperWindow *bp_mac_create_desktop_window(NSScreen *screen, NSString *display_id) {
    BpWallpaperWindow *win = [[BpWallpaperWindow alloc]
        initWithContentRect:screen.frame
                  styleMask:NSWindowStyleMaskBorderless
                    backing:NSBackingStoreBuffered
                      defer:NO];
    // Required under ARC: default YES causes double-release SIGSEGV on [win close].
    win.releasedWhenClosed = NO;
    win.bpDisplayId = display_id ?: @"cg-0";
    win.bpEverVisible = NO;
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

NSArray<NSScreen *> *bp_mac_target_screens_by_index(int32_t monitor_idx) {
    NSArray<NSScreen *> *all = [NSScreen screens];
    if (monitor_idx >= 0 && (NSUInteger)monitor_idx < all.count) return @[ all[(NSUInteger)monitor_idx] ];
    return all;
}

NSArray<NSScreen *> *bp_mac_target_screens_by_id(NSString *display_id) {
    NSArray<NSScreen *> *all = [NSScreen screens];
    if (!display_id || display_id.length == 0 || [display_id isEqualToString:@"all"]) return all;
    for (NSScreen *scr in all) {
        if ([bp_mac_screen_display_id(scr) isEqualToString:display_id]) return @[ scr ];
    }
    return all;
}

void bp_mac_post_stop_event(void) {
    [NSApp stop:nil];
    NSEvent *wake = [NSEvent otherEventWithType:NSEventTypeApplicationDefined
                                       location:NSZeroPoint modifierFlags:0 timestamp:0
                                   windowNumber:0 context:nil subtype:0 data1:0 data2:0];
    [NSApp postEvent:wake atStart:YES];
}

void bp_mac_install_exit_handlers(int32_t duration_sec, NSMutableArray *retain_bag) {
    signal(SIGTERM, SIG_IGN);
    signal(SIGINT, SIG_IGN);
    int sigs[2] = { SIGTERM, SIGINT };
    for (int i = 0; i < 2; i++) {
        dispatch_source_t ds = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL, (uintptr_t)sigs[i], 0, dispatch_get_main_queue());
        dispatch_source_set_event_handler(ds, ^{ bp_mac_post_stop_event(); });
        dispatch_resume(ds);
        [retain_bag addObject:ds];
    }
    if (duration_sec > 0) {
        NSTimer *tm = [NSTimer scheduledTimerWithTimeInterval:(NSTimeInterval)duration_sec repeats:NO block:^(__unused NSTimer *t) {
            bp_mac_post_stop_event();
        }];
        [retain_bag addObject:tm];
    }
}

void bp_mac_cleanup_exit_handlers(NSMutableArray *retain_bag) {
    for (id obj in retain_bag) {
        if ([obj isKindOfClass:[NSTimer class]]) {
            [(NSTimer *)obj invalidate];
        } else {
            dispatch_source_cancel((dispatch_source_t)obj);
        }
    }
    [retain_bag removeAllObjects];
}

NSString *bp_mac_mode_name(int32_t mode) {
    switch (mode) {
        case BP_MODE_SHADER: return @"shader";
        case BP_MODE_VIDEO: return @"video";
        case BP_MODE_WEB: return @"web";
        case BP_MODE_IMAGE: return @"image";
        case BP_MODE_SCENE: return @"scene";
        default: return @"idle";
    }
}

NSArray<BpWallpaperWindow *> *bp_mac_daemon_sync_windows(
    BpDaemonState *state, NSString *target_display, BOOL *out_topology_changed
) {
    if (out_topology_changed) *out_topology_changed = NO;
    NSArray<NSScreen *> *screens = bp_mac_target_screens_by_id(target_display);
    NSMutableSet<NSString *> *wanted = [NSMutableSet setWithCapacity:screens.count];
    NSMutableArray<BpWallpaperWindow *> *active = [NSMutableArray arrayWithCapacity:screens.count];

    for (NSScreen *scr in screens) {
        NSString *did = bp_mac_screen_display_id(scr);
        [wanted addObject:did];
        BpWallpaperWindow *win = state.windowsByDisplay[did];
        if (!win) {
            win = bp_mac_create_desktop_window(scr, did);
            [win orderFrontRegardless];
            state.windowsByDisplay[did] = win;
            if (out_topology_changed) *out_topology_changed = YES;
        } else {
            if (!NSEqualRects(win.frame, scr.frame)) [win setFrame:scr.frame display:YES];
            if (!win.isVisible) [win orderFrontRegardless];
        }
        if ((win.occlusionState & NSWindowOcclusionStateVisible) != 0) win.bpEverVisible = YES;
        [active addObject:win];
    }
    for (NSString *existing in [state.windowsByDisplay.allKeys copy]) {
        if (![wanted containsObject:existing]) {
            BpWallpaperWindow *old = state.windowsByDisplay[existing];
            [state.retiredWindows addObject:old];
            [state.windowsByDisplay removeObjectForKey:existing];
            if (out_topology_changed) *out_topology_changed = YES;
        }
    }
    return active;
}

void bp_mac_daemon_close_retired_windows(BpDaemonState *state) {
    for (BpWallpaperWindow *old in state.retiredWindows) {
        [old orderOut:nil];
        [old close];
    }
    [state.retiredWindows removeAllObjects];
}

void bp_mac_daemon_refresh_pause(BpDaemonState *state) {
    BOOL powerPause = state.pauseBat && (bp_mac_is_on_battery_only() || bp_mac_is_low_power_mode());
    BOOL globalPaused = state.manualPaused || state.systemSleeping || powerPause;
    if (state.metalRenderer) bp_mac_metal_set_global_paused(state.metalRenderer, globalPaused);
    if (state.mediaRenderer) bp_mac_media_set_global_paused(state.mediaRenderer, globalPaused);
    if (globalPaused) return;

    for (NSString *did in state.windowsByDisplay) {
        BpWallpaperWindow *win = state.windowsByDisplay[did];
        BOOL visible = (win.occlusionState & NSWindowOcclusionStateVisible) != 0;
        if (visible) win.bpEverVisible = YES;
        // Only treat occlusion as pause after the window has been composited visible at least once.
        BOOL occluded = win.bpEverVisible && !visible;
        BOOL fs = state.pauseFs && (occluded || bp_mac_screen_has_fullscreen_window(win.screen));
        if (state.metalRenderer) bp_mac_metal_set_display_paused(state.metalRenderer, did, fs);
        if (state.mediaRenderer) bp_mac_media_set_display_paused(state.mediaRenderer, did, fs);
    }
}

BpErr bp_mac_daemon_apply_current(BpDaemonState *state) {
    uint64_t t0 = bp_mac_monotonic_ns();
    NSArray<BpWallpaperWindow *> *windows = bp_mac_daemon_sync_windows(state, state.targetDisplay, NULL);
    if (windows.count == 0) return BP_ERR_NOT_FOUND;

    BpMetalRenderer *oldMetal = state.metalRenderer;
    BpMediaRenderer *oldMedia = state.mediaRenderer;
    BpMetalRenderer *newMetal = nil;
    BpMediaRenderer *newMedia = nil;
    BpMacFxState *newFx = nil;
    BpErr err = BP_OK;
    int32_t newMode = BP_MODE_IDLE;
    if (state.activeFxMsl.length > 0 || state.activeFxParams) {
        newFx = bp_mac_fx_create(&err);
        if (!newFx) return err;
        err = bp_mac_fx_set_source(newFx, state.activeFxMsl);
        if (err != BP_OK) return err;
        if (state.activeFxParams) {
            err = bp_mac_fx_set_params(newFx, state.activeFxParams);
            if (err != BP_OK) return err;
        }
    }

    // Attach replacement layer/view before tearing down the previous renderer to avoid black flashes.
    NSString *low = state.activeTarget.lowercaseString ?: @"";
    if (state.activeMsl.length > 0) {
        newMetal = bp_mac_metal_attach(windows, state.activeMsl, state.activeParams, state.fpsLimit, state.renderScale, &err);
        if (newMetal && newFx) bp_mac_metal_set_fx_state(newMetal, newFx);
        newMode = BP_MODE_SHADER;
    } else if ([low hasPrefix:@"shader:"] || [low hasSuffix:@".wgsl"]) {
        err = BP_ERR_INVALID_ARG;
    } else if ([low hasPrefix:@"http://"] || [low hasPrefix:@"https://"] || [low hasSuffix:@".html"] || [low hasSuffix:@".htm"]) {
        newMedia = bp_mac_media_attach_web(windows, state.activeTarget, state.activeWebProps ?: @"{}", &err);
        newMode = BP_MODE_WEB;
    } else if ([low hasSuffix:@".bp-scene.json"]) {
        newMedia = bp_mac_scene_attach(windows, state.activeTarget, newFx, &err);
        newMode = BP_MODE_SCENE;
    } else if ([low hasSuffix:@".mp4"] || [low hasSuffix:@".mov"] || [low hasSuffix:@".m4v"] || [low hasSuffix:@".webm"]) {
        newMedia = newFx
            ? bp_mac_media_fx_attach_video(windows, state.activeTarget, state.scaleMode, state.volume, state.muted, newFx, &err)
            : bp_mac_media_attach_video(windows, state.activeTarget, state.scaleMode, state.volume, state.muted, &err);
        newMode = BP_MODE_VIDEO;
    } else if ([low hasSuffix:@".png"] || [low hasSuffix:@".jpg"] || [low hasSuffix:@".jpeg"] || [low hasSuffix:@".webp"] || [low hasSuffix:@".bmp"] || [low hasSuffix:@".tiff"]) {
        newMedia = newFx
            ? bp_mac_media_fx_attach_image_file(windows, state.activeTarget, state.scaleMode, newFx, &err)
            : bp_mac_media_attach_image_file(windows, state.activeTarget, state.scaleMode, &err);
        newMode = BP_MODE_IMAGE;
    } else {
        err = BP_ERR_UNSUPPORTED;
    }

    if (err == BP_OK && (newMetal || newMedia)) {
        state.metalRenderer = newMetal;
        state.mediaRenderer = newMedia;
        state.fxState = newFx;
        state.mode = newMode;
        if (oldMetal) bp_mac_metal_teardown(oldMetal);
        if (oldMedia) bp_mac_media_teardown(oldMedia);
        bp_mac_daemon_close_retired_windows(state);
        bp_mac_daemon_refresh_pause(state);
        state.lastSwitchMs = (uint32_t)((bp_mac_monotonic_ns() - t0) / 1000000ULL);
    } else {
        if (newMetal) bp_mac_metal_teardown(newMetal);
        if (newMedia) bp_mac_media_teardown(newMedia);
        if (err == BP_OK) err = BP_ERR_INTERNAL;
    }
    return err;
}

BpErr bp_host_run_daemon(const char *socket_path, int32_t duration_sec) {
    @autoreleasepool {
        NSString *resolvedSock = bp_mac_resolve_socket_path(socket_path);
        int lockFd = -1;
        BpErr lockErr = bp_mac_lock_acquire(resolvedSock, &lockFd);
        if (lockErr != BP_OK) return lockErr;

        bp_mac_setup_app();
        BpDaemonState *state = [[BpDaemonState alloc] init];

        BpErr ipcErr = BP_OK;
        BpIpcServer *server = bp_mac_ipc_server_start(resolvedSock.UTF8String, state, &ipcErr);
        if (!server) {
            bp_mac_lock_release(lockFd);
            return ipcErr;
        }

        NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
        NSNotificationCenter *wnc = [[NSWorkspace sharedWorkspace] notificationCenter];
        NSMutableArray *ncObs = [NSMutableArray array];
        NSMutableArray *wncObs = [NSMutableArray array];
        [ncObs addObject:[nc addObserverForName:NSProcessInfoPowerStateDidChangeNotification object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *n) {
            bp_mac_daemon_refresh_pause(state);
        }]];
        [ncObs addObject:[nc addObserverForName:NSWindowDidChangeOcclusionStateNotification object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *n) {
            bp_mac_daemon_refresh_pause(state);
        }]];
        [ncObs addObject:[nc addObserverForName:NSApplicationDidChangeScreenParametersNotification object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *n) {
            BOOL topoChanged = NO;
            (void)bp_mac_daemon_sync_windows(state, state.targetDisplay, &topoChanged);
            if (topoChanged && state.mode != BP_MODE_IDLE) {
                BpErr applyErr = bp_mac_daemon_apply_current(state);
                if (applyErr == BP_OK) bp_mac_daemon_close_retired_windows(state);
            } else {
                bp_mac_daemon_close_retired_windows(state);
                if (state.metalRenderer) bp_mac_metal_resize(state.metalRenderer, state.renderScale);
            }
            bp_mac_daemon_refresh_pause(state);
        }]];
        [wncObs addObject:[wnc addObserverForName:NSWorkspaceWillSleepNotification object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *n) {
            state.systemSleeping = YES;
            bp_mac_daemon_refresh_pause(state);
        }]];
        [wncObs addObject:[wnc addObserverForName:NSWorkspaceDidWakeNotification object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *n) {
            state.systemSleeping = NO;
            bp_mac_daemon_refresh_pause(state);
        }]];
        [wncObs addObject:[wnc addObserverForName:NSWorkspaceActiveSpaceDidChangeNotification object:nil queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *n) {
            bp_mac_daemon_refresh_pause(state);
        }]];

        NSMutableArray *bag = [NSMutableArray array];
        NSTimer *policyFallback = [NSTimer scheduledTimerWithTimeInterval:1.0 repeats:YES block:^(__unused NSTimer *t) {
            if (state.mode != BP_MODE_IDLE && (state.pauseFs || state.pauseBat)) {
                bp_mac_daemon_refresh_pause(state);
            }
        }];
        [bag addObject:policyFallback];
        bp_mac_install_exit_handlers(duration_sec, bag);

        [NSApp run];

        for (id o in ncObs) [nc removeObserver:o];
        for (id o in wncObs) [wnc removeObserver:o];
        bp_mac_cleanup_exit_handlers(bag);
        bp_mac_ipc_server_stop(server);
        if (state.metalRenderer) { bp_mac_metal_teardown(state.metalRenderer); state.metalRenderer = nil; }
        if (state.mediaRenderer) { bp_mac_media_teardown(state.mediaRenderer); state.mediaRenderer = nil; }
        for (BpWallpaperWindow *w in state.windowsByDisplay.allValues) {
            [w orderOut:nil];
            [w close];
        }
        [state.windowsByDisplay removeAllObjects];
        for (BpWallpaperWindow *w in state.retiredWindows) {
            [w orderOut:nil];
            [w close];
        }
        [state.retiredWindows removeAllObjects];
        bp_mac_lock_release(lockFd);
        return BP_OK;
    }
}
