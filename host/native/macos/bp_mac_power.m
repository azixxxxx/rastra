#include "bp_mac_internal.h"
#include <IOKit/ps/IOPowerSources.h>
#include <stdio.h>

static CFRunLoopSourceRef g_power_source;
static void bp_mac_power_changed(void *context) {
    @autoreleasepool {
        bp_mac_daemon_refresh_pause((__bridge BpDaemonState *)context);
    }
}

NSMutableArray *bp_mac_install_policy_observers(BpDaemonState *state) {
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    NSNotificationCenter *workspace = [[NSWorkspace sharedWorkspace] notificationCenter];
    NSDistributedNotificationCenter *dist = [NSDistributedNotificationCenter defaultCenter];
    NSMutableArray *observers = [NSMutableArray arrayWithCapacity:11];
    if (!g_power_source) {
        g_power_source = IOPSNotificationCreateRunLoopSource(bp_mac_power_changed, (__bridge void *)state);
        if (g_power_source) CFRunLoopAddSource(CFRunLoopGetMain(), g_power_source, kCFRunLoopDefaultMode);
        else fprintf(stderr, "rastra: IOPS power notification setup failed\n");
    }
    [observers addObject:[nc addObserverForName:NSProcessInfoPowerStateDidChangeNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) { bp_mac_daemon_refresh_pause(state); }]];
    [observers addObject:[nc addObserverForName:NSWindowDidChangeOcclusionStateNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) { bp_mac_daemon_refresh_pause(state); }]];
    [observers addObject:[nc addObserverForName:NSApplicationDidChangeScreenParametersNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            NSArray<NSScreen *> *screens = bp_mac_target_screens_by_id(state.targetDisplay);
            if (screens.count == 0) {
                bp_mac_transition_end();
                if (state.metalRenderer) {
                    bp_mac_metal_set_global_paused(state.metalRenderer, YES);
                    bp_mac_metal_teardown(state.metalRenderer);
                    state.metalRenderer = nil;
                }
                if (state.mediaRenderer) {
                    bp_mac_media_set_global_paused(state.mediaRenderer, YES);
                    bp_mac_media_teardown(state.mediaRenderer);
                    state.mediaRenderer = nil;
                }
                (void)bp_mac_daemon_sync_windows(state, state.targetDisplay, NULL);
                bp_mac_daemon_close_retired_windows(state);
                return;
            }
            NSMutableSet<NSString *> *wanted = [NSMutableSet setWithCapacity:screens.count];
            for (NSScreen *scr in screens) [wanted addObject:bp_mac_screen_display_id(scr)];
            NSSet<NSString *> *current = [NSSet setWithArray:state.windowsByDisplay.allKeys];
            BOOL topologyChanged = ![wanted isEqualToSet:current];
            BOOL needsRestore = (state.mode != BP_MODE_IDLE && !state.metalRenderer && !state.mediaRenderer);
            if ((topologyChanged || needsRestore) && state.mode != BP_MODE_IDLE) {
                BpErr error = bp_mac_daemon_apply_current(state);
                if (error != BP_OK) {
                    fprintf(stderr, "rastra: display reload failed: %s\n", bp_mac_err_code_str(error));
                }
            } else {
                (void)bp_mac_daemon_sync_windows(state, state.targetDisplay, NULL);
                bp_mac_daemon_close_retired_windows(state);
                if (state.metalRenderer) bp_mac_metal_resize(state.metalRenderer, state.renderScale);
                if (state.mediaRenderer) bp_mac_media_set_render_scale(state.mediaRenderer, state.renderScale);
            }
            bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[workspace addObserverForName:NSWorkspaceWillSleepNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            state.systemSleeping = YES; bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[workspace addObserverForName:NSWorkspaceDidWakeNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            state.systemSleeping = NO;
            state.screenSleeping = NO;
            for (BpWallpaperWindow *win in state.windowsByDisplay.allValues) win.bpEverVisible = NO;
            bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[workspace addObserverForName:NSWorkspaceScreensDidSleepNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            state.screenSleeping = YES; bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[workspace addObserverForName:NSWorkspaceScreensDidWakeNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            state.screenSleeping = NO;
            for (BpWallpaperWindow *win in state.windowsByDisplay.allValues) win.bpEverVisible = NO;
            bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[dist addObserverForName:@"com.apple.screenIsLocked" object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            state.screenLocked = YES; bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[dist addObserverForName:@"com.apple.screenIsUnlocked" object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) {
            state.screenLocked = NO;
            for (BpWallpaperWindow *win in state.windowsByDisplay.allValues) win.bpEverVisible = NO;
            bp_mac_daemon_refresh_pause(state);
        }]];
    [observers addObject:[workspace addObserverForName:NSWorkspaceActiveSpaceDidChangeNotification object:nil
        queue:[NSOperationQueue mainQueue] usingBlock:^(__unused NSNotification *note) { bp_mac_daemon_refresh_pause(state); }]];
    return observers;
}

void bp_mac_remove_policy_observers(NSMutableArray *observers) {
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    NSNotificationCenter *workspace = [[NSWorkspace sharedWorkspace] notificationCenter];
    NSDistributedNotificationCenter *dist = [NSDistributedNotificationCenter defaultCenter];
    for (id observer in observers) {
        [nc removeObserver:observer];
        [workspace removeObserver:observer];
        [dist removeObserver:observer];
    }
    [observers removeAllObjects];
    if (g_power_source) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), g_power_source, kCFRunLoopDefaultMode);
        CFRelease(g_power_source);
        g_power_source = NULL;
    }
}
