#include "bp_mac_internal.h"
#include "bp_mac_daemon_validate.h"
#include <string.h>
#include <unistd.h>
static NSData *bp_mac_decode_u8_array(id obj, BOOL *out_valid) {
    if (out_valid) *out_valid = YES;
    if (!obj || obj == [NSNull null]) return nil;
    if (![obj isKindOfClass:[NSArray class]]) {
        if (out_valid) *out_valid = NO;
        return nil;
    }
    NSArray *arr = (NSArray *)obj;
    if (arr.count > BP_HOST_MAX_PARAMS_BYTES) {
        if (out_valid) *out_valid = NO;
        return nil;
    }
    NSMutableData *out = [NSMutableData dataWithLength:arr.count];
    uint8_t *dst = (uint8_t *)out.mutableBytes;
    for (NSUInteger i = 0; i < arr.count; i++) {
        id el = arr[i];
        if (![el isKindOfClass:[NSNumber class]]) {
            if (out_valid) *out_valid = NO;
            return nil;
        }
        double numeric = 0.0;
        if (!bp_mac_json_number(el, &numeric) || floor(numeric) != numeric || numeric < 0 || numeric > 255) {
            if (out_valid) *out_valid = NO;
            return nil;
        }
        dst[i] = (uint8_t)numeric;
    }
    return out;
}
static BpErr bp_mac_parse_fx_request(NSDictionary *req, NSData *base, NSString **out_source, NSData **out_params) {
    if (out_source) *out_source = nil;
    if (out_params) *out_params = nil;
    NSString *source = [req[@"fx_msl"] isKindOfClass:[NSString class]] ? req[@"fx_msl"] : nil;
    NSData *packed = nil;
    if (req[@"packed_fx"] && req[@"packed_fx"] != [NSNull null]) {
        BOOL ok = YES;
        NSData *dec = bp_mac_decode_u8_array(req[@"packed_fx"], &ok);
        if (!ok || (dec.length != 0 && dec.length != 64 && dec.length != 256)) return BP_ERR_INVALID_ARG;
        if (dec.length == 64 || dec.length == 256) packed = dec;
    }
    id fx = req[@"fx"];
    if (fx && fx != [NSNull null] && ![fx isKindOfClass:[NSDictionary class]]) return BP_ERR_INVALID_ARG;
    if (!packed && [fx isKindOfClass:[NSDictionary class]]) {
        BpErr perr = bp_mac_parse_fx_json_dict((NSDictionary *)fx, base, &packed);
        if (perr != BP_OK) return perr;
    }
    if (out_source) *out_source = source;
    if (out_params) *out_params = packed;
    return BP_OK;
}
static BpErr bp_mac_update_fx(BpDaemonState *state, NSString *source, NSData *params) {
    if (!source && !params) return BP_OK;
    if (params && params.length != 64u && params.length != 256u) return BP_ERR_INVALID_ARG;
    BOOL hadFx = state.fxState != nil;
    NSString *prevSource = state.activeFxMsl; NSData *prevParams = state.activeFxParams;
    BpMacFxState *fx = state.fxState; BpErr err = BP_OK;
    if (!fx && !(fx = bp_mac_fx_create(&err))) return err;
    if ((source || !state.fxState) && (err = bp_mac_fx_set_source(fx, source ?: state.activeFxMsl)) != BP_OK) return err;
    if (params && (err = bp_mac_fx_set_params(fx, params)) != BP_OK) return err;
    BOOL fxActive = bp_mac_fx_is_active(fx);
    // Keep lean media renderer intact when FX was never attached and stays inactive.
    if (!hadFx && !fxActive) {
        if (source) state.activeFxMsl = source;
        if (params) state.activeFxParams = params;
        return BP_OK;
    }
    if (state.metalRenderer) bp_mac_metal_set_fx_state(state.metalRenderer, fx);
    if (state.mediaRenderer && state.mode == BP_MODE_SCENE) bp_mac_scene_set_fx(state.mediaRenderer, fx);
    if (!hadFx && fxActive && state.mediaRenderer && (state.mode == BP_MODE_VIDEO || state.mode == BP_MODE_IMAGE)) {
        state.fxState = fx; if (source) state.activeFxMsl = source; if (params) state.activeFxParams = params;
        BpErr applyErr = bp_mac_daemon_apply_current(state);
        if (applyErr != BP_OK) { state.fxState = nil; state.activeFxMsl = prevSource; state.activeFxParams = prevParams; }
        return applyErr;
    }
    if (state.mediaRenderer) {
        if (state.mode == BP_MODE_SCENE) bp_mac_scene_set_fx(state.mediaRenderer, fx);
        else bp_mac_media_set_fx(state.mediaRenderer, fx);
    }
    state.fxState = fx; if (source) state.activeFxMsl = source; if (params) state.activeFxParams = params;
    return BP_OK;
}
static int32_t bp_mac_parse_scale_mode(NSString *s) {
    NSString *low = [s.lowercaseString stringByTrimmingCharactersInSet:[NSCharacterSet whitespaceCharacterSet]];
    if ([low isEqualToString:@"fit"]) return BP_SCALE_FIT;
    if ([low isEqualToString:@"stretch"]) return BP_SCALE_STRETCH;
    return BP_SCALE_FILL;
}
static NSString *bp_mac_validated_web_props(NSString *props) {
    if ([props lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > 65536u) return nil;
    NSData *pd = [props dataUsingEncoding:NSUTF8StringEncoding];
    id parsed = pd ? [NSJSONSerialization JSONObjectWithData:pd options:0 error:NULL] : nil;
    return [parsed isKindOfClass:[NSDictionary class]] ? props : nil;
}
static NSData *bp_mac_cmd_apply(BpDaemonState *state, NSDictionary *req, id reqId) {
    if (!bp_mac_request_ranges_valid(req)) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"invalid numeric or boolean field");
    BOOL previousTray = bp_mac_tray_should_enable() != 0;
    uint32_t previousKind = 0, previousMs = 0, previousFlywheel = 0;
    bp_mac_transition_get_policy(&previousKind, &previousMs, &previousFlywheel);
    NSString *target = [req[@"target"] isKindOfClass:[NSString class]] ? req[@"target"] : @"";
    id requestedMode = req[@"mode"];
    if (requestedMode) {
        if ([requestedMode isKindOfClass:[NSString class]]) {
            NSArray *names = @[ @"idle", @"shader", @"video", @"web", @"image", @"scene" ];
            if (![names containsObject:requestedMode]) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"invalid mode");
        } else if (!bp_mac_json_i32(requestedMode, BP_MODE_IDLE, BP_MODE_SCENE, NULL)) {
            return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"invalid mode");
        }
    }
    BOOL sceneRequested = ([requestedMode isKindOfClass:[NSString class]] && [requestedMode isEqualToString:@"scene"])
        || ([requestedMode isKindOfClass:[NSNumber class]] && [requestedMode intValue] == BP_MODE_SCENE);
    if (sceneRequested && ![target.lowercaseString hasSuffix:@".bp-scene.json"]) {
        return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"scene mode requires a .bp-scene.json target");
    }
    NSString *msl = [req[@"msl"] isKindOfClass:[NSString class]] ? req[@"msl"] : nil;
    if (target.length == 0 && msl.length == 0) {
        return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"apply requires target or msl");
    }
    if (req[@"display"] && req[@"display"] != [NSNull null]) {
        if (![req[@"display"] isKindOfClass:[NSString class]] || [(NSString *)req[@"display"] length] == 0) {
            return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"display must be a non-empty string");
        }
    }
    id packedObj = req[@"packed_params"];
    BOOL fromPackedField = (packedObj != nil && packedObj != [NSNull null]);
    if (!fromPackedField) packedObj = req[@"params"];
    BOOL paramsOk = YES;
    NSData *paramsData = nil;
    if (packedObj && packedObj != [NSNull null] &&
        ![packedObj isKindOfClass:[NSDictionary class]] &&
        (fromPackedField || ![packedObj isKindOfClass:[NSString class]])) {
        paramsData = bp_mac_decode_u8_array(packedObj, &paramsOk);
        if (!paramsOk) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"packed_params must be an array of bytes (0..255)");
    }
    NSString *fxSource = nil;
    NSData *fxParams = nil;
    BpErr fxErr = bp_mac_parse_fx_request(req, nil, &fxSource, &fxParams);
    if (fxErr != BP_OK) return bp_mac_json_err(reqId, fxErr, @"invalid fx_msl, packed_fx, or fx object");
    if (fxSource && fxSource.length == 0) fxSource = nil;
    id props = req[@"props"];
    if (!props || props == [NSNull null]) props = req[@"params"];
    NSString *validatedProps = nil;
    if ([props isKindOfClass:[NSString class]]) {
        validatedProps = bp_mac_validated_web_props(props);
        if (!validatedProps) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"web props must be a JSON object");
    }
    BpErr fieldsErr = bp_mac_v3_update_fields(state, req);
    if (fieldsErr != BP_OK) return bp_mac_json_err(reqId, fieldsErr, @"invalid tray or transition fields");
    NSString *prevTarget = state.activeTarget;
    NSString *prevMsl = state.activeMsl;
    NSData *prevParams = state.activeParams;
    NSDictionary *prevParamsMap = state.activeParamsMap;
    NSString *prevFxMsl = state.activeFxMsl;
    NSData *prevFxParams = state.activeFxParams;
    NSString *prevDisplay = state.targetDisplay;
    NSString *prevWebProps = state.activeWebProps;
    int32_t prevScale = state.scaleMode;
    int32_t prevFps = state.fpsLimit;
    float prevRenderScale = state.renderScale;
    int32_t prevVolume = state.volume;
    BOOL prevMuted = state.muted;
    BOOL prevPauseFs = state.pauseFs;
    BOOL prevPauseBat = state.pauseBat;
    state.activeTarget = target;
    state.activeMsl = msl;
    state.activeParams = paramsData;
    state.activeFxMsl = fxSource;
    state.activeFxParams = fxParams;
    state.targetDisplay = [req[@"display"] isKindOfClass:[NSString class]] ? req[@"display"] : @"all";
    if ([req[@"scale"] isKindOfClass:[NSString class]]) state.scaleMode = bp_mac_parse_scale_mode(req[@"scale"]);
    if ([req[@"fps"] isKindOfClass:[NSNumber class]]) {
        int32_t fps = [req[@"fps"] intValue];
        state.fpsLimit = fps < 15 ? 15 : (fps > 120 ? 120 : fps);
    }
    if ([req[@"render_scale"] isKindOfClass:[NSNumber class]]) state.renderScale = [req[@"render_scale"] floatValue];
    if ([req[@"volume"] isKindOfClass:[NSNumber class]]) state.volume = [req[@"volume"] intValue];
    if ([req[@"muted"] isKindOfClass:[NSNumber class]]) state.muted = [req[@"muted"] boolValue];
    if ([req[@"pause_fs"] isKindOfClass:[NSNumber class]]) state.pauseFs = [req[@"pause_fs"] boolValue];
    if ([req[@"pause_bat"] isKindOfClass:[NSNumber class]]) state.pauseBat = [req[@"pause_bat"] boolValue];
    if (validatedProps) {
        state.activeWebProps = validatedProps;
        state.activeParamsMap = nil;
    } else if ([props isKindOfClass:[NSDictionary class]]) {
        NSData *pd = [NSJSONSerialization dataWithJSONObject:props options:0 error:NULL];
        state.activeWebProps = pd ? [[NSString alloc] initWithData:pd encoding:NSUTF8StringEncoding] : @"{}";
        state.activeParamsMap = props;
    } else {
        state.activeWebProps = @"{}";
        state.activeParamsMap = nil;
    }
    BpErr err = bp_mac_daemon_apply_current(state);
    if (err != BP_OK) {
        bp_mac_v3_restore_fields(state, previousTray, previousKind, previousMs, previousFlywheel);
        state.activeTarget = prevTarget;
        state.activeMsl = prevMsl;
        state.activeParams = prevParams;
        state.activeParamsMap = prevParamsMap;
        state.activeFxMsl = prevFxMsl;
        state.activeFxParams = prevFxParams;
        state.targetDisplay = prevDisplay;
        state.activeWebProps = prevWebProps;
        state.scaleMode = prevScale;
        state.fpsLimit = prevFps;
        state.renderScale = prevRenderScale;
        state.volume = prevVolume;
        state.muted = prevMuted;
        state.pauseFs = prevPauseFs;
        state.pauseBat = prevPauseBat;
        NSString *msg = (err == BP_ERR_INVALID_ARG && msl.length == 0)
            ? @"shader target requires precompiled msl"
            : [NSString stringWithUTF8String:bp_mac_err_code_str(err)];
        return bp_mac_json_err(reqId, err, msg);
    }
    return bp_mac_json_ok(reqId, @{
        @"renderer": bp_mac_mode_name(state.mode),
        @"displays": @(state.windowsByDisplay.count),
        @"switch_ms": @(state.lastSwitchMs),
    });
}
static NSData *bp_mac_cmd_set_params(BpDaemonState *state, NSDictionary *req, id reqId) {
    if (!bp_mac_request_ranges_valid(req)) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"invalid numeric or boolean field");
    NSData *packed = nil;
    if (req[@"packed_params"] && req[@"packed_params"] != [NSNull null]) {
        BOOL ok = YES;
        packed = bp_mac_decode_u8_array(req[@"packed_params"], &ok);
        if (!ok) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"packed_params must be an array of bytes (0..255)");
    }
    NSString *fxSource = nil;
    NSData *fxParams = nil;
    BpErr fxErr = bp_mac_parse_fx_request(req, state.activeFxParams, &fxSource, &fxParams);
    if (fxErr != BP_OK) return bp_mac_json_err(reqId, fxErr, @"invalid fx_msl, packed_fx, or fx object");
    if (fxSource && fxSource.length == 0) fxSource = nil;
    NSString *validatedProps = nil;
    if ([req[@"params"] isKindOfClass:[NSString class]]) {
        validatedProps = bp_mac_validated_web_props(req[@"params"]);
        if (!validatedProps) return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"web props must be a JSON object");
    }
    BOOL previousTray = bp_mac_tray_should_enable() != 0;
    uint32_t previousKind = 0, previousMs = 0, previousFlywheel = 0;
    bp_mac_transition_get_policy(&previousKind, &previousMs, &previousFlywheel);
    BpErr fieldsErr = bp_mac_v3_update_fields(state, req);
    if (fieldsErr != BP_OK) return bp_mac_json_err(reqId, fieldsErr, @"invalid tray or transition fields");
    fxErr = bp_mac_update_fx(state, fxSource, fxParams);
    if (fxErr != BP_OK) {
        bp_mac_v3_restore_fields(state, previousTray, previousKind, previousMs, previousFlywheel);
        return bp_mac_json_err(reqId, fxErr, @"FX update failed; previous state retained");
    }
    NSUInteger packedLen = fxParams ? fxParams.length : 0;
    if (packed.length > 0) {
        state.activeParams = packed;
        packedLen = packed.length;
        if (state.metalRenderer) bp_mac_metal_update_params(state.metalRenderer, packed);
    }
    if (validatedProps) {
        state.activeWebProps = validatedProps;
        if (state.mediaRenderer && state.mode == BP_MODE_WEB) bp_mac_media_set_web_props(state.mediaRenderer, validatedProps);
    }
    if ([req[@"params"] isKindOfClass:[NSDictionary class]]) {
        state.activeParamsMap = req[@"params"];
        if (state.mediaRenderer && state.mode == BP_MODE_WEB) {
            NSData *pd = [NSJSONSerialization dataWithJSONObject:req[@"params"] options:0 error:NULL];
            NSString *js = pd ? [[NSString alloc] initWithData:pd encoding:NSUTF8StringEncoding] : @"{}";
            state.activeWebProps = js;
            bp_mac_media_set_web_props(state.mediaRenderer, js);
        }
    }
    if ([req[@"fps"] isKindOfClass:[NSNumber class]]) {
        int32_t fps = [req[@"fps"] intValue];
        state.fpsLimit = fps < 15 ? 15 : (fps > 120 ? 120 : fps);
        if (state.metalRenderer) bp_mac_metal_set_fps(state.metalRenderer, state.fpsLimit);
    }
    if ([req[@"render_scale"] isKindOfClass:[NSNumber class]]) {
        state.renderScale = [req[@"render_scale"] floatValue];
        if (state.metalRenderer) bp_mac_metal_resize(state.metalRenderer, state.renderScale);
        if (state.mediaRenderer) bp_mac_media_set_render_scale(state.mediaRenderer, state.renderScale);
    }
    if ([req[@"volume"] isKindOfClass:[NSNumber class]] || [req[@"muted"] isKindOfClass:[NSNumber class]]) {
        if ([req[@"volume"] isKindOfClass:[NSNumber class]]) state.volume = [req[@"volume"] intValue];
        if ([req[@"muted"] isKindOfClass:[NSNumber class]]) state.muted = [req[@"muted"] boolValue];
        if (state.mediaRenderer) bp_mac_media_set_audio(state.mediaRenderer, state.volume, state.muted);
    }
    if ([req[@"pause_fs"] isKindOfClass:[NSNumber class]]) state.pauseFs = [req[@"pause_fs"] boolValue];
    if ([req[@"pause_bat"] isKindOfClass:[NSNumber class]]) state.pauseBat = [req[@"pause_bat"] boolValue];
    bp_mac_daemon_refresh_pause(state);
    return bp_mac_json_ok(reqId, @{ @"updated": @YES, @"packed_bytes": @(packedLen) });
}
NSData *bp_mac_daemon_handle_request(BpDaemonState *state, NSData *line_data) {
    if (!state || !line_data || line_data.length == 0) {
        return bp_mac_json_err(@0, BP_ERR_INVALID_ARG, @"empty request");
    }
    id obj = [NSJSONSerialization JSONObjectWithData:line_data options:0 error:NULL];
    if (![obj isKindOfClass:[NSDictionary class]]) {
        return bp_mac_json_err(@0, BP_ERR_INVALID_ARG, @"malformed JSON request");
    }
    NSDictionary *req = (NSDictionary *)obj;
    id reqId = req[@"id"] ?: @0;
    NSNumber *ver = [req[@"v"] isKindOfClass:[NSNumber class]] ? req[@"v"] : nil;
    if (!ver || CFGetTypeID((__bridge CFTypeRef)ver) == CFBooleanGetTypeID() || [ver doubleValue] != 1.0) {
        return bp_mac_json_err(reqId, BP_ERR_UNSUPPORTED, @"unsupported protocol version (expected v=1)");
    }
    NSString *cmd = [req[@"cmd"] isKindOfClass:[NSString class]] ? req[@"cmd"] : @"";
    BOOL handled = NO;
    NSData *v3 = bp_mac_daemon_v3_handle(state, req, reqId, &handled);
    if (handled) return v3;
    if ([cmd isEqualToString:@"status"]) return bp_mac_cmd_status(state, reqId);
    if ([cmd isEqualToString:@"metrics"]) return bp_mac_cmd_metrics(state, reqId);
    if ([cmd isEqualToString:@"apply"]) return bp_mac_cmd_apply(state, req, reqId);
    if ([cmd isEqualToString:@"set_params"] || [cmd isEqualToString:@"update_params"]) return bp_mac_cmd_set_params(state, req, reqId);
    if ([cmd isEqualToString:@"pause"]) {
        id requestedPause = req[@"paused"];
        BOOL paused = YES;
        if (requestedPause && !bp_mac_json_bool(requestedPause, &paused)) {
            return bp_mac_json_err(reqId, BP_ERR_INVALID_ARG, @"paused must be a boolean");
        }
        state.manualPaused = paused;
        bp_mac_daemon_refresh_pause(state);
        return bp_mac_json_ok(reqId, @{ @"paused": @(state.manualPaused) });
    }
    if ([cmd isEqualToString:@"reload_displays"]) {
        if (state.mode != BP_MODE_IDLE) {
            BpErr err = bp_mac_daemon_apply_current(state);
            if (err != BP_OK) return bp_mac_json_err(reqId, err, @"failed to reload displays");
        } else {
            (void)bp_mac_daemon_sync_windows(state, state.targetDisplay, NULL);
            bp_mac_daemon_close_retired_windows(state);
        }
        return bp_mac_json_ok(reqId, @{ @"displays": @(state.windowsByDisplay.count) });
    }
    if ([cmd isEqualToString:@"stop"]) {
        state.stopping = YES;
        dispatch_async(dispatch_get_main_queue(), ^{ bp_mac_post_stop_event(); });
        return bp_mac_json_ok(reqId, @{ @"stopping": @YES });
    }
    return bp_mac_json_err(reqId, BP_ERR_UNSUPPORTED, @"unknown IPC command");
}
