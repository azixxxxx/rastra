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
    return out;
}

static float bp_fx_clampf(float v, float lo, float hi, float def) {
    return !isfinite(v) ? def : (v < lo ? lo : (v > hi ? hi : v));
}

static float bp_fx_parse_mode_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return bp_fx_clampf([obj floatValue], 0.0f, 30.0f, fallback);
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
    if (!strcmp(u, "quantize") || !strcmp(u, "retro")) return 4.0f;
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
    if ([obj isKindOfClass:[NSNumber class]]) return bp_fx_clampf([obj floatValue], 0.0f, 6.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    if ([s isEqualToString:@"1bit"] || [s isEqualToString:@"1-bit"]
        || [s isEqualToString:@"one_bit"] || [s isEqualToString:@"mono"]) return 1.0f;
    if ([s isEqualToString:@"gameboy"] || [s isEqualToString:@"gb"]) return 2.0f;
    if ([s isEqualToString:@"cga"]) return 3.0f;
    if ([s isEqualToString:@"pico8"] || [s isEqualToString:@"pico-8"]) return 4.0f;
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
    float *v = out.v;
    if (obj[@"mode"]) v[0] = bp_fx_parse_mode_val(obj[@"mode"], v[0]);
    if (obj[@"primary_mode"]) v[0] = bp_fx_parse_mode_val(obj[@"primary_mode"], v[0]);
    if ([obj[@"density"] isKindOfClass:[NSNumber class]]) v[1] = bp_fx_clampf([obj[@"density"] floatValue], 16, 128, v[1]);
    if ([obj[@"scale"] isKindOfClass:[NSNumber class]]) v[2] = bp_fx_clampf([obj[@"scale"] floatValue], 0.25f, 2, v[2]);
    if ([obj[@"bayer_size"] isKindOfClass:[NSNumber class]]) {
        float b = [obj[@"bayer_size"] floatValue];
        v[3] = (!isfinite(b) || b <= 2.5f) ? 2.0f : (b <= 6.0f ? 4.0f : 8.0f);
    }
    if (obj[@"palette"]) v[4] = bp_fx_parse_palette_val(obj[@"palette"], v[4]);
    if (obj[@"palette_id"]) v[4] = bp_fx_parse_palette_val(obj[@"palette_id"], v[4]);
    if ([obj[@"crt"] isKindOfClass:[NSNumber class]]) v[5] = bp_fx_clampf([obj[@"crt"] floatValue], 0, 1, v[5]);
    if ([obj[@"chromatic"] isKindOfClass:[NSNumber class]]) v[6] = bp_fx_clampf([obj[@"chromatic"] floatValue], 0, 1, v[6]);
    if ([obj[@"grain"] isKindOfClass:[NSNumber class]]) v[7] = bp_fx_clampf([obj[@"grain"] floatValue], 0, 1, v[7]);
    if (obj[@"split_enabled"] && obj[@"split_enabled"] != [NSNull null]) {
        if (CFGetTypeID((__bridge CFTypeRef)obj[@"split_enabled"]) != CFBooleanGetTypeID()) return BP_ERR_INVALID_ARG;
        v[8] = [obj[@"split_enabled"] boolValue] ? 1.0f : 0.0f;
    }
    if ([obj[@"split_pos"] isKindOfClass:[NSNumber class]]) v[9] = bp_fx_clampf([obj[@"split_pos"] floatValue], 0, 1, v[9]);
    if ([obj[@"color_mix"] isKindOfClass:[NSNumber class]]) v[10] = bp_fx_clampf([obj[@"color_mix"] floatValue], 0, 1, v[10]);
    if ([obj[@"contrast"] isKindOfClass:[NSNumber class]]) v[11] = bp_fx_clampf([obj[@"contrast"] floatValue], 0.5f, 2, v[11]);
    if ([obj[@"tint_r"] isKindOfClass:[NSNumber class]]) v[12] = bp_fx_clampf([obj[@"tint_r"] floatValue], 0, 1, v[12]);
    if ([obj[@"tint_g"] isKindOfClass:[NSNumber class]]) v[13] = bp_fx_clampf([obj[@"tint_g"] floatValue], 0, 1, v[13]);
    if ([obj[@"tint_b"] isKindOfClass:[NSNumber class]]) v[14] = bp_fx_clampf([obj[@"tint_b"] floatValue], 0, 1, v[14]);
    *out_params = [NSData dataWithBytes:&out length:BP_FX_PARAMS_V2_BYTES];
    return BP_OK;
}
