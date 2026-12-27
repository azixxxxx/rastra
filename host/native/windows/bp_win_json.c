#include "bp_win_private.h"
#include "bp_win_util.h"
#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static bool bp_json_opt_bool(const char *json, const char *key, bool *out) {
    return !bp_json_value(json, key) || bp_json_bool(json, key, out);
}

static bool bp_json_opt_float_range(const char *json, const char *key, float lo, float hi, float *out, bool *seen) {
    const char *raw = bp_json_value(json, key);
    if (seen) *seen = raw != NULL;
    if (!raw) return true;
    while (isspace((unsigned char)*raw)) raw++;
    char *end = NULL;
    float v = strtof(raw, &end);
    if (end == raw || !isfinite(v) || v < lo || v > hi) return false;
    while (isspace((unsigned char)*end)) end++;
    if (*end != ',' && *end != '}' && *end != '\0') return false;
    *out = v;
    return true;
}

static bool bp_json_opt_int_range(const char *json, const char *key, int64_t lo, int64_t hi, int32_t *out) {
    const char *raw = bp_json_value(json, key);
    if (!raw) return true;
    if (!bp_win_json_uint_token(raw)) return false;
    int64_t v = bp_json_int(json, key, -1);
    if (v < lo || v > hi) return false;
    *out = (int32_t)v;
    return true;
}

bool bp_win_json_uint_token(const char *raw) {
    if (!raw) return true;
    while (isspace((unsigned char)*raw)) raw++;
    size_t digits = strspn(raw, "0123456789");
    if (!digits) return false;
    raw += digits;
    while (isspace((unsigned char)*raw)) raw++;
    return *raw == ',' || *raw == '}' || *raw == '\0';
}

static BpErr bp_json_response(BpErr err, uint64_t id, const char *data,
    uint8_t *out, size_t cap, size_t *len) {
    int n;
    if (err == BP_OK) {
        n = snprintf((char *)out, cap,
            "{\"v\":1,\"id\":%llu,\"ok\":true,\"data\":%s}\n", (unsigned long long)id, data);
    } else {
        const char *msg = err == BP_ERR_UNSUPPORTED ? "unsupported on this host" : "request failed";
        n = snprintf((char *)out, cap,
            "{\"v\":1,\"id\":%llu,\"ok\":false,\"error\":{\"code\":\"%s\",\"msg\":\"%s\"}}\n",
            (unsigned long long)id, bp_win_err_code(err), msg);
    }
    if (n < 0 || (size_t)n >= cap) return BP_ERR_INVALID_ARG;
    *len = (size_t)n;
    return BP_OK;
}

BpErr bp_win_json_fx_fields(const char *json, const uint8_t *base, size_t base_len,
    char **src, size_t *src_len, uint8_t **params, size_t *params_len, bool *has) {
    *src = NULL; *src_len = 0; *params = NULL; *params_len = 0; *has = false;
    char *source = (char *)malloc(BP_IPC_MAX_FRAME_BYTES);
    if (!source) return BP_ERR_INTERNAL;
    bool source_found = bp_json_string(json, "fx_hlsl", source, BP_IPC_MAX_FRAME_BYTES) && source[0] != '\0';
    size_t plen = 0, olen = 0;
    bool pf = false, pi = false, of = false, oi = false;
    uint8_t *packed = bp_json_bytes_key(json, "packed_fx", &plen, &pf, &pi);
    if (pf && plen == 0) { free(packed); packed = NULL; pf = false; }
    uint8_t *object = NULL;
    if (!pf) object = bp_json_fx(json, base, base_len, &olen, &of, &oi);
    else {
        const char *fx_raw = bp_json_value(json, "fx");
        if (fx_raw) {
            while (isspace((unsigned char)*fx_raw)) fx_raw++;
            bool is_null = !strncmp(fx_raw, "null", 4) && (!fx_raw[4] || fx_raw[4] == ',' || fx_raw[4] == '}' || isspace((unsigned char)fx_raw[4]));
            if (*fx_raw != '{' && !is_null) oi = true;
        }
    }
    if (pi || oi || (pf && plen != 64u && plen != 256u)) {
        free(source); free(packed); free(object);
        return BP_ERR_INVALID_ARG;
    }
    uint8_t *chosen = pf ? packed : (of ? object : NULL);
    size_t clen = pf ? plen : (of ? olen : 0u);
    if (pf) free(object); else free(packed);
    if (!source_found && !chosen) { free(source); return BP_OK; }
    if (source_found) { *src = source; *src_len = strlen(source); } else { free(source); }
    *params = chosen; *params_len = clen; *has = true;
    return BP_OK;
}

BpErr bp_win_json_policy(BpWinDaemon *daemon, const char *json, bool stage) {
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
    if (!bp_win_json_uint_token(duration_raw) || !bp_win_json_uint_token(flywheel_raw)) {
        return BP_ERR_INVALID_ARG;
    }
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

static BpErr bp_json_handle_set_params(BpWinDaemon *daemon, const char *json) {
    bool image = daemon->mode == BP_MODE_IMAGE;
    BpWinDaemon cfg = {0};
    cfg.transition = daemon->transition;
    cfg.tray_enabled = daemon->tray_enabled;
    BpErr result = bp_win_json_policy(&cfg, json, true);
    if (result != BP_OK) return result;
    int32_t scale = daemon->scale_mode, fps = daemon->fps_limit, vol = daemon->volume;
    float rs = daemon->render_scale;
    bool explicit_scale = false, muted = daemon->muted, pause_fs = daemon->pause_fs, pause_bat = daemon->pause_bat;
    if ((bp_json_value(json, "scale") && !bp_json_scale(json, &scale)) ||
        !bp_json_opt_float_range(json, "render_scale", 0.5f, 1.0f, &rs, &explicit_scale) ||
        !bp_json_opt_int_range(json, "fps", 15, 120, &fps) ||
        !bp_json_opt_int_range(json, "volume", 0, 100, &vol) ||
        !bp_json_opt_bool(json, "muted", &muted) ||
        !bp_json_opt_bool(json, "pause_fs", &pause_fs) ||
        !bp_json_opt_bool(json, "pause_bat", &pause_bat)) return BP_ERR_INVALID_ARG;
    size_t params_len = 0;
    bool p_found = false, p_invalid = false;
    uint8_t *params = bp_json_bytes(json, &params_len, &p_found, &p_invalid);
    if (daemon->mode == BP_MODE_WEB) {
        size_t object_len = 0;
        char *object = bp_json_raw_object(json, "params", &object_len);
        if (object) {
            free(params); params = (uint8_t *)object; params_len = object_len;
            p_found = true; p_invalid = false;
        }
    }
    if (bp_json_value(json, "props_json")) {
        uint8_t *props_heap = (uint8_t *)calloc(65537u, 1u);
        if (!props_heap) result = BP_ERR_INTERNAL;
        else if (!bp_json_string(json, "props_json", (char *)props_heap, 65537u)) result = BP_ERR_INVALID_ARG;
        else {
            const char *s = (const char *)props_heap;
            while (isspace((unsigned char)*s)) s++;
            size_t sl = strlen(s);
            while (sl && isspace((unsigned char)s[sl - 1u])) sl--;
            if (sl < 2u || s[0] != '{' || s[sl - 1u] != '}') result = BP_ERR_INVALID_ARG;
            else if (daemon->mode == BP_MODE_WEB) {
                free(params); params = (uint8_t *)malloc(sl + 1u);
                if (params) { memcpy(params, s, sl); params[sl] = 0; params_len = sl; p_found = true; p_invalid = false; }
                else result = BP_ERR_INTERNAL;
            }
        }
        free(props_heap);
    }
    char *new_fx_src = NULL;
    size_t new_fx_len = 0, new_fx_plen = 0;
    uint8_t *new_fx_params = NULL;
    bool has_fx = false;
    BpErr fx_err = p_invalid ? BP_ERR_INVALID_ARG :
        bp_win_json_fx_fields(json, daemon->fx_params, daemon->fx_params_len,
            &new_fx_src, &new_fx_len, &new_fx_params, &new_fx_plen, &has_fx);
    if (fx_err != BP_OK) result = fx_err;
    if (result == BP_OK && image) {
        // A baked display owns no renderer to mutate. Stage from the original
        // source, preserving the previous pixels and config if any display fails.
        cfg.fx_source = new_fx_src ? new_fx_src : daemon->fx_source;
        cfg.fx_len = new_fx_src ? new_fx_len : daemon->fx_len;
        cfg.fx_params = new_fx_params ? new_fx_params : daemon->fx_params;
        cfg.fx_params_len = new_fx_params ? new_fx_plen : daemon->fx_params_len;
        cfg.scale_mode = scale;
        cfg.render_scale = rs;
        cfg.auto_scale = daemon->auto_scale && !explicit_scale;
        bp_win_copy_cstr(cfg.active_target, sizeof(cfg.active_target), daemon->active_target);
        bp_win_copy_cstr(cfg.target_display, sizeof(cfg.target_display), daemon->target_display);
        if (has_fx && !cfg.fx_len) result = BP_ERR_INVALID_ARG;
        else if (has_fx || scale != daemon->scale_mode || rs != daemon->render_scale) {
            BpWinTransitionState policy = cfg.transition;
            cfg.transition.kind = BP_TRANSITION_NONE;
            result = bp_win_apply_candidate(daemon, &cfg, "image");
            if (result == BP_OK) {
                policy.started_us = 0;
                daemon->transition = policy;
                if (new_fx_src) { free(daemon->fx_source); daemon->fx_source = new_fx_src; new_fx_src = NULL; }
                if (new_fx_params) { free(daemon->fx_params); daemon->fx_params = new_fx_params; new_fx_params = NULL; }
                daemon->fx_len = cfg.fx_len;
                daemon->fx_params_len = cfg.fx_params_len;
            }
        }
        if (result == BP_OK) result = bp_win_json_policy(daemon, json, false);
    } else if (result == BP_OK && has_fx) {
        static const float k_def_fx[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
        bool had_active = daemon->display_count > 0 && bp_win_fx_is_active(daemon->displays[0].fx);
        char *old_src = daemon->fx_source; size_t old_len = daemon->fx_len;
        uint8_t *old_fx = daemon->fx_params; size_t old_fx_len = daemon->fx_params_len;
        if (new_fx_src) { daemon->fx_source = new_fx_src; daemon->fx_len = new_fx_len; new_fx_src = NULL; }
        if (new_fx_params) { daemon->fx_params = new_fx_params; daemon->fx_params_len = new_fx_plen; new_fx_params = NULL; }
        if (!daemon->fx_source || !daemon->fx_len) fx_err = BP_ERR_INVALID_ARG;
        else for (int i = 0; i < daemon->display_count; i++) {
            fx_err = bp_win_fx_attach(&daemon->displays[i], daemon->fx_source, daemon->fx_len,
                daemon->fx_params, daemon->fx_params_len);
            if (fx_err != BP_OK) break;
            daemon->displays[i].image_dirty = true;
        }
        bool now_active = fx_err == BP_OK && daemon->display_count > 0 &&
            bp_win_fx_is_active(daemon->displays[0].fx);
        if (fx_err == BP_OK && daemon->mode == BP_MODE_VIDEO && had_active != now_active) {
            fx_err = bp_win_daemon_apply(daemon);
        }
        if (fx_err == BP_OK) {
            if (daemon->fx_source != old_src) free(old_src);
            if (daemon->fx_params != old_fx) free(old_fx);
            for (int i = 0; i < daemon->display_count; i++) {
                if (!bp_win_fx_is_active(daemon->displays[i].fx)) bp_win_fx_release_rt(&daemon->displays[i]);
            }
        } else {
            if (daemon->fx_source != old_src) free(daemon->fx_source);
            if (daemon->fx_params != old_fx) free(daemon->fx_params);
            daemon->fx_source = old_src; daemon->fx_len = old_len;
            daemon->fx_params = old_fx; daemon->fx_params_len = old_fx_len;
            const uint8_t *rb_fx = old_fx ? old_fx : (const uint8_t *)k_def_fx;
            size_t rb_fx_len = old_fx ? old_fx_len : sizeof(k_def_fx);
            for (int i = 0; i < daemon->display_count; i++) {
                if (!old_len) bp_win_fx_clear(&daemon->displays[i]);
                else if (bp_win_fx_attach(&daemon->displays[i], old_src, old_len, rb_fx, rb_fx_len) != BP_OK) {
                    fprintf(stderr, "rastra: FX rollback failed for display %d\n", i);
                }
                if (!bp_win_fx_is_active(daemon->displays[i].fx)) bp_win_fx_release_rt(&daemon->displays[i]);
                daemon->displays[i].image_dirty = true;
            }
            result = fx_err;
        }
    }
    free(new_fx_src); free(new_fx_params);
    if (result != BP_OK) { free(params); return result; }
    if (!image) {
        result = bp_win_json_policy(daemon, json, false);
        if (result != BP_OK) { free(params); return result; }
    }
    if (p_found && params_len > 0) {
        free(daemon->params); daemon->params = params; daemon->params_len = params_len; params = NULL;
    }
    free(params);
    if (daemon->mode == BP_MODE_WEB && daemon->params && daemon->params_len > 0) {
        for (int i = 0; i < daemon->display_count; i++) {
            BpWinDisplay *d = &daemon->displays[i];
            if (d->web && bp_win_web_update(d->web, (const char *)daemon->params, d->paused) != BP_OK) {
                result = BP_ERR_IO;
            }
        }
    }
    daemon->scale_mode = scale; daemon->fps_limit = fps; daemon->render_scale = rs;
    if (explicit_scale) daemon->auto_scale = false;
    daemon->volume = vol; daemon->muted = muted; daemon->pause_fs = pause_fs; daemon->pause_bat = pause_bat;
    for (int i = 0; !image && i < daemon->display_count; i++) {
        BpWinDisplay *d = &daemon->displays[i];
        if (!daemon->auto_scale && d->render_scale != daemon->render_scale) {
            BpErr re = bp_win_display_resize(d, daemon->render_scale);
            if (re != BP_OK) result = re;
        }
        d->scale_mode = daemon->scale_mode;
        if (daemon->mode == BP_MODE_SHADER && d->shader && p_found && params_len > 0) {
            BpErr ue = bp_win_shader_update_params(d->shader, daemon->params, daemon->params_len);
            if (ue != BP_OK) result = ue;
        } else if (daemon->mode == BP_MODE_VIDEO && d->media) {
            BpErr ae = bp_win_media_set_audio(d->media, daemon->volume, daemon->muted || i > 0);
            if (ae != BP_OK) result = ae;
            if (bp_win_media_update_layout(d->media, daemon->scale_mode) != BP_OK) result = BP_ERR_IO;
        }
    }
    bp_win_daemon_refresh_pause(daemon);
    return result;
}

BpErr bp_win_daemon_handle_request(BpWinDaemon *daemon, const uint8_t *line, size_t line_len,
    uint8_t *response, size_t response_cap, size_t *response_len) {
    if (!daemon || !line || !line_len || line_len > BP_IPC_MAX_FRAME_BYTES ||
        !response || !response_len || memchr(line, 0, line_len)) {
        return BP_ERR_INVALID_ARG;
    }
    char *json = (char *)malloc(line_len + 1u);
    if (!json) return BP_ERR_INTERNAL;
    memcpy(json, line, line_len);
    json[line_len] = '\0';
    uint64_t id = (uint64_t)bp_json_int(json, "id", 1);
    int64_t version = bp_json_int(json, "v", 0);
    char cmd[32] = "";
    BpErr result = BP_OK;
    char data[8192] = "{}";
    if (version != 1) result = BP_ERR_UNSUPPORTED;
    else if (!bp_json_string(json, "cmd", cmd, sizeof(cmd))) result = BP_ERR_INVALID_ARG;

    if (result == BP_OK && !strcmp(cmd, "apply")) {
        result = bp_win_json_apply(daemon, json);
    } else if (result == BP_OK && (!strcmp(cmd, "set_params") || !strcmp(cmd, "update_params"))) {
        result = bp_json_handle_set_params(daemon, json);
    } else if (result == BP_OK && !strcmp(cmd, "pause")) {
        bool paused = false;
        if (!bp_json_bool(json, "paused", &paused)) result = BP_ERR_INVALID_ARG;
        else { daemon->manual_paused = paused; bp_win_daemon_refresh_pause(daemon); }
    } else if (result == BP_OK && !strcmp(cmd, "tray")) {
        bool enabled = true;
        if (!bp_json_bool(json, "tray", &enabled)) result = BP_ERR_INVALID_ARG;
        else { result = bp_win_tray_set(daemon, enabled); if (result == BP_OK) daemon->tray_enabled = enabled; }
    } else if (result == BP_OK && !strcmp(cmd, "transition")) {
        result = bp_win_json_policy(daemon, json, false);
        if (result == BP_OK) daemon->need_sync = true;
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
    } else if (result == BP_OK) {
        result = BP_ERR_INVALID_ARG;
    }

    BpErr wire = bp_json_response(result, id, data, response, response_cap, response_len);
    free(json);
    return wire;
}
