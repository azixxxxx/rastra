#include "bp_mac_util.h"
#include <math.h>
#include <string.h>

#define BP_FX_PARAMS_V1_BYTES 64u
#define BP_FX_PARAMS_V2_BYTES 256u

bool bp_mac_fx_has_any_effect(BpMacFxState *fx) {
    return bp_mac_fx_is_active(fx);
}

bool bp_mac_fx_is_static_grain(BpMacFxState *fx) {
    return bp_mac_fx_is_animated(fx);
}

static BpFxParams bp_fx_query_defaults(void) {
    BpFxParams out;
    memset(&out, 0, sizeof(out));
    const float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    memcpy(out.v, v, BP_FX_PARAMS_V1_BYTES);
    out.v[22] = 0.5f; out.v[27] = 6.0f; out.v[30] = 5.0f; out.v[33] = 8.0f; out.v[34] = 1.0f;
    out.v[36] = 0.055f; out.v[37] = 0.09f; out.v[38] = 0.18f; out.v[39] = 0.18f;
    out.v[40] = 0.95f; out.v[41] = 0.64f; out.v[42] = 0.34f; out.v[47] = 1.0f;
    out.v[48] = 1.0f; out.v[49] = 0.28f; out.v[50] = 0.08f; out.v[51] = 0.42f;
    out.v[59] = 0.5f; out.v[60] = 0.5f; out.v[61] = 0.5f; out.v[62] = 0.5f;
    return out;
}

static float bp_fx_clampf(float v, float lo, float hi, float def) {
    return !isfinite(v) ? def : (v < lo ? lo : (v > hi ? hi : v));
}

static bool bp_fx_num(id obj, float *out) {
    if (!obj || ![obj isKindOfClass:[NSNumber class]]
        || CFGetTypeID((__bridge CFTypeRef)obj) == CFBooleanGetTypeID()) return false;
    float f = [(NSNumber *)obj floatValue];
    if (!isfinite(f)) return false;
    *out = f;
    return true;
}

static float bp_fx_parse_mode_val(id obj, float fallback) {
    float num = 0.0f;
    if (bp_fx_num(obj, &num)) return bp_fx_clampf(num, 0.0f, 99.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    static const char *kNames[31] = { "none", "ascii", "halftone", "bayer_dither", "retro_quantize",
        "braille_led", "halftone_cmyk", "blue_noise_dither", "pixel_art", "matrix_rain", "duotone",
        "posterize", "ink_sobel", "thermal", "gaussian_blur", "frosted_glass", "tilt_shift", "radial_blur",
        "bloom", "halation", "orton_glow", "liquid_refraction", "kaleidoscope", "vhs", "glitch",
        "living", "water", "sunbeams", "breeze", "particles", "twinkle" };
    const char *u = s.UTF8String;
    for (int i = 0; i < 31; i++) if (!strcmp(u, kNames[i])) return (float)i;
    if (!strcmp(u, "half_tone")) return 2.0f;
    if (!strcmp(u, "dither") || !strcmp(u, "bayer") || !strcmp(u, "bayerdither")) return 3.0f;
    if (!strcmp(u, "quantize") || !strcmp(u, "retro") || !strcmp(u, "retroquantize")) return 4.0f;
    if (!strcmp(u, "led")) return 5.0f;
    if (!strcmp(u, "cmyk")) return 6.0f;
    if (!strcmp(u, "blue_noise")) return 7.0f;
    if (!strcmp(u, "mosaic") || !strcmp(u, "pixel")) return 8.0f;
    if (!strcmp(u, "matrix")) return 9.0f;
    if (!strcmp(u, "ink") || !strcmp(u, "sobel")) return 12.0f;
    if (!strcmp(u, "blur") || !strcmp(u, "gauss")) return 14.0f;
    if (!strcmp(u, "frost")) return 15.0f;
    if (!strcmp(u, "orton")) return 20.0f;
    if (!strcmp(u, "liquid")) return 21.0f;
    if (!strcmp(u, "living_photo")) return 25.0f;
    if (!strcmp(u, "water_flow")) return 26.0f;
    if (!strcmp(u, "god_rays") || !strcmp(u, "rays")) return 27.0f;
    if (!strcmp(u, "wind")) return 28.0f;
    if (!strcmp(u, "dust") || !strcmp(u, "embers")) return 29.0f;
    if (!strcmp(u, "stars") || !strcmp(u, "shimmer")) return 30.0f;
    return fallback;
}

static float bp_fx_parse_palette_val(id obj, float fallback) {
    float num = 0.0f;
    if (bp_fx_num(obj, &num)) return bp_fx_clampf(num, 0.0f, 6.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    if ([s isEqualToString:@"1bit"] || [s isEqualToString:@"1-bit"] || [s isEqualToString:@"onebit"]
        || [s isEqualToString:@"one_bit"] || [s isEqualToString:@"mono"]) return 1.0f;
    if ([s isEqualToString:@"gameboy"] || [s isEqualToString:@"game_boy"] || [s isEqualToString:@"gb"]) return 2.0f;
    if ([s isEqualToString:@"cga"]) return 3.0f;
    if ([s isEqualToString:@"pico8"] || [s isEqualToString:@"pico-8"] || [s isEqualToString:@"pico_8"]) return 4.0f;
    if ([s isEqualToString:@"c64"] || [s isEqualToString:@"commodore64"]) return 5.0f;
    if ([s isEqualToString:@"custom"]) return 6.0f;
    return [s isEqualToString:@"original"] ? 0.0f : fallback;
}

BpErr bp_mac_parse_fx_json_dict(NSDictionary *obj, NSData *base, NSData **out_params) {
    if (!obj || !out_params) return BP_ERR_INVALID_ARG;
    BpFxParams out = bp_fx_query_defaults();
    if (base.length == BP_FX_PARAMS_V1_BYTES || base.length == BP_FX_PARAMS_V2_BYTES) {
        memcpy(out.v, base.bytes, base.length);
    }
    float *v = out.v, f = 0.0f;
    if (obj[@"mode"]) v[0] = bp_fx_parse_mode_val(obj[@"mode"], v[0]);
    if (obj[@"primary_mode"]) v[0] = bp_fx_parse_mode_val(obj[@"primary_mode"], v[0]);
    bool v2 = (base.length == BP_FX_PARAMS_V2_BYTES && isfinite(v[35]) && v[35] >= 0.5f) || v[0] >= 30.5f;
    if (bp_fx_num(obj[@"density"], &f)) v[1] = bp_fx_clampf(f, 16.0f, 128.0f, v[1]);
    if (bp_fx_num(obj[@"scale"], &f)) v[2] = bp_fx_clampf(f, 0.25f, 2.0f, v[2]);
    if (bp_fx_num(obj[@"bayer_size"], &f)) v[3] = (f <= 2.5f) ? 2.0f : (f <= 6.0f ? 4.0f : 8.0f);
    if (obj[@"palette"]) v[4] = bp_fx_parse_palette_val(obj[@"palette"], v[4]);
    if (obj[@"palette_id"]) v[4] = bp_fx_parse_palette_val(obj[@"palette_id"], v[4]);
    if (bp_fx_num(obj[@"crt_amount"] ?: obj[@"crt"], &f)) v[5] = bp_fx_clampf(f, 0.0f, 1.0f, v[5]);
    if (bp_fx_num(obj[@"chroma_amount"] ?: obj[@"chromatic"], &f)) v[6] = bp_fx_clampf(f, 0.0f, 1.0f, v[6]);
    if (bp_fx_num(obj[@"grain_amount"] ?: obj[@"grain"], &f)) v[7] = bp_fx_clampf(f, 0.0f, 1.0f, v[7]);
    id sp = obj[@"split_enabled"] ?: obj[@"split"];
    if (sp && sp != [NSNull null]) {
        if (CFGetTypeID((__bridge CFTypeRef)sp) != CFBooleanGetTypeID()) return BP_ERR_INVALID_ARG;
        v[8] = [sp boolValue] ? 1.0f : 0.0f;
    }
    if (bp_fx_num(obj[@"split_pos"], &f)) v[9] = bp_fx_clampf(f, 0.0f, 1.0f, v[9]);
    if (bp_fx_num(obj[@"color_mix"], &f)) v[10] = bp_fx_clampf(f, 0.0f, 1.0f, v[10]);
    if (bp_fx_num(obj[@"contrast"], &f)) v[11] = bp_fx_clampf(f, 0.5f, 2.0f, v[11]);
    if (bp_fx_num(obj[@"tint_r"], &f)) v[12] = bp_fx_clampf(f, 0.0f, 1.0f, v[12]);
    if (bp_fx_num(obj[@"tint_g"], &f)) v[13] = bp_fx_clampf(f, 0.0f, 1.0f, v[13]);
    if (bp_fx_num(obj[@"tint_b"], &f)) v[14] = bp_fx_clampf(f, 0.0f, 1.0f, v[14]);
    bool bg = false;
    if (bp_fx_num(obj[@"bloom"], &f)) { v[16] = bp_fx_clampf(f, 0.0f, 1.0f, v[16]); bg = v2 = true; }
    if (bp_fx_num(obj[@"glitch"], &f)) { v[17] = bp_fx_clampf(f, 0.0f, 1.0f, v[17]); bg = v2 = true; }
    if (bg) v[15] = floorf(v[16] * 255.0f) + floorf(v[17] * 255.0f) * 256.0f;
    if (bp_fx_num(obj[@"vignette"], &f)) { v[18] = bp_fx_clampf(f, 0.0f, 1.0f, v[18]); v2 = true; }
    if (bp_fx_num(obj[@"speed"], &f)) { v[34] = v[47] = bp_fx_clampf(f, 0.1f, 4.0f, v[34]); v2 = true; }
    bool mod = v[0] >= 30.5f;
    if (bp_fx_num(obj[@"motion"], &f)) { v[43] = bp_fx_clampf(f, 0.0f, 1.0f, v[43]); if (mod) v[58] = v[43]; v2 = true; }
    if (bp_fx_num(obj[@"param_a"], &f) && mod) { v[59] = bp_fx_clampf(f, 0.0f, 1.0f, v[59]); v2 = true; }
    if (bp_fx_num(obj[@"param_b"], &f) && mod) { v[60] = bp_fx_clampf(f, 0.0f, 1.0f, v[60]); v2 = true; }
    if (bp_fx_num(obj[@"param_c"], &f) && mod) { v[61] = bp_fx_clampf(f, 0.0f, 1.0f, v[61]); v2 = true; }
    if (v2) v[35] = 1.0f;
    *out_params = [NSData dataWithBytes:&out length:BP_FX_PARAMS_V2_BYTES];
    return BP_OK;
}
