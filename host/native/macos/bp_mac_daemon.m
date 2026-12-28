#include "bp_mac_internal.h"
#include "bp_mac_util.h"

#include <signal.h>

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
        _renderScale = 1.0f;
        _volume = 50;
        _muted = YES;
        _pauseFs = YES;
        _pauseBat = YES;
        _transitionKind = BP_TRANSITION_DEW;
        _transitionMs = 350;
        _pauseFlywheelMs = 200;
        bp_mac_transition_get_policy(&_transitionKind, &_transitionMs, &_pauseFlywheelMs);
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

void bp_mac_post_stop_event(void) {
    if (NSApp.modalWindow) [NSApp abortModal];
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
        dispatch_source_t ds = dispatch_source_create(DISPATCH_SOURCE_TYPE_SIGNAL,
            (uintptr_t)sigs[i], 0, dispatch_get_main_queue());
        if (!ds) continue;
        dispatch_source_set_event_handler(ds, ^{ bp_mac_post_stop_event(); });
        dispatch_resume(ds);
        [retain_bag addObject:ds];
    }
    if (duration_sec > 0) {
        NSTimer *tm = [NSTimer timerWithTimeInterval:(NSTimeInterval)duration_sec repeats:NO
            block:^(__unused NSTimer *t) { bp_mac_post_stop_event(); }];
        [[NSRunLoop mainRunLoop] addTimer:tm forMode:NSRunLoopCommonModes];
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

BOOL bp_mac_daemon_is_paused(BpDaemonState *state) {
    return state.manualPaused || state.systemSleeping || state.screenSleeping || state.screenLocked
        || (state.pauseBat && (bp_mac_is_on_battery_only() || bp_mac_is_low_power_mode()));
}

void bp_mac_daemon_refresh_pause(BpDaemonState *state) {
    BOOL globalPaused = bp_mac_daemon_is_paused(state);
    if (state.metalRenderer) bp_mac_metal_set_global_paused(state.metalRenderer, globalPaused);
    if (state.mediaRenderer) bp_mac_media_set_global_paused(state.mediaRenderer, globalPaused);
    if (globalPaused) return;

    for (NSString *did in state.windowsByDisplay) {
        BpWallpaperWindow *win = state.windowsByDisplay[did];
        BOOL visible = (win.occlusionState & NSWindowOcclusionStateVisible) != 0;
        if (visible) win.bpEverVisible = YES;
        // Only treat occlusion as pause after the window has been composited visible at least once.
        BOOL occluded = win.bpEverVisible && !visible;
        // Fullscreen is sampled only on power/occlusion/display events, never polled.
        BOOL fs = state.pauseFs && (occluded || bp_mac_screen_has_fullscreen_window(win.screen));
        if (state.metalRenderer) bp_mac_metal_set_display_paused(state.metalRenderer, did, fs);
        if (state.mediaRenderer) bp_mac_media_set_display_paused(state.mediaRenderer, did, fs);
    }
}

BpErr bp_mac_daemon_apply_current(BpDaemonState *state) {
    @autoreleasepool {
    if (bp_mac_target_screens_by_id(state.targetDisplay).count == 0) {
        bp_mac_transition_end();
        return BP_ERR_NOT_FOUND;
    }
    BpMacFxState *newFx = nil;
    BpErr err = BP_OK;
    if (state.activeFxMsl.length > 0 || state.activeFxParams) {
        newFx = bp_mac_fx_create(&err);
        if (!newFx) { bp_mac_transition_end(); return err; }
        err = bp_mac_fx_set_source(newFx, state.activeFxMsl);
        if (err != BP_OK) { bp_mac_transition_end(); return err; }
        if (state.activeFxParams) {
            err = bp_mac_fx_set_params(newFx, state.activeFxParams);
            if (err != BP_OK) { bp_mac_transition_end(); return err; }
        }
        // Release validated-but-Clean FX pipeline so idle static/shader RSS stays lean.
        if (!bp_mac_fx_is_active(newFx)) newFx = nil;
    }
    NSDictionary<NSString *, BpWallpaperWindow *> *prevWindows = [state.windowsByDisplay copy];
    NSArray<BpWallpaperWindow *> *prevRetired = [state.retiredWindows copy];
    NSArray<BpWallpaperWindow *> *windows = bp_mac_daemon_sync_windows(state, state.targetDisplay, NULL);
    if (windows.count == 0) { bp_mac_transition_end(); return BP_ERR_NOT_FOUND; }
    BpMetalRenderer *oldMetal = state.metalRenderer;
    BpMediaRenderer *oldMedia = state.mediaRenderer;
    BpMetalRenderer *newMetal = nil;
    BpMediaRenderer *newMedia = nil;
    int32_t newMode = BP_MODE_IDLE;
    if (oldMetal || oldMedia) bp_mac_transition_begin(state, windows);
    uint64_t t0 = bp_mac_monotonic_ns();
    NSString *low = state.activeTarget.lowercaseString ?: @"";
    BOOL isImg = [low hasSuffix:@".png"] || [low hasSuffix:@".jpg"] || [low hasSuffix:@".jpeg"] ||
        [low hasSuffix:@".webp"] || [low hasSuffix:@".bmp"] || [low hasSuffix:@".tiff"];
    BOOL isVid = [low hasSuffix:@".mp4"] || [low hasSuffix:@".mov"] ||
        [low hasSuffix:@".m4v"] || [low hasSuffix:@".webm"];
    BOOL isWeb = [low hasPrefix:@"http://"] || [low hasPrefix:@"https://"] ||
        [low hasSuffix:@".html"] || [low hasSuffix:@".htm"];
    if (state.activeMsl.length > 0) {
        newMetal = bp_mac_metal_attach(windows, state.activeMsl, state.activeParams,
            state.fpsLimit, state.renderScale, &err);
        if (newMetal && newFx) bp_mac_metal_set_fx_state(newMetal, newFx);
        newMode = BP_MODE_SHADER;
    } else if ([low hasPrefix:@"shader:"] || [low hasSuffix:@".wgsl"]) {
        err = BP_ERR_INVALID_ARG;
    } else if (isWeb) {
        newMedia = bp_mac_media_attach_web(windows, state.activeTarget, state.activeWebProps ?: @"{}", &err);
        newMode = BP_MODE_WEB;
    } else if ([low hasSuffix:@".bp-scene.json"]) {
        newMedia = bp_mac_scene_attach(windows, state.activeTarget, newFx, &err);
        newMode = BP_MODE_SCENE;
    } else if (isVid) {
        newMedia = newFx
            ? bp_mac_media_fx_attach_video(windows, state.activeTarget, state.scaleMode,
                state.volume, state.muted, newFx, &err)
            : bp_mac_media_attach_video(windows, state.activeTarget, state.scaleMode,
                state.volume, state.muted, &err);
        newMode = BP_MODE_VIDEO;
    } else if (isImg) {
        newMedia = newFx
            ? bp_mac_media_fx_attach_image_file(windows, state.activeTarget, state.scaleMode, newFx, &err)
            : bp_mac_media_attach_image_file(windows, state.activeTarget, state.scaleMode, &err);
        newMode = BP_MODE_IMAGE;
    } else {
        err = BP_ERR_UNSUPPORTED;
    }
    if (err == BP_OK && (newMetal || newMedia)) {
        BOOL startPaused = bp_mac_daemon_is_paused(state);
        if (newMetal && startPaused) bp_mac_metal_set_global_paused(newMetal, YES);
        if (newMedia) {
            if (startPaused) bp_mac_media_set_global_paused(newMedia, YES);
            bp_mac_media_set_render_scale(newMedia, state.renderScale);
        }
        state.metalRenderer = newMetal;
        state.mediaRenderer = newMedia;
        state.fxState = newFx;
        state.mode = newMode;
        bp_mac_transition_raise(windows);
        if (oldMetal) bp_mac_metal_teardown(oldMetal);
        if (oldMedia) bp_mac_media_teardown(oldMedia);
        bp_mac_daemon_close_retired_windows(state);
        bp_mac_daemon_refresh_pause(state);
        bp_mac_purge_volatile_memory();
        state.lastSwitchMs = (uint32_t)((bp_mac_monotonic_ns() - t0) / 1000000ULL);
    } else {
        bp_mac_transition_end();
        if (newMetal) bp_mac_metal_teardown(newMetal);
        if (newMedia) bp_mac_media_teardown(newMedia);
        for (NSString *did in state.windowsByDisplay) {
            if (!prevWindows[did]) {
                BpWallpaperWindow *added = state.windowsByDisplay[did];
                [added orderOut:nil];
                [added close];
            }
        }
        [state.windowsByDisplay setDictionary:prevWindows];
        [state.retiredWindows setArray:prevRetired];
        for (BpWallpaperWindow *restored in state.windowsByDisplay.allValues) {
            if (!restored.isVisible) [restored orderFrontRegardless];
        }
        if (err == BP_OK) err = BP_ERR_INTERNAL;
    }
    return err;
    }
}

BpErr bp_host_run_daemon(const char *socket_path, int32_t duration_sec) {
    @autoreleasepool {
        NSString *resolvedSock = bp_mac_resolve_socket_path(socket_path);
        if (!resolvedSock) return BP_ERR_INVALID_ARG;
        int lockFd = -1;
        BpErr lockErr = bp_mac_lock_acquire(resolvedSock, &lockFd);
        if (lockErr != BP_OK) return lockErr;

        bp_mac_setup_app();
        BpDaemonState *state = [[BpDaemonState alloc] init];
        bp_mac_tray_app_ready(state, resolvedSock);
        state.trayEnabled = bp_mac_tray_should_enable() != 0;
        if (bp_host_daemon_set_tray_enabled(state.trayEnabled) != BP_OK) {
            bp_mac_tray_shutdown();
            bp_mac_lock_release(lockFd);
            return BP_ERR_INTERNAL;
        }

        BpErr ipcErr = BP_OK;
        BpIpcServer *server = bp_mac_ipc_server_start(resolvedSock.UTF8String, state, &ipcErr);
        if (!server) {
            bp_mac_tray_shutdown();
            bp_mac_lock_release(lockFd);
            return ipcErr;
        }

        NSMutableArray *policyObservers = bp_mac_install_policy_observers(state);
        NSMutableArray *bag = [NSMutableArray array];
        bp_mac_install_exit_handlers(duration_sec, bag);

        [NSApp run];

        bp_mac_remove_policy_observers(policyObservers);
        bp_mac_cleanup_exit_handlers(bag);
        bp_mac_transition_end();
        bp_mac_tray_shutdown();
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
