#include "bp_win_internal.h"

#include <ctype.h>
#include <psapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static const char *bp_json_value(const char *json, const char *key) {
    size_t key_len = strlen(key);
    int depth = 0;
    bool expect_key = false;
    for (const char *p = json; *p; p++) {
        unsigned char c = (unsigned char)*p;
        if (c == '"') {
            const char *start = p + 1;
            p++;
            while (*p && *p != '"') {
                if (*p == '\\' && p[1]) p++;
                p++;
            }
            if (!*p) return NULL;
            if (depth == 1 && expect_key) {
                size_t len = (size_t)(p - start);
                const char *after = p + 1;
                while (isspace((unsigned char)*after)) after++;
                if (*after == ':') {
                    if (len == key_len && !memcmp(start, key, key_len)) return after + 1;
                    expect_key = false;
                }
            }
        } else if (c == '{') {
            depth++;
            if (depth == 1) expect_key = true;
        } else if (c == '}') {
            if (depth > 0) depth--;
            expect_key = false;
        } else if (c == ',' && depth == 1) {
            expect_key = true;
        }
    }
    return NULL;
}

static bool bp_json_string(const char *json, const char *key, char *out, size_t cap) {
    const char *p = bp_json_value(json, key);
    if (!p) return false;
    while (isspace((unsigned char)*p)) p++;
    if (*p++ != '"') return false;
    size_t n = 0;
    while (*p && *p != '"') {
        unsigned char ch = (unsigned char)*p++;
        if (ch == '\\' && *p) {
            ch = (unsigned char)*p++;
            switch (ch) {
            case 'n': ch = '\n'; break;
            case 'r': ch = '\r'; break;
            case 't': ch = '\t'; break;
            case 'b': ch = '\b'; break;
            case 'f': ch = '\f'; break;
            case 'u': {
                unsigned value = 0;
                for (int i = 0; i < 4 && isxdigit((unsigned char)*p); i++, p++) {
                    value = value * 16u + (unsigned)(isdigit((unsigned char)*p) ? *p - '0' : tolower(*p) - 'a' + 10);
                }
                if (value == 0) return false;
                if (value < 0x80 && n + 1 < cap) out[n++] = (char)value;
                else if (value < 0x800 && n + 2 < cap) {
                    out[n++] = (char)(0xc0 | (value >> 6)); out[n++] = (char)(0x80 | (value & 0x3f));
                } else if (n + 3 < cap) {
                    out[n++] = (char)(0xe0 | (value >> 12)); out[n++] = (char)(0x80 | ((value >> 6) & 0x3f));
                    out[n++] = (char)(0x80 | (value & 0x3f));
                }
                continue;
            }
            default: break;
            }
        }
        if (n + 1 >= cap) return false;
        out[n++] = (char)ch;
    }
    out[n] = '\0';
    return *p == '"';
}

static bool bp_json_delim(char c) {
    return c == '\0' || c == ',' || c == '}' || isspace((unsigned char)c);
}

static bool bp_json_bool(const char *json, const char *key, bool *out) {
    const char *p = bp_json_value(json, key);
    if (!p) return false;
    while (isspace((unsigned char)*p)) p++;
    if (!strncmp(p, "true", 4) && bp_json_delim(p[4])) { *out = true; return true; }
    if (!strncmp(p, "false", 5) && bp_json_delim(p[5])) { *out = false; return true; }
    return false;
}

static int64_t bp_json_int(const char *json, const char *key, int64_t fallback) {
    const char *p = bp_json_value(json, key);
    return p ? strtoll(p, NULL, 10) : fallback;
}

static float bp_json_float(const char *json, const char *key, float fallback) {
    const char *p = bp_json_value(json, key);
    return p ? (float)strtod(p, NULL) : fallback;
}

static uint8_t *bp_json_bytes(const char *json, size_t *out_len, bool *found, bool *invalid) {
    *out_len = 0; *found = false; *invalid = false;
    const char *p = bp_json_value(json, "packed_params");
    if (!p) return NULL;
    *found = true;
    while (isspace((unsigned char)*p)) p++;
    if (*p++ != '[') { *invalid = true; return NULL; }
    while (isspace((unsigned char)*p)) p++;
    if (*p == ']') return NULL;
    size_t count = 0, cap = 256;
    uint8_t *bytes = (uint8_t *)malloc(cap);
    if (!bytes) { *invalid = true; return NULL; }
    for (;;) {
        while (isspace((unsigned char)*p)) p++;
        if (*p == ']') break;
        if (!*p) { free(bytes); *invalid = true; return NULL; }
        char *end = NULL;
        long value = strtol(p, &end, 10);
        if (end == p || value < 0 || value > 255) { free(bytes); *invalid = true; return NULL; }
        if (count == cap) {
            if (cap >= 65536u) { free(bytes); *invalid = true; return NULL; }
            cap *= 2u;
            uint8_t *grown = (uint8_t *)realloc(bytes, cap);
            if (!grown) { free(bytes); *invalid = true; return NULL; }
            bytes = grown;
        }
        bytes[count++] = (uint8_t)value;
        p = end;
        while (isspace((unsigned char)*p)) p++;
        if (*p == ',') p++;
        else if (*p != ']') { free(bytes); *invalid = true; return NULL; }
    }
    *out_len = count;
    return bytes;
}

static bool bp_json_scale(const char *json, int32_t *out) {
    char scale[16];
    if (!bp_json_string(json, "scale", scale, sizeof(scale))) return false;
    if (!_stricmp(scale, "fit")) *out = BP_SCALE_FIT;
    else if (!_stricmp(scale, "stretch")) *out = BP_SCALE_STRETCH;
    else *out = BP_SCALE_FILL;
    return true;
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
        if (p_invalid || !ok || !display[0]) result = BP_ERR_INVALID_ARG;
        else {
            char *old_source = daemon->shader_source; size_t old_source_len = daemon->shader_len;
            uint8_t *old_params = daemon->params; size_t old_params_len = daemon->params_len;
            char old_display[128], old_target[BP_WIN_MAX_PATH];
            bp_win_copy_cstr(old_display, sizeof(old_display), daemon->target_display);
            bp_win_copy_cstr(old_target, sizeof(old_target), daemon->active_target);
            int32_t old_scale = daemon->scale_mode, old_fps = daemon->fps_limit, old_volume = daemon->volume;
            float old_render_scale = daemon->render_scale;
            bool old_muted = daemon->muted, old_pause_fs = daemon->pause_fs, old_pause_bat = daemon->pause_bat;
            daemon->shader_source = NULL; daemon->shader_len = 0;
            daemon->params = params; daemon->params_len = params_len; params = NULL;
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
                daemon->shader_source = old_source; daemon->shader_len = old_source_len;
                daemon->params = old_params; daemon->params_len = old_params_len;
                bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), old_display);
                bp_win_copy_cstr(daemon->active_target, sizeof(daemon->active_target), old_target);
                daemon->scale_mode = old_scale; daemon->fps_limit = old_fps; daemon->volume = old_volume;
                daemon->render_scale = old_render_scale; daemon->muted = old_muted;
                daemon->pause_fs = old_pause_fs; daemon->pause_bat = old_pause_bat;
            } else { free(old_source); free(old_params); }
        }
        free(params); free(hlsl); free(msl);
    } else if (result == BP_OK && !strcmp(cmd, "set_params")) {
        size_t params_len = 0; bool p_found = false, p_invalid = false;
        uint8_t *params = bp_json_bytes(json, &params_len, &p_found, &p_invalid);
        if (p_invalid) { free(params); result = BP_ERR_INVALID_ARG; }
        else {
            if (p_found && params_len > 0) {
                free(daemon->params); daemon->params = params; daemon->params_len = params_len; params = NULL;
            }
            free(params);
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
            "\"render_scale\":%.3f,\"monitor_count\":%d,\"renderer\":\"%s\",\"display\":\"%s\"}",
            GetCurrentProcessId(), (unsigned long long)bp_win_process_start_us(GetCurrentProcess()),
            BP_HOST_ABI_VERSION, paused ? "true" : "false", daemon->render_scale,
            daemon->display_count > 0 ? daemon->display_count : bp_host_monitor_count(),
            bp_win_mode_name(daemon->mode), esc_disp);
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
