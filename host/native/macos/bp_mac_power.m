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
    NSMutableArray *observers = [NSMutableArray arrayWithCapacity:7];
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
            BOOL topologyChanged = NO;
            (void)bp_mac_daemon_sync_windows(state, state.targetDisplay, &topologyChanged);
            if (topologyChanged && state.mode != BP_MODE_IDLE) {
                BpErr error = bp_mac_daemon_apply_current(state);
                if (error != BP_OK) {
                    fprintf(stderr, "rastra: display reload failed: %s\n", bp_mac_err_code_str(error));
                }
                bp_mac_daemon_close_retired_windows(state);
            } else {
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
    for (id observer in observers) { [nc removeObserver:observer]; [workspace removeObserver:observer]; }
    [observers removeAllObjects];
    if (g_power_source) {
        CFRunLoopRemoveSource(CFRunLoopGetMain(), g_power_source, kCFRunLoopDefaultMode);
        CFRelease(g_power_source);
        g_power_source = NULL;
    }
}
