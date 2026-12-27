#include "bp_win_private.h"
#include "bp_win_util.h"
#include <ctype.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

static bool bp_fx_delim(char c) {
    return c == '\0' || c == ',' || c == '}' || isspace((unsigned char)c);
}

static float bp_fx_number(const char *json, const char *key, float fallback, bool *found) {
    const char *p = bp_json_value(json, key);
    if (!p) { *found = false; return fallback; }
    while (isspace((unsigned char)*p)) p++;
    char *end = NULL;
    double v = strtod(p, &end);
    if (end == p || !bp_fx_delim(*end) || !isfinite(v)) { *found = false; return fallback; }
    *found = true;
    return (float)v;
}

static float bp_fx_clampf(float v, float lo, float hi, float def) {
    return !isfinite(v) ? def : (v < lo ? lo : (v > hi ? hi : v));
}

static float bp_fx_parse_mode(const char *json, float fallback) {
    static const char *const kNames[31] = { "none", "ascii", "halftone", "bayer_dither", "retro_quantize",
        "braille_led", "halftone_cmyk", "blue_noise_dither", "pixel_art", "matrix_rain", "duotone",
        "posterize", "ink_sobel", "thermal", "gaussian_blur", "frosted_glass", "tilt_shift", "radial_blur",
        "bloom", "halation", "orton_glow", "liquid_refraction", "kaleidoscope", "vhs", "glitch",
        "living", "water", "sunbeams", "breeze", "particles", "twinkle" };
    char s[32];
    if (bp_json_string(json, "mode", s, sizeof(s)) || bp_json_string(json, "primary_mode", s, sizeof(s))) {
        for (int i = 0; i < 31; i++) if (!_stricmp(s, kNames[i])) return (float)i;
        if (!_stricmp(s, "half_tone")) return 2.0f;
        if (!_stricmp(s, "dither") || !_stricmp(s, "bayer") || !_stricmp(s, "bayerdither")) return 3.0f;
        if (!_stricmp(s, "quantize") || !_stricmp(s, "retro") || !_stricmp(s, "retroquantize")) return 4.0f;
        if (!_stricmp(s, "mosaic") || !_stricmp(s, "pixel")) return 8.0f;
        if (!_stricmp(s, "matrix")) return 9.0f;
    }
    bool f = false;
    float v = bp_fx_number(json, "primary_mode", fallback, &f);
    if (f) return bp_fx_clampf(v, 0.0f, 99.0f, fallback);
    v = bp_fx_number(json, "mode", fallback, &f);
    return f ? bp_fx_clampf(v, 0.0f, 99.0f, fallback) : fallback;
}

static float bp_fx_parse_palette(const char *json, float fallback) {
    char s[32];
    if (bp_json_string(json, "palette", s, sizeof(s)) || bp_json_string(json, "palette_id", s, sizeof(s))) {
        if (!_stricmp(s, "1bit") || !_stricmp(s, "1-bit") || !_stricmp(s, "onebit") || !_stricmp(s, "one_bit") || !_stricmp(s, "mono")) return 1.0f;
        if (!_stricmp(s, "gameboy") || !_stricmp(s, "game_boy") || !_stricmp(s, "gb")) return 2.0f;
        if (!_stricmp(s, "cga")) return 3.0f;
        if (!_stricmp(s, "pico8") || !_stricmp(s, "pico-8") || !_stricmp(s, "pico_8")) return 4.0f;
        if (!_stricmp(s, "c64") || !_stricmp(s, "commodore64")) return 5.0f;
        if (!_stricmp(s, "custom")) return 6.0f;
        if (!_stricmp(s, "original")) return 0.0f;
    }
    bool f = false;
    float v = bp_fx_number(json, "palette_id", fallback, &f);
    if (f) return bp_fx_clampf(v, 0.0f, 6.0f, fallback);
    v = bp_fx_number(json, "palette", fallback, &f);
    return f ? bp_fx_clampf(v, 0.0f, 6.0f, fallback) : fallback;
}

static void bp_fx_init_v2(float v[64]) {
    memset(v, 0, 256u);
    static const float c0_3[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    memcpy(v, c0_3, sizeof(c0_3));
    v[22] = 0.5f; v[27] = 6.0f; v[30] = 5.0f; v[33] = 8.0f; v[34] = 1.0f;
    v[36] = 0.055f; v[37] = 0.09f; v[38] = 0.18f; v[39] = 0.18f;
    v[40] = 0.95f; v[41] = 0.64f; v[42] = 0.34f; v[47] = 1.0f;
    v[48] = 1.0f; v[49] = 0.28f; v[50] = 0.08f; v[51] = 0.42f;
    v[59] = 0.5f; v[60] = 0.5f; v[61] = 0.5f; v[62] = 0.5f;
}

uint8_t *bp_json_fx(const char *json, const uint8_t *base, size_t base_len, size_t *out_len, bool *found, bool *invalid) {
    *out_len = 0; *found = false; *invalid = false;
    const char *obj = bp_json_value(json, "fx");
    if (!obj) return NULL;
    while (isspace((unsigned char)*obj)) obj++;
    if (!strncmp(obj, "null", 4) && bp_fx_delim(obj[4])) return NULL;
    if (*obj != '{') { *invalid = true; return NULL; }
    size_t obj_len = 0;
    char *fx_json = bp_json_raw_object(json, "fx", &obj_len);
    if (!fx_json) { *invalid = true; return NULL; }
    float vals[64];
    bp_fx_init_v2(vals);
    if (base && (base_len == 64u || base_len == 256u)) memcpy(vals, base, base_len);
    vals[0] = bp_fx_parse_mode(fx_json, vals[0]);
    vals[4] = bp_fx_parse_palette(fx_json, vals[4]);
    bool f = false, v2 = (base_len == 256u && vals[35] >= 0.5f) || vals[0] >= 30.5f;
    float v = 0.0f;
    v = bp_fx_number(fx_json, "density", vals[1], &f); if (f) vals[1] = bp_fx_clampf(v, 16.0f, 128.0f, vals[1]);
    v = bp_fx_number(fx_json, "scale", vals[2], &f); if (f) vals[2] = bp_fx_clampf(v, 0.25f, 2.0f, vals[2]);
    v = bp_fx_number(fx_json, "bayer_size", vals[3], &f);
    if (f) vals[3] = (!isfinite(v) || v <= 2.5f) ? 2.0f : (v <= 6.0f ? 4.0f : 8.0f);
    v = bp_fx_number(fx_json, "crt_amount", vals[5], &f); if (!f) v = bp_fx_number(fx_json, "crt", vals[5], &f);
    if (f) vals[5] = bp_fx_clampf(v, 0.0f, 1.0f, vals[5]);
    v = bp_fx_number(fx_json, "chroma_amount", vals[6], &f); if (!f) v = bp_fx_number(fx_json, "chromatic", vals[6], &f);
    if (f) vals[6] = bp_fx_clampf(v, 0.0f, 1.0f, vals[6]);
    v = bp_fx_number(fx_json, "grain_amount", vals[7], &f); if (!f) v = bp_fx_number(fx_json, "grain", vals[7], &f);
    if (f) vals[7] = bp_fx_clampf(v, 0.0f, 1.0f, vals[7]);
    const char *sk = bp_json_value(fx_json, "split_enabled") ? "split_enabled" : (bp_json_value(fx_json, "split") ? "split" : NULL);
    if (sk) {
        bool sb = false;
        if (!bp_json_bool(fx_json, sk, &sb)) { free(fx_json); *invalid = true; return NULL; }
        vals[8] = sb ? 1.0f : 0.0f;
    }
    v = bp_fx_number(fx_json, "split_pos", vals[9], &f); if (f) vals[9] = bp_fx_clampf(v, 0.0f, 1.0f, vals[9]);
    v = bp_fx_number(fx_json, "color_mix", vals[10], &f); if (f) vals[10] = bp_fx_clampf(v, 0.0f, 1.0f, vals[10]);
    v = bp_fx_number(fx_json, "contrast", vals[11], &f); if (f) vals[11] = bp_fx_clampf(v, 0.5f, 2.0f, vals[11]);
    v = bp_fx_number(fx_json, "tint_r", vals[12], &f); if (f) vals[12] = bp_fx_clampf(v, 0.0f, 1.0f, vals[12]);
    v = bp_fx_number(fx_json, "tint_g", vals[13], &f); if (f) vals[13] = bp_fx_clampf(v, 0.0f, 1.0f, vals[13]);
    v = bp_fx_number(fx_json, "tint_b", vals[14], &f); if (f) vals[14] = bp_fx_clampf(v, 0.0f, 1.0f, vals[14]);
    bool bg = false;
    v = bp_fx_number(fx_json, "bloom", vals[16], &f); if (f) { vals[16] = bp_fx_clampf(v, 0.0f, 1.0f, vals[16]); bg = v2 = true; }
    v = bp_fx_number(fx_json, "glitch", vals[17], &f); if (f) { vals[17] = bp_fx_clampf(v, 0.0f, 1.0f, vals[17]); bg = v2 = true; }
    if (bg) vals[15] = floorf(vals[16] * 255.0f) + floorf(vals[17] * 255.0f) * 256.0f;
    v = bp_fx_number(fx_json, "vignette", vals[18], &f); if (f) { vals[18] = bp_fx_clampf(v, 0.0f, 1.0f, vals[18]); v2 = true; }
    v = bp_fx_number(fx_json, "speed", vals[34], &f); if (f) { vals[34] = vals[47] = bp_fx_clampf(v, 0.1f, 4.0f, vals[34]); v2 = true; }
    bool mod = vals[0] >= 30.5f;
    v = bp_fx_number(fx_json, "motion", vals[43], &f);
    if (f) { vals[43] = bp_fx_clampf(v, 0.0f, 1.0f, vals[43]); if (mod) vals[58] = vals[43]; v2 = true; }
    v = bp_fx_number(fx_json, "param_a", vals[59], &f); if (f && mod) { vals[59] = bp_fx_clampf(v, 0.0f, 1.0f, vals[59]); v2 = true; }
    v = bp_fx_number(fx_json, "param_b", vals[60], &f); if (f && mod) { vals[60] = bp_fx_clampf(v, 0.0f, 1.0f, vals[60]); v2 = true; }
    v = bp_fx_number(fx_json, "param_c", vals[61], &f); if (f && mod) { vals[61] = bp_fx_clampf(v, 0.0f, 1.0f, vals[61]); v2 = true; }
    if (v2) vals[35] = 1.0f;
    uint8_t *bytes = (uint8_t *)malloc(256u);
    free(fx_json);
    if (!bytes) { *invalid = true; return NULL; }
    memcpy(bytes, vals, 256u); *out_len = 256u; *found = true; return bytes;
}

static bool bp_json_web_target(const char *target) {
    size_t n = strlen(target);
    return (n >= 5 && !_stricmp(target + n - 5, ".html")) ||
        (n >= 4 && !_stricmp(target + n - 4, ".htm")) ||
        !_strnicmp(target, "https://", 8) || !_strnicmp(target, "http://", 7);
}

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
    if (!bp_json_string(json, "target", cfg->active_target, sizeof(cfg->active_target)) ||
        !cfg->active_target[0] ||
        (bp_json_value(json, "display") &&
         (!bp_json_string(json, "display", cfg->target_display, 128) || !cfg->target_display[0])) ||
        (bp_json_value(json, "mode") && (!bp_json_string(json, "mode", mode, 16) || !mode[0])) ||
        (bp_json_value(json, "scale") && !bp_json_string(json, "scale", scale, sizeof(scale))) ||
        !bp_optional_bool(json, "muted", &cfg->muted) ||
        !bp_optional_bool(json, "pause_fs", &cfg->pause_fs) ||
        !bp_optional_bool(json, "pause_bat", &cfg->pause_bat) ||
        !bp_win_json_uint_token(bp_json_value(json, "fps")) ||
        !bp_win_json_uint_token(bp_json_value(json, "volume"))) {
        return BP_ERR_INVALID_ARG;
    }
    if (!_stricmp(scale, "fill")) cfg->scale_mode = BP_SCALE_FILL;
    else if (!_stricmp(scale, "fit")) cfg->scale_mode = BP_SCALE_FIT;
    else if (!_stricmp(scale, "stretch")) cfg->scale_mode = BP_SCALE_STRETCH;
    else return BP_ERR_INVALID_ARG;
    int64_t fps = bp_json_int(json, "fps", 60), vol = bp_json_int(json, "volume", 50);
    if (fps < 15 || fps > 120 || vol < 0 || vol > 100) return BP_ERR_INVALID_ARG;
    cfg->fps_limit = (int32_t)fps;
    cfg->volume = (int32_t)vol;
    cfg->render_scale = 1.0f;
    const char *rs = bp_json_value(json, "render_scale");
    cfg->auto_scale = !rs;
    if (rs) {
        char *end = NULL;
        cfg->render_scale = strtof(rs, &end);
        if (end == rs || !isfinite(cfg->render_scale) ||
            cfg->render_scale < 0.5f || cfg->render_scale > 1.0f) {
            return BP_ERR_INVALID_ARG;
        }
        while (isspace((unsigned char)*end)) end++;
        if (*end != ',' && *end != '}') return BP_ERR_INVALID_ARG;
    }
    BpErr err = bp_win_json_policy(cfg, json, true);
    if (err != BP_OK) return err;
    bool found = false, invalid = false, has_fx = false;
    cfg->params = bp_json_bytes(json, &cfg->params_len, &found, &invalid);
    err = bp_win_json_fx_fields(json, NULL, 0, &cfg->fx_source, &cfg->fx_len,
        &cfg->fx_params, &cfg->fx_params_len, &has_fx);
    if (err != BP_OK) return err;
    if (invalid || (has_fx && !cfg->fx_len) || (bp_json_value(json, "fx_hlsl") && !cfg->fx_len)) {
        return BP_ERR_INVALID_ARG;
    }
    const char *key = bp_json_value(json, "hlsl") ? "hlsl" : "msl";
    if (bp_json_value(json, key)) {
        char *src = (char *)malloc(BP_IPC_MAX_FRAME_BYTES);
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
        size_t len = 0;
        char *obj = bp_json_raw_object(json, "params", &len);
        if (!obj) return BP_ERR_INVALID_ARG;
        if (web) { cfg->params = (uint8_t *)obj; cfg->params_len = len; }
        else free(obj);
    }
    return BP_OK;
}

BpErr bp_win_json_apply(BpWinDaemon *daemon, const char *json) {
    BpWinDaemon cfg = {0};
    cfg.transition = daemon->transition;
    cfg.tray_enabled = daemon->tray_enabled;
    char mode[16] = "";
    BpErr err = bp_parse_apply(json, &cfg, mode);
    uint64_t started = bp_win_now_us();
    if (err == BP_OK) err = bp_win_apply_candidate(daemon, &cfg, mode);
    if (err == BP_OK) {
        bp_free_inputs(daemon);
        daemon->shader_source = cfg.shader_source;
        daemon->shader_len = cfg.shader_len;
        cfg.shader_source = NULL;
        daemon->params = cfg.params;
        daemon->params_len = cfg.params_len;
        cfg.params = NULL;
        daemon->fx_source = cfg.fx_source;
        daemon->fx_len = cfg.fx_len;
        cfg.fx_source = NULL;
        daemon->fx_params = cfg.fx_params;
        daemon->fx_params_len = cfg.fx_params_len;
        cfg.fx_params = NULL;
        bp_win_copy_cstr(daemon->active_target, sizeof(daemon->active_target), cfg.active_target);
        bp_win_copy_cstr(daemon->target_display, sizeof(daemon->target_display), cfg.target_display);
        daemon->scale_mode = cfg.scale_mode;
        daemon->fps_limit = cfg.fps_limit;
        daemon->volume = cfg.volume;
        daemon->auto_scale = cfg.auto_scale;
        daemon->render_scale = cfg.auto_scale ? daemon->displays[0].render_scale : cfg.render_scale;
        daemon->muted = cfg.muted;
        daemon->pause_fs = cfg.pause_fs;
        daemon->pause_bat = cfg.pause_bat;
        daemon->last_switch_ms = (uint32_t)((bp_win_now_us() - started) / 1000u);
        bp_win_daemon_refresh_pause(daemon);
    }
    bp_free_inputs(&cfg);
    return err;
}
