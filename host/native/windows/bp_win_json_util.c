#include "bp_win_private.h"

#include <ctype.h>
#include <math.h>
#include <psapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

const char *bp_json_value(const char *json, const char *key) {
    size_t key_len = strlen(key);
    int depth = 0, arr = 0;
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
            if (depth == 1 && arr == 0 && expect_key) {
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
            if (depth == 1 && arr == 0) expect_key = true;
        } else if (c == '}') {
            if (depth > 0) depth--;
            expect_key = false;
        } else if (c == '[') {
            arr++;
            expect_key = false;
        } else if (c == ']') {
            if (arr > 0) arr--;
            expect_key = false;
        } else if (c == ',' && depth == 1 && arr == 0) {
            expect_key = true;
        }
    }
    return NULL;
}

static bool bp_json_hex4(const char **pp, uint32_t *out) {
    const char *p = *pp;
    uint32_t v = 0;
    for (int i = 0; i < 4; i++) {
        unsigned char c = (unsigned char)p[i];
        if (!isxdigit(c)) return false;
        v = v * 16u + (uint32_t)(isdigit(c) ? c - '0' : tolower(c) - 'a' + 10);
    }
    *pp = p + 4;
    *out = v;
    return true;
}

bool bp_json_string(const char *json, const char *key, char *out, size_t cap) {
    const char *p = bp_json_value(json, key);
    if (!p || !out || !cap) return false;
    while (isspace((unsigned char)*p)) p++;
    if (*p++ != '"') return false;
    size_t n = 0;
    while (*p && *p != '"') {
        unsigned char ch = (unsigned char)*p++;
        if (ch == '\\') {
            if (!*p) return false;
            ch = (unsigned char)*p++;
            switch (ch) {
            case 'n': ch = '\n'; break;
            case 'r': ch = '\r'; break;
            case 't': ch = '\t'; break;
            case 'b': ch = '\b'; break;
            case 'f': ch = '\f'; break;
            case '"': case '\\': case '/': break;
            case 'u': {
                uint32_t cp = 0;
                if (!bp_json_hex4(&p, &cp) || cp == 0) return false;
                if (cp >= 0xd800u && cp <= 0xdbffu) {
                    uint32_t lo = 0;
                    if (p[0] != '\\' || p[1] != 'u') return false;
                    p += 2;
                    if (!bp_json_hex4(&p, &lo) || lo < 0xdc00u || lo > 0xdfffu) return false;
                    cp = 0x10000u + (((cp - 0xd800u) << 10) | (lo - 0xdc00u));
                } else if (cp >= 0xdc00u && cp <= 0xdfffu) {
                    return false;
                }
                if (cp < 0x80u) {
                    if (n + 1u >= cap) return false;
                    out[n++] = (char)cp;
                } else if (cp < 0x800u) {
                    if (n + 2u >= cap) return false;
                    out[n++] = (char)(0xc0u | (cp >> 6)); out[n++] = (char)(0x80u | (cp & 0x3fu));
                } else if (cp < 0x10000u) {
                    if (n + 3u >= cap) return false;
                    out[n++] = (char)(0xe0u | (cp >> 12)); out[n++] = (char)(0x80u | ((cp >> 6) & 0x3fu));
                    out[n++] = (char)(0x80u | (cp & 0x3fu));
                } else {
                    if (n + 4u >= cap) return false;
                    out[n++] = (char)(0xf0u | (cp >> 18)); out[n++] = (char)(0x80u | ((cp >> 12) & 0x3fu));
                    out[n++] = (char)(0x80u | ((cp >> 6) & 0x3fu)); out[n++] = (char)(0x80u | (cp & 0x3fu));
                }
                continue;
            }
            default: return false;
            }
        }
        if (n + 1u >= cap) return false;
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

bool bp_json_scale(const char *json, int32_t *out) {
    char scale[16];
    if (!bp_json_string(json, "scale", scale, sizeof(scale))) return false;
    if (!_stricmp(scale, "fill")) *out = BP_SCALE_FILL;
    else if (!_stricmp(scale, "fit")) *out = BP_SCALE_FIT;
    else if (!_stricmp(scale, "stretch")) *out = BP_SCALE_STRETCH;
    else return false;
    return true;
}

static const char *bp_win_tr_name(uint32_t kind) {
    return kind == BP_TRANSITION_DEW ? "dew" : kind == BP_TRANSITION_WIPE ? "wipe" :
        kind == BP_TRANSITION_BAYER ? "bayer" : "none";
}

static bool bp_win_daemon_is_paused(BpWinDaemon *daemon) {
    if (daemon->need_policy && (daemon->policy_due_us == 0 || bp_win_now_us() >= daemon->policy_due_us)) {
        daemon->need_policy = false;
        daemon->policy_due_us = 0;
        bp_win_daemon_refresh_pause(daemon);
    }
    if (daemon->display_count > 0) {
        for (int i = 0; i < daemon->display_count; i++) {
            if (!daemon->displays[i].paused) return false;
        }
        return true;
    }
    return daemon->manual_paused ||
        (daemon->pause_bat && (bp_host_is_on_battery() || bp_host_is_low_power_mode())) ||
        (daemon->pause_fs && bp_host_is_fullscreen_active());
}

void bp_win_format_status_json(BpWinDaemon *daemon, char *out, size_t cap) {
    bool paused = bp_win_daemon_is_paused(daemon);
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
    if (n < 0 || (size_t)n + 3u > cap) {
        if (cap >= 3u) memcpy(out, "{}", 3u);
        else if (cap) out[0] = '\0';
        return;
    }
    size_t used = (size_t)n;
    for (int i = 0; i < mons.count && used + 128u < cap; i++) {
        char en[256], ed[256];
        bp_win_json_escape(en, sizeof(en), mons.items[i].name);
        bp_win_json_escape(ed, sizeof(ed), mons.items[i].display_id);
        int m = snprintf(out + used, cap - used - 2u, "%s{\"index\":%d,\"width\":%d,\"height\":%d,\"name\":\"%s\",\"display_id\":\"%s\"}",
            i ? "," : "", mons.items[i].index, mons.items[i].width, mons.items[i].height, en, ed);
        if (m > 0 && used + (size_t)m + 3u <= cap) used += (size_t)m;
        else break;
    }
    out[used++] = ']'; out[used++] = '}'; out[used] = '\0';
}

void bp_win_format_metrics_json(BpWinDaemon *daemon, char *out, size_t cap) {
    PROCESS_MEMORY_COUNTERS pmc = { .cb = sizeof(pmc) };
    GetProcessMemoryInfo(GetCurrentProcess(), &pmc, sizeof(pmc));
    uint64_t now_us = bp_win_now_us();
    uint64_t up_ms = (daemon->start_us && now_us >= daemon->start_us) ? (now_us - daemon->start_us) / 1000ULL : 0ULL;
    uint64_t avg_us = daemon->frames ? daemon->render_us / daemon->frames : 0ULL;
    bool paused = bp_win_daemon_is_paused(daemon);
    snprintf(out, cap,
        "{\"uptime_ms\":%llu,\"frame_count\":%llu,\"gpu_frame_us\":%llu,\"frames\":%llu,\"render_us\":%llu,"
        "\"active_displays\":%d,\"paused\":%s,\"rss_bytes\":%llu,\"last_switch_ms\":%u}",
        (unsigned long long)up_ms, (unsigned long long)daemon->frames, (unsigned long long)avg_us,
        (unsigned long long)daemon->frames, (unsigned long long)daemon->render_us,
        daemon->display_count, paused ? "true" : "false",
        (unsigned long long)pmc.WorkingSetSize, daemon->last_switch_ms);
}
