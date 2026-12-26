#include "bp_win_private.h"
#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static float bp_json_clamp_rs(float raw, float fallback) {
    float v = isfinite(raw) ? raw : fallback;
    return v < 0.5f ? 0.5f : (v > 1.0f ? 1.0f : v);
}

static int32_t bp_json_clamp_fps(int64_t raw, int32_t fallback) {
    if (raw <= 0) return fallback < 15 ? 60 : (fallback > 120 ? 120 : fallback);
    if (raw < 15) return 15;
    if (raw > 120) return 120;
    return (int32_t)raw;
}

static bool bp_json_uint_token(const char *raw) {
    if (!raw) return true;
    while (isspace((unsigned char)*raw)) raw++;
    size_t digits = strspn(raw, "0123456789");
    if (!digits) return false;
    raw += digits;
    while (isspace((unsigned char)*raw)) raw++;
    return *raw == ',' || *raw == '}' || *raw == '\0';
}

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

static BpErr bp_json_policy(BpWinDaemon *daemon, const char *json, bool stage) {
    bool tray = daemon->tray_enabled;
    const char *tray_raw = bp_json_value(json, "tray");
    if (tray_raw && !bp_json_bool(json, "tray", &tray)) return BP_ERR_INVALID_ARG;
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
    if (!bp_json_uint_token(duration_raw) || !bp_json_uint_token(flywheel_raw)) return BP_ERR_INVALID_ARG;
    if (duration < 0 || flywheel < 0) return BP_ERR_INVALID_ARG;
    if (!stage && tray != daemon->tray_enabled) {
        BpErr err = bp_win_tray_set(daemon, tray);
        if (err != BP_OK) return err;
    }
    daemon->tray_enabled = tray;
    daemon->transition.kind = kind;
    daemon->transition.duration_ms = (uint32_t)(duration > 350 ? 350 : duration);
    daemon->transition.flywheel_ms = (uint32_t)(flywheel > 200 ? 200 : flywheel);
    return stage ? BP_OK : bp_host_daemon_set_transition(kind, daemon->transition.duration_ms,
        daemon->transition.flywheel_ms);
}

BpErr bp_win_apply_candidate(BpWinDaemon *live, const BpWinDaemon *cfg, const char *requested);

static void bp_free_inputs(BpWinDaemon *cfg) {
    free(cfg->shader_source); cfg->shader_source = NULL;
    free(cfg->params); cfg->params = NULL;
    free(cfg->fx_source); cfg->fx_source = NULL;
    free(cfg->fx_params); cfg->fx_params = NULL;
}

static bool bp_optional_bool(const char *json, const char *key, bool *out) {
    return !bp_json_value(json, key) || bp_json_bool(json, key, out);
}

static BpErr bp_parse_apply(const char *json, BpWinDaemon *cfg, char mode[16]) {
    char scale[16] = "fill";
    bp_win_copy_cstr(cfg->target_display, sizeof(cfg->target_display), "all");
    cfg->muted = cfg->pause_fs = cfg->pause_bat = true;
    if (!bp_json_string(json, "target", cfg->active_target, sizeof(cfg->active_target)) || !cfg->active_target[0] ||
        (bp_json_value(json, "display") && (!bp_json_string(json, "display", cfg->target_display, 128) || !cfg->target_display[0])) ||
        (bp_json_value(json, "mode") && (!bp_json_string(json, "mode", mode, 16) || !mode[0])) ||
        (bp_json_value(json, "scale") && !bp_json_string(json, "scale", scale, sizeof(scale))) ||
        !bp_optional_bool(json, "muted", &cfg->muted) || !bp_optional_bool(json, "pause_fs", &cfg->pause_fs) ||
        !bp_optional_bool(json, "pause_bat", &cfg->pause_bat) || !bp_json_uint_token(bp_json_value(json, "fps")) ||
        !bp_json_uint_token(bp_json_value(json, "volume"))) return BP_ERR_INVALID_ARG;
    if (!_stricmp(scale, "fill")) cfg->scale_mode = BP_SCALE_FILL;
    else if (!_stricmp(scale, "fit")) cfg->scale_mode = BP_SCALE_FIT;
    else if (!_stricmp(scale, "stretch")) cfg->scale_mode = BP_SCALE_STRETCH;
    else return BP_ERR_INVALID_ARG;
    int64_t fps = bp_json_int(json, "fps", 60), vol = bp_json_int(json, "volume", 50);
    if (fps < 15 || fps > 120 || vol < 0 || vol > 100) return BP_ERR_INVALID_ARG;
    cfg->fps_limit = (int32_t)fps; cfg->volume = (int32_t)vol;
    cfg->render_scale = 0.75f;
    const char *rs = bp_json_value(json, "render_scale");
    if (rs) {
        char *end;
        cfg->render_scale = strtof(rs, &end);
        if (end == rs || !isfinite(cfg->render_scale) || cfg->render_scale < 0.5f || cfg->render_scale > 1.0f)
            return BP_ERR_INVALID_ARG;
        while (isspace((unsigned char)*end)) end++;
        if (*end != ',' && *end != '}') return BP_ERR_INVALID_ARG;
    }
    BpErr err = bp_json_policy(cfg, json, true);
    if (err != BP_OK) return err;
    bool found, invalid, has_fx;
    cfg->params = bp_json_bytes(json, &cfg->params_len, &found, &invalid);
    err = bp_json_fx_fields(json, NULL, 0, &cfg->fx_source, &cfg->fx_len, &cfg->fx_params,
        &cfg->fx_params_len, &has_fx);
    if (err != BP_OK) return err;
    if (invalid || (has_fx && !cfg->fx_len) || (bp_json_value(json, "fx_hlsl") && !cfg->fx_len))
        return BP_ERR_INVALID_ARG;
    const char *key = bp_json_value(json, "hlsl") ? "hlsl" : "msl";
    if (bp_json_value(json, key)) {
        char *src = malloc(BP_IPC_MAX_FRAME_BYTES);
        if (!src) return BP_ERR_INTERNAL;
        bool valid = bp_json_string(json, key, src, BP_IPC_MAX_FRAME_BYTES) && src[0];
        if (valid) cfg->shader_source = _strdup(src);
        free(src);
        if (!valid) return BP_ERR_INVALID_ARG;
        if (!cfg->shader_source) return BP_ERR_INTERNAL;
        cfg->shader_len = strlen(cfg->shader_source);
    }
    bool web = !cfg->shader_len && bp_json_web_target(cfg->active_target);
    if (web && cfg->params_len) return BP_ERR_INVALID_ARG;
    if (bp_json_value(json, "params")) {
        size_t len;
        char *obj = bp_json_raw_object(json, "params", &len);
        if (!obj) return BP_ERR_INVALID_ARG;
        if (web) { cfg->params = (uint8_t *)obj; cfg->params_len = len; }
        else free(obj);
    }
    return BP_OK;
}

static BpErr bp_json_apply(BpWinDaemon *daemon, const char *json) {
    BpWinDaemon cfg = {0};
    cfg.transition = daemon->transition;
    cfg.tray_enabled = daemon->tray_enabled;
    char mode[16] = "";
    BpErr err = bp_parse_apply(json, &cfg, mode);
    uint64_t started = bp_win_now_us();
    if (err == BP_OK) err = bp_win_apply_candidate(daemon, &cfg, mode);
    if (err == BP_OK) {
        bp_free_inputs(daemon);
        daemon->shader_source = cfg.shader_source; daemon->shader_len = cfg.shader_len; cfg.shader_source = NULL;
        daemon->params = cfg.params; daemon->params_len = cfg.params_len; cfg.params = NULL;
        daemon->fx_source = cfg.fx_source; daemon->fx_len = cfg.fx_len; cfg.fx_source = NULL;
        daemon->fx_params = cfg.fx_params; daemon->fx_params_len = cfg.fx_params_len; cfg.fx_params = NULL;
        bp_win_copy_cstr(daemon->active_target, sizeof(daemon->active_target), cfg.active_target);
        bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), cfg.target_display);
        daemon->scale_mode = cfg.scale_mode; daemon->fps_limit = cfg.fps_limit; daemon->volume = cfg.volume;
        daemon->render_scale = cfg.render_scale; daemon->muted = cfg.muted;
        daemon->pause_fs = cfg.pause_fs; daemon->pause_bat = cfg.pause_bat;
        daemon->last_switch_ms = (uint32_t)((bp_win_now_us() - started) / 1000u);
        bp_win_daemon_refresh_pause(daemon);
    }
    bp_free_inputs(&cfg);
    return err;
}

BpErr bp_win_daemon_handle_request(BpWinDaemon *daemon, const uint8_t *line, size_t line_len,
    uint8_t *response, size_t response_cap, size_t *response_len) {
    if (!daemon || !line || !line_len || line_len > BP_IPC_MAX_FRAME_BYTES || !response || !response_len || memchr(line, 0, line_len))
        return BP_ERR_INVALID_ARG;
    char *json = (char *)malloc(line_len + 1u);
    if (!json) return BP_ERR_INTERNAL;
    memcpy(json, line, line_len); json[line_len] = '\0';
    uint64_t id = (uint64_t)bp_json_int(json, "id", 1);
    int64_t version = bp_json_int(json, "v", 0);
    char cmd[32] = "";
    BpErr result = BP_OK;
    char data[8192] = "{}";
    if (version != 1) result = BP_ERR_UNSUPPORTED;
    else if (!bp_json_string(json, "cmd", cmd, sizeof(cmd))) result = BP_ERR_INVALID_ARG;

    if (result == BP_OK && (!strcmp(cmd, "set_params") ||
        !strcmp(cmd, "update_params") || !strcmp(cmd, "transition"))) result = bp_json_policy(daemon, json, false);

    if (result == BP_OK && !strcmp(cmd, "apply")) {
        result = bp_json_apply(daemon, json);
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
                    if (!old_len) bp_win_fx_clear(&daemon->displays[i]);
                    else if (bp_win_fx_attach(&daemon->displays[i], old_src, old_len, old_fx, old_fx_len) != BP_OK)
                        fprintf(stderr, "rastra: FX rollback failed for display %d\n", i);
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
                    if (d->web && bp_win_web_update(d->web, (const char *)daemon->params, d->paused) != BP_OK) result = BP_ERR_IO;
                }
            }
            int32_t scale = daemon->scale_mode;
            bp_json_scale(json, &scale);
            daemon->scale_mode = scale;
            daemon->fps_limit = bp_json_clamp_fps(bp_json_int(json, "fps", daemon->fps_limit), daemon->fps_limit);
            daemon->render_scale = bp_json_clamp_rs(bp_json_float(json, "render_scale", daemon->render_scale), daemon->render_scale);
            int64_t vol = bp_json_int(json, "volume", daemon->volume);
            daemon->volume = (int32_t)(vol < 0 ? 0 : (vol > 100 ? 100 : vol));
            bp_json_bool(json, "muted", &daemon->muted);
            bp_json_bool(json, "pause_fs", &daemon->pause_fs);
            bp_json_bool(json, "pause_bat", &daemon->pause_bat);
            for (int i = 0; i < daemon->display_count; i++) {
                BpWinDisplay *d = &daemon->displays[i];
                if (d->render_scale != daemon->render_scale) {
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
                    if (bp_win_media_update_layout(d->media, daemon->scale_mode) != BP_OK) result = BP_ERR_IO;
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
        bp_win_format_status_json(daemon, data, 8192u);
    } else if (result == BP_OK && !strcmp(cmd, "metrics")) {
        bp_win_format_metrics_json(daemon, data, 8192u);
    } else if (result == BP_OK) result = BP_ERR_INVALID_ARG;

    BpErr wire = bp_json_response(result, id, data, response, response_cap, response_len);
    free(json);
    return wire;
}
