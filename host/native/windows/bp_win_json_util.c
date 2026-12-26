#include "bp_win_private.h"

#include <ctype.h>
#include <math.h>
#include <psapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

const char *bp_json_value(const char *json, const char *key) {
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

bool bp_json_string(const char *json, const char *key, char *out, size_t cap) {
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

char *bp_json_raw_object(const char *json, const char *key, size_t *out_len) {
    *out_len = 0;
    const char *p = bp_json_value(json, key);
    if (!p) return NULL;
    while (isspace((unsigned char)*p)) p++;
    if (*p != '{') return NULL;
    const char *start = p;
    int depth = 0;
    bool quoted = false;
    for (; *p; p++) {
        if (quoted && *p == '\\' && p[1]) { p++; continue; }
        if (*p == '"') { quoted = !quoted; continue; }
        if (quoted) continue;
        if (*p == '{') depth++;
        else if (*p == '}' && --depth == 0) {
            size_t len = (size_t)(p - start + 1);
            if (len > 65536u) return NULL;
            char *out = (char *)malloc(len + 1u);
            if (!out) return NULL;
            memcpy(out, start, len); out[len] = '\0'; *out_len = len;
            return out;
        }
    }
    return NULL;
}

static bool bp_json_delim(char c) {
    return c == '\0' || c == ',' || c == '}' || isspace((unsigned char)c);
}

bool bp_json_bool(const char *json, const char *key, bool *out) {
    const char *p = bp_json_value(json, key);
    if (!p) return false;
    while (isspace((unsigned char)*p)) p++;
    if (!strncmp(p, "true", 4) && bp_json_delim(p[4])) { *out = true; return true; }
    if (!strncmp(p, "false", 5) && bp_json_delim(p[5])) { *out = false; return true; }
    return false;
}

int64_t bp_json_int(const char *json, const char *key, int64_t fallback) {
    const char *p = bp_json_value(json, key);
    return p ? strtoll(p, NULL, 10) : fallback;
}

float bp_json_float(const char *json, const char *key, float fallback) {
    const char *p = bp_json_value(json, key);
    return p ? (float)strtod(p, NULL) : fallback;
}

uint8_t *bp_json_bytes_key(const char *json, const char *key, size_t *out_len, bool *found, bool *invalid) {
    *out_len = 0; *found = false; *invalid = false;
    const char *p = bp_json_value(json, key);
    if (!p) return NULL;
    *found = true;
    while (isspace((unsigned char)*p)) p++;
    if (*p++ != '[') { *invalid = true; return NULL; }
    while (isspace((unsigned char)*p)) p++;
    if (*p == ']') return NULL;
    size_t count = 0, cap = 256;
    uint8_t *bytes = (uint8_t *)malloc(cap + 1u);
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
            uint8_t *grown = (uint8_t *)realloc(bytes, cap + 1u);
            if (!grown) { free(bytes); *invalid = true; return NULL; }
            bytes = grown;
        }
        bytes[count++] = (uint8_t)value;
        p = end;
        while (isspace((unsigned char)*p)) p++;
        if (*p == ',') p++;
        else if (*p != ']') { free(bytes); *invalid = true; return NULL; }
    }
    bytes[count] = 0;
    *out_len = count;
    return bytes;
}

uint8_t *bp_json_bytes(const char *json, size_t *out_len, bool *found, bool *invalid) {
    return bp_json_bytes_key(json, "packed_params", out_len, found, invalid);
}

static float bp_fx_number(const char *json, const char *key, float fallback, bool *found) {
    const char *p = bp_json_value(json, key);
    if (!p) { *found = false; return fallback; }
    while (isspace((unsigned char)*p)) p++;
    char *end = NULL;
    double v = strtod(p, &end);
    if (end == p || !bp_json_delim(*end) || !isfinite(v)) { *found = false; return fallback; }
    *found = true;
    return (float)v;
}

static float bp_fx_clampf(float v, float lo, float hi, float def) {
    if (!isfinite(v)) return def;
    return v < lo ? lo : (v > hi ? hi : v);
}

static float bp_fx_parse_mode(const char *json, float fallback) {
    char s[32];
    if (bp_json_string(json, "mode", s, sizeof(s)) || bp_json_string(json, "primary_mode", s, sizeof(s))) {
        if (!_stricmp(s, "ascii")) return 1.0f;
        if (!_stricmp(s, "halftone") || !_stricmp(s, "half_tone")) return 2.0f;
        if (!_stricmp(s, "dither") || !_stricmp(s, "bayer_dither") || !_stricmp(s, "bayerdither") || !_stricmp(s, "bayer")) return 3.0f;
        if (!_stricmp(s, "quantize") || !_stricmp(s, "retro_quantize") || !_stricmp(s, "retroquantize") || !_stricmp(s, "retro")) return 4.0f;
        if (!_stricmp(s, "none")) return 0.0f;
    }
    bool f = false;
    float v = bp_fx_number(json, "primary_mode", fallback, &f);
    if (f) return bp_fx_clampf(v, 0.0f, 4.0f, fallback);
    v = bp_fx_number(json, "mode", fallback, &f);
    return f ? bp_fx_clampf(v, 0.0f, 4.0f, fallback) : fallback;
}

static float bp_fx_parse_palette(const char *json, float fallback) {
    char s[32];
    if (bp_json_string(json, "palette", s, sizeof(s)) || bp_json_string(json, "palette_id", s, sizeof(s))) {
        if (!_stricmp(s, "1bit") || !_stricmp(s, "1-bit") || !_stricmp(s, "onebit") || !_stricmp(s, "one_bit") || !_stricmp(s, "mono")) return 1.0f;
        if (!_stricmp(s, "gameboy") || !_stricmp(s, "game_boy") || !_stricmp(s, "gb")) return 2.0f;
        if (!_stricmp(s, "cga")) return 3.0f;
        if (!_stricmp(s, "pico8") || !_stricmp(s, "pico-8") || !_stricmp(s, "pico_8")) return 4.0f;
        if (!_stricmp(s, "original")) return 0.0f;
    }
    bool f = false;
    float v = bp_fx_number(json, "palette_id", fallback, &f);
    if (f) return bp_fx_clampf(v, 0.0f, 4.0f, fallback);
    v = bp_fx_number(json, "palette", fallback, &f);
    return f ? bp_fx_clampf(v, 0.0f, 4.0f, fallback) : fallback;
}

uint8_t *bp_json_fx(const char *json, const uint8_t *base, size_t base_len, size_t *out_len, bool *found, bool *invalid) {
    *out_len = 0; *found = false; *invalid = false;
    const char *obj = bp_json_value(json, "fx");
    if (!obj) return NULL;
    while (isspace((unsigned char)*obj)) obj++;
    if (!strncmp(obj, "null", 4) && bp_json_delim(obj[4])) return NULL;
    if (*obj != '{') { *invalid = true; return NULL; }
    const char *end = obj + 1; int depth = 1; bool quoted = false;
    for (; *end && depth; end++) {
        if (*end == '"') {
            size_t bs = 0;
            for (const char *q = end - 1; q >= obj && *q == '\\'; q--) bs++;
            if ((bs & 1u) == 0u) quoted = !quoted;
        }
        if (!quoted) { if (*end == '{') depth++; else if (*end == '}') depth--; }
    }
    if (depth) { *invalid = true; return NULL; }
    size_t obj_len = (size_t)(end - obj);
    char *fx_json = malloc(obj_len + 1);
    if (!fx_json) { *invalid = true; return NULL; }
    memcpy(fx_json, obj, obj_len); fx_json[obj_len] = '\0';
    float vals[16] = { 0.0f, 64.0f, 0.75f, 4.0f, 0.0f, 0.0f, 0.0f, 0.0f, 0.0f, 0.5f, 0.85f, 1.0f, 1.0f, 1.0f, 1.0f, 0.0f };
    if (base && base_len == 64u) memcpy(vals, base, 64u);
    vals[0] = bp_fx_parse_mode(fx_json, vals[0]);
    vals[4] = bp_fx_parse_palette(fx_json, vals[4]);
    bool f = false; float v = 0.0f;
    v = bp_fx_number(fx_json, "density", vals[1], &f); if (f) vals[1] = bp_fx_clampf(v, 16.0f, 128.0f, vals[1]);
    v = bp_fx_number(fx_json, "scale", vals[2], &f); if (f) vals[2] = bp_fx_clampf(v, 0.25f, 2.0f, vals[2]);
    v = bp_fx_number(fx_json, "bayer_size", vals[3], &f);
    if (f) vals[3] = (!isfinite(v) || v <= 2.5f) ? 2.0f : (v <= 6.0f ? 4.0f : 8.0f);
    v = bp_fx_number(fx_json, "crt_amount", vals[5], &f);
    if (!f) v = bp_fx_number(fx_json, "crt", vals[5], &f);
    if (f) vals[5] = bp_fx_clampf(v, 0.0f, 1.0f, vals[5]);
    v = bp_fx_number(fx_json, "chroma_amount", vals[6], &f);
    if (!f) v = bp_fx_number(fx_json, "chromatic", vals[6], &f);
    if (f) vals[6] = bp_fx_clampf(v, 0.0f, 1.0f, vals[6]);
    v = bp_fx_number(fx_json, "grain_amount", vals[7], &f);
    if (!f) v = bp_fx_number(fx_json, "grain", vals[7], &f);
    if (f) vals[7] = bp_fx_clampf(v, 0.0f, 1.0f, vals[7]);
    if (bp_json_value(fx_json, "split_enabled")) {
        bool sb = false;
        if (!bp_json_bool(fx_json, "split_enabled", &sb)) { free(fx_json); *invalid = true; return NULL; }
        vals[8] = sb ? 1.0f : 0.0f;
    }
    v = bp_fx_number(fx_json, "split_pos", vals[9], &f); if (f) vals[9] = bp_fx_clampf(v, 0.0f, 1.0f, vals[9]);
    v = bp_fx_number(fx_json, "color_mix", vals[10], &f); if (f) vals[10] = bp_fx_clampf(v, 0.0f, 1.0f, vals[10]);
    v = bp_fx_number(fx_json, "contrast", vals[11], &f); if (f) vals[11] = bp_fx_clampf(v, 0.5f, 2.0f, vals[11]);
    v = bp_fx_number(fx_json, "tint_r", vals[12], &f); if (f) vals[12] = bp_fx_clampf(v, 0.0f, 1.0f, vals[12]);
    v = bp_fx_number(fx_json, "tint_g", vals[13], &f); if (f) vals[13] = bp_fx_clampf(v, 0.0f, 1.0f, vals[13]);
    v = bp_fx_number(fx_json, "tint_b", vals[14], &f); if (f) vals[14] = bp_fx_clampf(v, 0.0f, 1.0f, vals[14]);
    uint8_t *bytes = malloc(64);
    free(fx_json);
    if (!bytes) { *invalid = true; return NULL; }
    memcpy(bytes, vals, 64); *out_len = 64; *found = true; return bytes;
}

bool bp_json_scale(const char *json, int32_t *out) {
    char scale[16];
    if (!bp_json_string(json, "scale", scale, sizeof(scale))) return false;
    if (!_stricmp(scale, "fit")) *out = BP_SCALE_FIT;
    else if (!_stricmp(scale, "stretch")) *out = BP_SCALE_STRETCH;
    else *out = BP_SCALE_FILL;
    return true;
}

static const char *bp_win_tr_name(uint32_t kind) {
    return kind == BP_TRANSITION_DEW ? "dew" : kind == BP_TRANSITION_WIPE ? "wipe" :
        kind == BP_TRANSITION_BAYER ? "bayer" : "none";
}

void bp_win_format_status_json(BpWinDaemon *daemon, char *out, size_t cap) {
    bool paused = daemon->manual_paused ||
        (daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode())) ||
        (daemon->pause_fs && bp_host_is_fullscreen_active());
    for (int i = 0; i < daemon->display_count; i++) paused = paused || daemon->displays[i].paused;
    uint64_t now_us = bp_win_now_us();
    uint64_t up_ms = (daemon->start_us && now_us >= daemon->start_us) ? (now_us - daemon->start_us) / 1000ULL : 0ULL;
    BpWinMonitorList mons; bp_win_collect_monitors(&mons);
    char esc_disp[256], esc_target[BP_WIN_MAX_PATH * 2];
    bp_win_json_escape(esc_disp, sizeof(esc_disp), daemon->target_display);
    bp_win_json_escape(esc_target, sizeof(esc_target), daemon->active_target);
    int n = snprintf(out, cap,
        "{\"abi_version\":%u,\"pid\":%lu,\"start_us\":%llu,\"uptime_ms\":%llu,\"mode\":%d,"
        "\"renderer\":\"%s\",\"target\":\"%s\",\"display\":\"%s\",\"paused\":%s,\"manual_paused\":%s,"
        "\"fps\":%d,\"render_scale\":%.3f,\"monitor_count\":%d,\"tray\":%s,\"tray_enabled\":%s,"
        "\"transition\":\"%s\",\"transition_kind\":%u,\"transition_ms\":%u,\"pause_flywheel_ms\":%u,"
        "\"reduced_motion\":%s,\"monitors\":[",
        BP_HOST_ABI_VERSION, GetCurrentProcessId(),
        (unsigned long long)bp_win_process_start_us(GetCurrentProcess()), (unsigned long long)up_ms,
        daemon->mode, bp_win_mode_name(daemon->mode), esc_target, esc_disp,
        paused ? "true" : "false", daemon->manual_paused ? "true" : "false",
        daemon->fps_limit, daemon->render_scale, mons.count,
        daemon->tray_enabled ? "true" : "false", daemon->tray_enabled ? "true" : "false",
        bp_win_tr_name(daemon->transition.kind), daemon->transition.kind,
        daemon->transition.duration_ms, daemon->transition.flywheel_ms,
        bp_host_prefers_reduced_motion() ? "true" : "false");
    size_t used = (n > 0 && (size_t)n < cap) ? (size_t)n : (cap ? cap - 1u : 0u);
    for (int i = 0; i < mons.count && used + 128u < cap; i++) {
        char en[256], ed[256];
        bp_win_json_escape(en, sizeof(en), mons.items[i].name);
        bp_win_json_escape(ed, sizeof(ed), mons.items[i].display_id);
        int m = snprintf(out + used, cap - used, "%s{\"index\":%d,\"width\":%d,\"height\":%d,\"name\":\"%s\",\"display_id\":\"%s\"}",
            i ? "," : "", mons.items[i].index, mons.items[i].width, mons.items[i].height, en, ed);
        if (m > 0 && used + (size_t)m < cap) used += (size_t)m;
    }
    if (used + 3u < cap) { out[used++] = ']'; out[used++] = '}'; out[used] = '\0'; }
}

void bp_win_format_metrics_json(BpWinDaemon *daemon, char *out, size_t cap) {
    PROCESS_MEMORY_COUNTERS pmc = { .cb = sizeof(pmc) };
    GetProcessMemoryInfo(GetCurrentProcess(), &pmc, sizeof(pmc));
    uint64_t now_us = bp_win_now_us();
    uint64_t up_ms = (daemon->start_us && now_us >= daemon->start_us) ? (now_us - daemon->start_us) / 1000ULL : 0ULL;
    uint64_t avg_us = daemon->frames ? daemon->render_us / daemon->frames : 0ULL;
    bool paused = daemon->manual_paused ||
        (daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode())) ||
        (daemon->pause_fs && bp_host_is_fullscreen_active());
    snprintf(out, cap,
        "{\"uptime_ms\":%llu,\"frame_count\":%llu,\"gpu_frame_us\":%llu,\"frames\":%llu,\"render_us\":%llu,"
        "\"active_displays\":%d,\"paused\":%s,\"rss_bytes\":%llu,\"last_switch_ms\":%u}",
        (unsigned long long)up_ms, (unsigned long long)daemon->frames, (unsigned long long)avg_us,
        (unsigned long long)daemon->frames, (unsigned long long)daemon->render_us,
        daemon->display_count, paused ? "true" : "false",
        (unsigned long long)pmc.WorkingSetSize, daemon->last_switch_ms);
}
