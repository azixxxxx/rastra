#include "bp_mac_internal.h"
#include <string.h>

static NSString *bp_mac_transition_name(uint32_t kind) {
    switch (kind) {
        case BP_TRANSITION_DEW: return @"dew";
        case BP_TRANSITION_WIPE: return @"wipe";
        case BP_TRANSITION_BAYER: return @"bayer";
        default: return @"none";
    }
}

NSData *bp_mac_cmd_status(BpDaemonState *state, id reqId) {
    uint64_t upMs = (bp_mac_monotonic_ns() - state.startTimeNs) / 1000000ULL;
    NSMutableArray *mons = [NSMutableArray array];
    int32_t cnt = bp_host_monitor_count();
    for (int32_t i = 0; i < cnt; i++) {
        BpMonitorInfo mi;
        if (bp_host_monitor_info(i, &mi) == BP_OK) {
            [mons addObject:@{
                @"index": @(mi.index), @"width": @(mi.width), @"height": @(mi.height),
                @"name": [NSString stringWithUTF8String:mi.name] ?: @"",
                @"display_id": [NSString stringWithUTF8String:mi.display_id] ?: @"",
            }];
        }
    }
    return bp_mac_json_ok(reqId, @{
        @"abi_version": @(BP_HOST_ABI_VERSION), @"pid": @(getpid()),
        @"start_us": @(bp_mac_proc_start_time_us(getpid())), @"uptime_ms": @(upMs),
        @"mode": @(state.mode), @"renderer": bp_mac_mode_name(state.mode),
        @"target": state.activeTarget ?: @"", @"display": state.targetDisplay ?: @"all",
        @"paused": @((BOOL)(state.manualPaused || state.systemSleeping)),
        @"manual_paused": @(state.manualPaused), @"fps": @(state.fpsLimit),
        @"render_scale": @(state.renderScale), @"monitor_count": @(cnt), @"monitors": mons,
        @"tray": @(state.trayEnabled), @"tray_enabled": @(state.trayEnabled),
        @"transition": bp_mac_transition_name(state.transitionKind),
        @"transition_kind": @(state.transitionKind), @"transition_ms": @(state.transitionMs), @"pause_flywheel_ms": @(state.pauseFlywheelMs),
        @"reduced_motion": @(bp_host_prefers_reduced_motion()),
    });
}

NSData *bp_mac_cmd_metrics(BpDaemonState *state, id reqId) {
    uint64_t frames = 0;
    uint32_t gpuUs = 0;
    bp_mac_metal_metrics(state.metalRenderer, &frames, &gpuUs);
    uint64_t upMs = (bp_mac_monotonic_ns() - state.startTimeNs) / 1000000ULL;
    return bp_mac_json_ok(reqId, @{
        @"uptime_ms": @(upMs), @"frame_count": @(frames), @"gpu_frame_us": @(gpuUs),
        @"active_displays": @(state.windowsByDisplay.count),
        @"paused": @((BOOL)(state.manualPaused || state.systemSleeping)),
        @"rss_bytes": @(bp_mac_current_rss_bytes()), @"last_switch_ms": @(state.lastSwitchMs),
    });
}

static NSData *bp_mac_v3_ok(id reqId, NSDictionary *fields) {
    return bp_mac_json_ok(reqId, fields);
}

static NSData *bp_mac_v3_error(id reqId, BpErr err, NSString *message) {
    return bp_mac_json_err(reqId, err, message);
}

BpErr bp_mac_v3_update_fields(BpDaemonState *state, NSDictionary *req) {
    id tray = req[@"tray"];
    BOOL hasTray = tray && tray != [NSNull null];
    if (hasTray && CFGetTypeID((__bridge CFTypeRef)tray) != CFBooleanGetTypeID()) return BP_ERR_INVALID_ARG;
    id transition = req[@"transition"];
    BOOL hasTransition = transition && transition != [NSNull null];
    uint32_t kind = state.transitionKind;
    if (hasTransition) {
        if (![transition isKindOfClass:[NSString class]]) return BP_ERR_INVALID_ARG;
        NSDictionary *names = @{ @"none": @(BP_TRANSITION_NONE), @"dew": @(BP_TRANSITION_DEW),
            @"wipe": @(BP_TRANSITION_WIPE), @"bayer": @(BP_TRANSITION_BAYER) };
        NSNumber *parsed = names[transition];
        if (!parsed) return BP_ERR_INVALID_ARG;
        kind = parsed.unsignedIntValue;
    }
    NSNumber *duration = req[@"transition_ms"];
    NSNumber *flywheel = req[@"pause_flywheel_ms"];
    if ((duration && (![duration isKindOfClass:[NSNumber class]] || duration.doubleValue < 0.0))
        || (flywheel && (![flywheel isKindOfClass:[NSNumber class]] || flywheel.doubleValue < 0.0))) return BP_ERR_INVALID_ARG;
    if (hasTray) {
        BpErr err = bp_host_daemon_set_tray_enabled([tray boolValue]);
        if (err != BP_OK) return err;
        state.trayEnabled = [tray boolValue];
    }
    if (hasTransition || duration || flywheel) {
        BpErr err = bp_host_daemon_set_transition(kind, duration ? duration.unsignedIntValue : state.transitionMs,
            flywheel ? flywheel.unsignedIntValue : state.pauseFlywheelMs);
        if (err != BP_OK) return err;
        uint32_t actualKind = 0, actualMs = 0, actualFlywheel = 0;
        bp_mac_transition_get_policy(&actualKind, &actualMs, &actualFlywheel);
        state.transitionKind = actualKind;
        state.transitionMs = actualMs;
        state.pauseFlywheelMs = actualFlywheel;
    }
    return BP_OK;
}

NSData *bp_mac_daemon_v3_handle(BpDaemonState *state, NSDictionary *req, id reqId, BOOL *handled) {
    if (handled) *handled = YES;
    NSString *cmd = req[@"cmd"];
    if ([cmd isEqualToString:@"tray"]) {
        id enabled = req[@"enabled"] ?: req[@"tray"];
        if (!enabled || CFGetTypeID((__bridge CFTypeRef)enabled) != CFBooleanGetTypeID()) {
            return bp_mac_v3_error(reqId, BP_ERR_INVALID_ARG, @"tray requires boolean enabled");
        }
        BpErr err = bp_host_daemon_set_tray_enabled([enabled boolValue]);
        if (err == BP_OK) state.trayEnabled = [enabled boolValue];
        return err == BP_OK ? bp_mac_v3_ok(reqId, @{ @"tray_enabled": @(state.trayEnabled) })
                            : bp_mac_v3_error(reqId, err, @"tray update failed");
    }
    if ([cmd isEqualToString:@"transition"]) {
        BpErr err = bp_mac_v3_update_fields(state, req);
        if (err != BP_OK) return bp_mac_v3_error(reqId, err, @"invalid transition fields");
        return bp_mac_v3_ok(reqId, @{ @"transition": bp_mac_transition_name(state.transitionKind),
            @"transition_ms": @(state.transitionMs), @"pause_flywheel_ms": @(state.pauseFlywheelMs) });
    }
    if ([cmd isEqualToString:@"shader"]) {
        NSString *source = [req[@"msl"] isKindOfClass:[NSString class]] ? req[@"msl"] : nil;
        if (!source.length || !state.metalRenderer || state.mode != BP_MODE_SHADER) {
            return bp_mac_v3_error(reqId, BP_ERR_INVALID_ARG, @"shader requires an active Metal renderer and msl");
        }
        uint64_t start = bp_mac_monotonic_ns();
        BpErr err = bp_mac_metal_swap_shader(state.metalRenderer, source);
        if (err != BP_OK) return bp_mac_v3_error(reqId, err, @"shader swap failed; previous pipeline retained");
        state.activeMsl = source;
        return bp_mac_v3_ok(reqId, @{ @"swap_us": @((bp_mac_monotonic_ns() - start) / 1000ULL) });
    }
    if (handled) *handled = NO;
    return nil;
}
