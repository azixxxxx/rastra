#include "bp_win_internal.h"
#include "bp_win_json_util.c"

static bool bp_json_web_target(const char *target) {
    size_t n = strlen(target);
    return (n >= 5 && !_stricmp(target + n - 5, ".html")) ||
        (n >= 4 && !_stricmp(target + n - 4, ".htm")) ||
        !_strnicmp(target, "https://", 8) || !_strnicmp(target, "http://", 7);
}

static BpErr bp_json_response(BpErr err, uint64_t id, const char *data, uint8_t *out, size_t cap, size_t *len) {
    int n;
    if (err == BP_OK) n = snprintf((char *)out, cap,
        "{\"v\":1,\"id\":%llu,\"ok\":true,\"data\":%s}\n", (unsigned long long)id, data);
    else n = snprintf((char *)out, cap,
        "{\"v\":1,\"id\":%llu,\"ok\":false,\"error\":{\"code\":\"%s\",\"msg\":\"%s\"}}\n",
        (unsigned long long)id, bp_win_err_code(err), err == BP_ERR_UNSUPPORTED ? "unsupported on this host" : "request failed");
    if (n < 0 || (size_t)n >= cap) return BP_ERR_INVALID_ARG;
    *len = (size_t)n;
    return BP_OK;
}

static BpErr bp_json_fx_fields(const char *json, const uint8_t *base, size_t base_len,
    char **src, size_t *src_len, uint8_t **params, size_t *params_len, bool *has) {
    *src = NULL; *src_len = 0; *params = NULL; *params_len = 0; *has = false;
    char *source = malloc(BP_IPC_MAX_FRAME_BYTES);
    if (!source) return BP_ERR_INTERNAL;
    bool source_found = bp_json_string(json, "fx_hlsl", source, BP_IPC_MAX_FRAME_BYTES) && source[0] != '\0';
    size_t plen = 0, olen = 0; bool pf = false, pi = false, of = false, oi = false;
    uint8_t *packed = bp_json_bytes_key(json, "packed_fx", &plen, &pf, &pi);
    if (pf && plen == 0) { free(packed); packed = NULL; pf = false; }
    uint8_t *object = bp_json_fx(json, base, base_len, &olen, &of, &oi);
    if (pi || oi || (pf && plen != 64u)) { free(source); free(packed); free(object); return BP_ERR_INVALID_ARG; }
    uint8_t *chosen = pf ? packed : (of ? object : NULL);
    size_t clen = pf ? plen : (of ? olen : 0u);
    if (pf) free(object); else free(packed);
    if (!source_found && !chosen) { free(source); return BP_OK; }
    if (source_found) { *src = source; *src_len = strlen(source); } else { free(source); }
    *params = chosen; *params_len = clen; *has = true;
    return BP_OK;
}

static BpErr bp_json_policy(BpWinDaemon *daemon, const char *json) {
    bool tray = daemon->tray_enabled;
    const char *tray_raw = bp_json_value(json, "tray");
    if (tray_raw && !bp_json_bool(json, "tray", &tray)) return BP_ERR_INVALID_ARG;
    if (tray != daemon->tray_enabled) {
        BpErr err = bp_win_tray_set(daemon, tray);
        if (err != BP_OK) return err;
        daemon->tray_enabled = tray;
    }
    const char *raw = bp_json_value(json, "transition");
    uint32_t kind = daemon->transition.kind;
    if (raw) {
        char name[16] = "";
        if (!bp_json_string(json, "transition", name, sizeof(name))) return BP_ERR_INVALID_ARG;
        if (!strcmp(name, "none")) kind = BP_TRANSITION_NONE;
        else if (!strcmp(name, "dew")) kind = BP_TRANSITION_DEW;
        else if (!strcmp(name, "wipe")) kind = BP_TRANSITION_WIPE;
        else if (!strcmp(name, "bayer")) kind = BP_TRANSITION_BAYER;
        else return BP_ERR_INVALID_ARG;
    }
    const char *duration_raw = bp_json_value(json, "transition_ms");
    int64_t duration = duration_raw ? bp_json_int(json, "transition_ms", -1) : daemon->transition.duration_ms;
    const char *flywheel_raw = bp_json_value(json, "pause_flywheel_ms");
    int64_t flywheel = flywheel_raw ? bp_json_int(json, "pause_flywheel_ms", -1) : daemon->transition.flywheel_ms;
    while (duration_raw && isspace((unsigned char)*duration_raw)) duration_raw++;
    while (flywheel_raw && isspace((unsigned char)*flywheel_raw)) flywheel_raw++;
    if (duration_raw && strspn(duration_raw, "0123456789") != strcspn(duration_raw, ",}")) return BP_ERR_INVALID_ARG;
    if (flywheel_raw && strspn(flywheel_raw, "0123456789") != strcspn(flywheel_raw, ",}")) return BP_ERR_INVALID_ARG;
    if (duration < 0 || flywheel < 0) return BP_ERR_INVALID_ARG;
    BpErr err = bp_host_daemon_set_transition(kind, (uint32_t)(duration > 350 ? 350 : duration),
        (uint32_t)(flywheel > 200 ? 200 : flywheel));
    if (err != BP_OK) return err;
    bp_win_transition_defaults(daemon);
    return BP_OK;
}

static const char *bp_json_transition_name(uint32_t kind) {
    return kind == BP_TRANSITION_DEW ? "dew" : kind == BP_TRANSITION_WIPE ? "wipe" :
        kind == BP_TRANSITION_BAYER ? "bayer" : "none";
}

BpErr bp_win_daemon_handle_request(BpWinDaemon *daemon, const uint8_t *line, size_t line_len,
    uint8_t *response, size_t response_cap, size_t *response_len) {
    if (!daemon || !line || !line_len || line_len > BP_IPC_MAX_FRAME_BYTES || !response || !response_len)
        return BP_ERR_INVALID_ARG;
    char *json = (char *)malloc(line_len + 1u);
    if (!json) return BP_ERR_INTERNAL;
    memcpy(json, line, line_len); json[line_len] = '\0';
    uint64_t id = (uint64_t)bp_json_int(json, "id", 1);
    int64_t version = bp_json_int(json, "v", 0);
    char cmd[32] = "";
    BpErr result = BP_OK;
    char data[1024] = "{}";
    if (version != 1) result = BP_ERR_UNSUPPORTED;
    else if (!bp_json_string(json, "cmd", cmd, sizeof(cmd))) result = BP_ERR_INVALID_ARG;

    if (result == BP_OK && (!strcmp(cmd, "apply") || !strcmp(cmd, "set_params") ||
        !strcmp(cmd, "update_params") || !strcmp(cmd, "transition"))) result = bp_json_policy(daemon, json);

    if (result == BP_OK && !strcmp(cmd, "apply")) {
        char target[BP_WIN_MAX_PATH] = "", display[128] = "all";
        char *hlsl = (char *)malloc(BP_IPC_MAX_FRAME_BYTES);
        char *msl = (char *)malloc(BP_IPC_MAX_FRAME_BYTES);
        if (!hlsl || !msl) { free(hlsl); free(msl); free(json); return BP_ERR_INTERNAL; }
        bool ok = bp_json_string(json, "target", target, sizeof(target)) && target[0];
        bool has_hlsl = bp_json_string(json, "hlsl", hlsl, BP_IPC_MAX_FRAME_BYTES) && hlsl[0] != '\0';
        bool has_msl = bp_json_string(json, "msl", msl, BP_IPC_MAX_FRAME_BYTES) && msl[0] != '\0';
        const char *shader_src = has_hlsl ? hlsl : (has_msl ? msl : "");
        bp_json_string(json, "display", display, sizeof(display));
        bool muted = true, pause_fs = true, pause_bat = true;
        bp_json_bool(json, "muted", &muted);
        bp_json_bool(json, "pause_fs", &pause_fs);
        bp_json_bool(json, "pause_bat", &pause_bat);
        size_t params_len = 0; bool p_found = false, p_invalid = false;
        uint8_t *params = bp_json_bytes(json, &params_len, &p_found, &p_invalid);
        if (bp_json_web_target(target)) {
            size_t object_len = 0;
            char *object = bp_json_raw_object(json, "params", &object_len);
            if (object) {
                free(params); params = (uint8_t *)object; params_len = object_len;
                p_found = true; p_invalid = false;
            }
        }
        char *fx_source = NULL; size_t fx_len = 0, fx_params_len = 0; uint8_t *fx_params = NULL; bool has_fx = false;
        BpErr fx_err = bp_json_fx_fields(json, NULL, 0, &fx_source, &fx_len, &fx_params, &fx_params_len, &has_fx);
        if (fx_err != BP_OK || p_invalid || !ok || !display[0]) {
            free(fx_source); free(fx_params);
            result = fx_err != BP_OK ? fx_err : BP_ERR_INVALID_ARG;
        } else {
            char *old_source = daemon->shader_source; size_t old_source_len = daemon->shader_len;
            char *old_fx_source = daemon->fx_source; size_t old_fx_len = daemon->fx_len;
            uint8_t *old_fx_params = daemon->fx_params; size_t old_fx_params_len = daemon->fx_params_len;
            uint8_t *old_params = daemon->params; size_t old_params_len = daemon->params_len;
            char old_display[128], old_target[BP_WIN_MAX_PATH];
            bp_win_copy_cstr(old_display, sizeof(old_display), daemon->target_display);
            bp_win_copy_cstr(old_target, sizeof(old_target), daemon->active_target);
            int32_t old_scale = daemon->scale_mode, old_fps = daemon->fps_limit, old_volume = daemon->volume;
            float old_render_scale = daemon->render_scale;
            bool old_muted = daemon->muted, old_pause_fs = daemon->pause_fs, old_pause_bat = daemon->pause_bat;
            daemon->shader_source = NULL; daemon->shader_len = 0;
            daemon->params = params; daemon->params_len = params_len; params = NULL;
            daemon->fx_source = has_fx ? fx_source : NULL; daemon->fx_len = has_fx ? fx_len : 0; fx_source = NULL;
            daemon->fx_params = has_fx ? fx_params : NULL; daemon->fx_params_len = has_fx ? fx_params_len : 0; fx_params = NULL;
            if (shader_src[0]) {
                daemon->shader_source = _strdup(shader_src);
                daemon->shader_len = daemon->shader_source ? strlen(shader_src) : 0;
                if (!daemon->shader_source) result = BP_ERR_INTERNAL;
            }
            bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), display);
            bp_win_copy_cstr(daemon->active_target, sizeof(daemon->active_target), target);
            int32_t scale = BP_SCALE_FILL;
            bp_json_scale(json, &scale);
            daemon->scale_mode = scale;
            daemon->fps_limit = (int32_t)bp_json_int(json, "fps", 60);
            daemon->render_scale = bp_json_float(json, "render_scale", 0.75f);
            daemon->volume = (int32_t)bp_json_int(json, "volume", 50);
            daemon->muted = muted; daemon->pause_fs = pause_fs; daemon->pause_bat = pause_bat;
            uint64_t started = bp_win_now_us();
            if (result == BP_OK) result = bp_win_daemon_apply(daemon);
            daemon->last_switch_ms = (uint32_t)((bp_win_now_us() - started) / 1000u);
            if (result != BP_OK) {
                free(daemon->shader_source); free(daemon->params);
                free(daemon->fx_source); free(daemon->fx_params);
                daemon->shader_source = old_source; daemon->shader_len = old_source_len;
                daemon->params = old_params; daemon->params_len = old_params_len;
                daemon->fx_source = old_fx_source; daemon->fx_len = old_fx_len;
                daemon->fx_params = old_fx_params; daemon->fx_params_len = old_fx_params_len;
                for (int i = 0; i < daemon->display_count; i++) {
                    if (old_fx_len) (void)bp_win_fx_attach(&daemon->displays[i], old_fx_source, old_fx_len, old_fx_params, old_fx_params_len);
                    else bp_win_fx_clear(&daemon->displays[i]);
                }
                bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), old_display);
                bp_win_copy_cstr(daemon->active_target, sizeof(daemon->active_target), old_target);
                daemon->scale_mode = old_scale; daemon->fps_limit = old_fps; daemon->volume = old_volume;
                daemon->render_scale = old_render_scale; daemon->muted = old_muted;
                daemon->pause_fs = old_pause_fs; daemon->pause_bat = old_pause_bat;
            } else { free(old_source); free(old_params); free(old_fx_source); free(old_fx_params); }
        }
        free(params); free(fx_source); free(fx_params); free(hlsl); free(msl);
    } else if (result == BP_OK && (!strcmp(cmd, "set_params") || !strcmp(cmd, "update_params"))) {
        size_t params_len = 0; bool p_found = false, p_invalid = false;
        uint8_t *params = bp_json_bytes(json, &params_len, &p_found, &p_invalid);
        if (daemon->mode == BP_MODE_WEB) {
            size_t object_len = 0;
            char *object = bp_json_raw_object(json, "params", &object_len);
            if (object) {
                free(params); params = (uint8_t *)object; params_len = object_len;
                p_found = true; p_invalid = false;
            }
        }
        char props[65537] = "";
        bool has_props = bp_json_string(json, "props_json", props, sizeof(props));
        if (has_props) {
            const char *s = props; while (isspace((unsigned char)*s)) s++;
            size_t sl = strlen(s); while (sl && isspace((unsigned char)s[sl - 1u])) sl--;
            if (sl < 2u || s[0] != '{' || s[sl - 1u] != '}') { result = BP_ERR_INVALID_ARG; }
            else {
                free(params); params = NULL; p_found = true; p_invalid = false; params_len = sl;
                params = (uint8_t *)malloc(params_len + 1u);
                if (params) { memcpy(params, s, params_len); params[params_len] = 0; } else result = BP_ERR_INTERNAL;
            }
        }
        char *new_fx_source = NULL; size_t new_fx_len = 0, new_fx_params_len = 0; uint8_t *new_fx_params = NULL; bool has_fx = false;
        BpErr fx_err = p_invalid ? BP_ERR_INVALID_ARG :
            bp_json_fx_fields(json, daemon->fx_params, daemon->fx_params_len, &new_fx_source, &new_fx_len, &new_fx_params, &new_fx_params_len, &has_fx);
        if (fx_err != BP_OK) result = fx_err;
        if (result == BP_OK && has_fx) {
            bool had_active = daemon->display_count > 0 && bp_win_fx_is_active(daemon->displays[0].fx);
            char *old_src = daemon->fx_source; size_t old_len = daemon->fx_len;
            uint8_t *old_fx = daemon->fx_params; size_t old_fx_len = daemon->fx_params_len;
            if (new_fx_source) { daemon->fx_source = new_fx_source; daemon->fx_len = new_fx_len; new_fx_source = NULL; }
            if (new_fx_params) { daemon->fx_params = new_fx_params; daemon->fx_params_len = new_fx_params_len; new_fx_params = NULL; }
            if (!daemon->fx_source || !daemon->fx_len) fx_err = BP_ERR_INVALID_ARG;
            else for (int i = 0; i < daemon->display_count; i++) {
                fx_err = bp_win_fx_attach(&daemon->displays[i], daemon->fx_source, daemon->fx_len, daemon->fx_params, daemon->fx_params_len);
                if (fx_err != BP_OK) break;
            }
            bool now_active = fx_err == BP_OK && daemon->display_count > 0 && bp_win_fx_is_active(daemon->displays[0].fx);
            if (fx_err == BP_OK && daemon->mode == BP_MODE_VIDEO && had_active != now_active) fx_err = bp_win_daemon_apply(daemon);
            if (fx_err == BP_OK) {
                if (daemon->fx_source != old_src) free(old_src);
                if (daemon->fx_params != old_fx) free(old_fx);
            } else {
                if (daemon->fx_source != old_src) free(daemon->fx_source);
                if (daemon->fx_params != old_fx) free(daemon->fx_params);
                daemon->fx_source = old_src; daemon->fx_len = old_len;
                daemon->fx_params = old_fx; daemon->fx_params_len = old_fx_len;
                for (int i = 0; i < daemon->display_count; i++) {
                    if (old_len) (void)bp_win_fx_attach(&daemon->displays[i], old_src, old_len, old_fx, old_fx_len);
                    else bp_win_fx_clear(&daemon->displays[i]);
                }
                result = fx_err;
            }
        }
        free(new_fx_source); free(new_fx_params);
        if (result != BP_OK) { free(params); }
        else {
            if (p_found && params_len > 0) {
                free(daemon->params); daemon->params = params; daemon->params_len = params_len; params = NULL;
            }
            free(params);
            if (result == BP_OK && daemon->mode == BP_MODE_WEB && daemon->params && daemon->params_len > 0) {
                for (int i = 0; i < daemon->display_count; i++) {
                    BpWinDisplay *d = &daemon->displays[i];
                    if (d->web) (void)bp_win_web_update(d->web, (const char *)daemon->params, d->paused);
                }
            }
            int32_t scale = daemon->scale_mode;
            bp_json_scale(json, &scale);
            daemon->scale_mode = scale;
            daemon->fps_limit = (int32_t)bp_json_int(json, "fps", daemon->fps_limit);
            float old_render_scale = daemon->render_scale;
            daemon->render_scale = bp_json_float(json, "render_scale", daemon->render_scale);
            daemon->volume = (int32_t)bp_json_int(json, "volume", daemon->volume);
            bp_json_bool(json, "muted", &daemon->muted);
            bp_json_bool(json, "pause_fs", &daemon->pause_fs);
            bp_json_bool(json, "pause_bat", &daemon->pause_bat);
            for (int i = 0; i < daemon->display_count; i++) {
                BpWinDisplay *d = &daemon->displays[i];
                if (old_render_scale != daemon->render_scale) {
                    BpErr re = bp_win_display_resize(d, daemon->render_scale);
                    if (re != BP_OK) result = re;
                }
                d->scale_mode = daemon->scale_mode;
                if (daemon->mode == BP_MODE_SHADER && d->shader && p_found && params_len > 0) {
                    BpErr ue = bp_win_shader_update_params(d->shader, daemon->params, daemon->params_len);
                    if (ue != BP_OK) result = ue;
                } else if (daemon->mode == BP_MODE_IMAGE && d->shader) {
                    BpErr se = bp_win_shader_set_image_scale(d->shader, daemon->scale_mode);
                    if (se != BP_OK) result = se;
                } else if (daemon->mode == BP_MODE_VIDEO && d->media) {
                    BpErr ae = bp_win_media_set_audio(d->media, daemon->volume, daemon->muted);
                    if (ae != BP_OK) result = ae;
                    (void)bp_win_media_update_layout(d->media, daemon->scale_mode);
                }
            }
            bp_win_daemon_refresh_pause(daemon);
        }
    } else if (result == BP_OK && !strcmp(cmd, "pause")) {
        bool paused = false;
        if (!bp_json_bool(json, "paused", &paused)) result = BP_ERR_INVALID_ARG;
        else { daemon->manual_paused = paused; bp_win_daemon_refresh_pause(daemon); }
    } else if (result == BP_OK && !strcmp(cmd, "tray")) {
        bool enabled = true;
        if (!bp_json_bool(json, "tray", &enabled)) result = BP_ERR_INVALID_ARG;
        else { result = bp_win_tray_set(daemon, enabled); if (result == BP_OK) daemon->tray_enabled = enabled; }
    } else if (result == BP_OK && !strcmp(cmd, "transition")) {
        daemon->need_sync = true;
    } else if (result == BP_OK && !strcmp(cmd, "stop")) {
        daemon->stopping = true;
        SetEvent(daemon->wake_event);
    } else if (result == BP_OK && !strcmp(cmd, "reload_displays")) {
        daemon->need_reattach = true;
        if (daemon->mode != BP_MODE_IDLE) result = bp_win_daemon_apply(daemon);
    } else if (result == BP_OK && !strcmp(cmd, "status")) {
        bool paused = daemon->manual_paused ||
            (daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode())) ||
            (daemon->pause_fs && bp_host_is_fullscreen_active());
        for (int i = 0; i < daemon->display_count; i++) paused = paused || daemon->displays[i].paused;
        char esc_disp[256];
        bp_win_json_escape(esc_disp, sizeof(esc_disp), daemon->target_display);
        snprintf(data, sizeof(data), "{\"pid\":%lu,\"start_us\":%llu,\"abi_version\":%u,\"paused\":%s,"
            "\"render_scale\":%.3f,\"monitor_count\":%d,\"renderer\":\"%s\",\"display\":\"%s\","
            "\"tray\":%s,\"transition\":\"%s\",\"transition_ms\":%u,\"pause_flywheel_ms\":%u}",
            GetCurrentProcessId(), (unsigned long long)bp_win_process_start_us(GetCurrentProcess()),
            BP_HOST_ABI_VERSION, paused ? "true" : "false", daemon->render_scale,
            daemon->display_count > 0 ? daemon->display_count : bp_host_monitor_count(),
            bp_win_mode_name(daemon->mode), esc_disp, daemon->tray_enabled ? "true" : "false",
            bp_json_transition_name(daemon->transition.kind), daemon->transition.duration_ms, daemon->transition.flywheel_ms);
    } else if (result == BP_OK && !strcmp(cmd, "metrics")) {
        PROCESS_MEMORY_COUNTERS pmc = { .cb = sizeof(pmc) };
        GetProcessMemoryInfo(GetCurrentProcess(), &pmc, sizeof(pmc));
        snprintf(data, sizeof(data), "{\"frames\":%llu,\"render_us\":%llu,\"last_switch_ms\":%u,\"rss_bytes\":%llu}",
            (unsigned long long)daemon->frames, (unsigned long long)daemon->render_us,
            daemon->last_switch_ms, (unsigned long long)pmc.WorkingSetSize);
    } else if (result == BP_OK) result = BP_ERR_INVALID_ARG;

    BpErr wire = bp_json_response(result, id, data, response, response_cap, response_len);
    free(json);
    return wire;
}
