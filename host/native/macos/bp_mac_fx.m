#include "bp_mac_internal.h"
#import "bp_mac_fx_private.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <objc/runtime.h>
#include <fcntl.h>
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define BP_FX_PARAMS_V1_BYTES 64u
#define BP_FX_PARAMS_V2_BYTES 256u

typedef struct BpFxParamsV2 { float v[64]; } BpFxParamsV2;
_Static_assert(sizeof(BpFxParamsV2) == BP_FX_PARAMS_V2_BYTES, "FxParams v2 must be 256 bytes");
static const char kBpFxParamsV2Key = 0;

static const char *bp_fx_default_msl =
"#include <metal_stdlib>\nusing namespace metal;\n"
"struct Frame { float2 resolution; float time; float dt; float2 mouse; float speed; float pad; };\n"
"struct FxParams { float4 c[16]; };\n"
"vertex float4 fx_vs(uint i [[vertex_id]]) { float2 p = float2(float((i<<1u)&2u), float(i&2u)); return float4(p*2.0-1.0,0,1); }\n"
"fragment float4 fx_fs(float4 pos [[position]], constant Frame &f [[buffer(0)]], constant FxParams &p [[buffer(1)]],\n"
" texture2d<float> source_tex [[texture(0)]], sampler source_samp [[sampler(0)]]) {\n"
" (void)p; return source_tex.sample(source_samp, clamp(pos.xy / f.resolution, float2(0.0), float2(1.0))); }\n";

static uint64_t bp_fx_hash(NSString *source) {
    uint64_t h = 14695981039346656037ULL; const char *p = source.UTF8String; size_t n = strlen(p);
    for (size_t i = 0; i < n; i++) { h ^= (uint8_t)p[i]; h *= 1099511628211ULL; }
    return h;
}

static BpFxParamsV2 bp_fx_v2_defaults(void) {
    BpFxParamsV2 out; memset(&out, 0, sizeof(out));
    const float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    memcpy(out.v, v, BP_FX_PARAMS_V1_BYTES); return out;
}

static BpFxParamsV2 bp_fx_v2_read_locked(BpMacFxState *fx) {
    NSData *stored = objc_getAssociatedObject(fx, &kBpFxParamsV2Key);
    BpFxParamsV2 out = bp_fx_v2_defaults();
    if (stored && stored.length == BP_FX_PARAMS_V2_BYTES) memcpy(&out, stored.bytes, BP_FX_PARAMS_V2_BYTES);
    else memcpy(out.v, fx->_params.v, BP_FX_PARAMS_V1_BYTES);
    return out;
}

static void bp_fx_v2_store_locked(BpMacFxState *fx, const BpFxParamsV2 *p) {
    memcpy(fx->_params.v, p->v, BP_FX_PARAMS_V1_BYTES);
    NSData *d = [NSData dataWithBytes:p length:BP_FX_PARAMS_V2_BYTES];
    objc_setAssociatedObject(fx, &kBpFxParamsV2Key, d, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

static BOOL bp_fx_params_v2_effect(const BpFxParamsV2 *p) {
    const float *v = p->v;
    if (v[0] > 0.5f || v[4] > 0.5f || v[5] > 0.0001f || v[6] > 0.0001f || v[7] > 0.0001f || v[8] >= 0.5f
        || v[15] > 0.5f || fabsf(v[11] - 1.0f) > 0.0001f || fabsf(v[12] - 1.0f) > 0.0001f
        || fabsf(v[13] - 1.0f) > 0.0001f || fabsf(v[14] - 1.0f) > 0.0001f) return YES;
    if (v[35] >= 0.5f) {
        return v[16] > 0.0001f || v[17] > 0.0001f || v[18] > 0.0001f || v[19] > 0.5f || v[20] > 0.0001f
            || v[21] > 0.0001f || v[23] > 0.0001f || v[24] > 0.0001f || v[25] > 0.0001f || v[26] > 0.0001f
            || v[28] > 0.0001f || v[29] > 0.0001f || v[31] > 0.0001f || v[32] > 0.0001f;
    }
    return NO;
}

static id<MTLRenderPipelineState> bp_fx_compile_locked(BpMacFxState *fx, MTLPixelFormat format) {
    NSString *key = [NSString stringWithFormat:@"%016llx-%lu", fx->_hash, (unsigned long)format];
    id<MTLRenderPipelineState> cached = fx->_cache[key];
    if (cached) return cached;
    id<MTLRenderPipelineState> pso = nil;
    @autoreleasepool {
        NSError *error = nil;
        id<MTLLibrary> lib = [fx->_device newLibraryWithSource:fx->_source options:bp_mac_mtl_compile_options() error:&error];
        id<MTLFunction> vs = lib ? [lib newFunctionWithName:@"fx_vs"] : nil;
        id<MTLFunction> fs = lib ? [lib newFunctionWithName:@"fx_fs"] : nil;
        if (!vs || !fs) {
            fprintf(stderr, "rastra: FX MSL compile error: %s\n", error.localizedDescription.UTF8String ?: "missing fx_vs/fx_fs");
            return nil;
        }
        MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
        desc.vertexFunction = vs; desc.fragmentFunction = fs; desc.colorAttachments[0].pixelFormat = format;
        pso = [fx->_device newRenderPipelineStateWithDescriptor:desc error:&error];
        if (!pso) fprintf(stderr, "rastra: FX pipeline error: %s\n", error.localizedDescription.UTF8String ?: "unknown");
    }
    if (pso) fx->_cache[key] = pso;
    return pso;
}

BpMacFxState *bp_mac_fx_create(BpErr *out_err) {
    if (out_err) *out_err = BP_OK;
    BpMacFxState *fx = [[BpMacFxState alloc] init];
    if (!fx->_device || !fx->_sampler) { if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil; }
    return fx;
}

BpErr bp_mac_fx_set_source(BpMacFxState *fx, NSString *source) {
    if (!fx) return BP_ERR_INVALID_ARG;
    NSString *resolved = source.length > 0 ? source : [NSString stringWithUTF8String:bp_fx_default_msl];
    if (!resolved) return BP_ERR_INVALID_ARG;
    BpErr result = BP_OK; os_unfair_lock_lock(&fx->_lock);
    if (![fx->_source isEqualToString:resolved]) {
        NSString *old = fx->_source; fx->_source = resolved; fx->_hash = bp_fx_hash(resolved);
        id<MTLRenderPipelineState> test = bp_fx_compile_locked(fx, MTLPixelFormatBGRA8Unorm);
        if (!test) { fx->_source = old; fx->_hash = old ? bp_fx_hash(old) : 0; result = BP_ERR_COMPILE_FAILED; }
        else {
            NSString *k = [NSString stringWithFormat:@"%016llx-%lu", fx->_hash, (unsigned long)MTLPixelFormatBGRA8Unorm];
            [fx->_cache removeAllObjects]; fx->_cache[k] = test;
        }
    }
    BpFxParamsV2 cur = bp_fx_v2_read_locked(fx);
    fx->_active = fx->_source.length > 0 && fx->_hasParams && bp_fx_params_v2_effect(&cur);
    os_unfair_lock_unlock(&fx->_lock);
    return result;
}

BpErr bp_mac_fx_set_params(BpMacFxState *fx, NSData *params) {
    if (!fx || !params || (params.length != BP_FX_PARAMS_V1_BYTES && params.length != BP_FX_PARAMS_V2_BYTES)) {
        return BP_ERR_INVALID_ARG;
    }
    BpFxParamsV2 v2; memset(&v2, 0, sizeof(v2)); memcpy(&v2, params.bytes, params.length);
    os_unfair_lock_lock(&fx->_lock);
    bp_fx_v2_store_locked(fx, &v2); fx->_hasParams = YES;
    fx->_active = fx->_source.length > 0 && bp_fx_params_v2_effect(&v2);
    os_unfair_lock_unlock(&fx->_lock);
    return BP_OK;
}

bool bp_mac_fx_is_active(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock); bool active = fx->_active; os_unfair_lock_unlock(&fx->_lock); return active;
}

static void bp_fx_draw_pass(BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLRenderPipelineState> pso,
    id<MTLTexture> source, id<MTLTexture> destination, const BpFxParamsV2 *params,
    float time_sec, float dpr, float mouse_x, float mouse_y) {
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = destination;
    rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    BpShaderFrame frame = { (float)destination.width, (float)destination.height, time_sec, dpr, mouse_x, mouse_y, 1.0f, 0.0f };
    [enc setRenderPipelineState:pso];
    [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:params length:sizeof(*params) atIndex:1];
    [enc setFragmentTexture:source atIndex:0];
    [enc setFragmentSamplerState:fx->_sampler atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
}

void bp_mac_fx_encode(BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLTexture> source,
    id<MTLTexture> destination, float time_sec, float dpr, float mouse_x, float mouse_y) {
    if (!fx || !cmd || !source || !destination) return;
    os_unfair_lock_lock(&fx->_lock);
    BOOL active = fx->_active && fx->_source != nil;
    id<MTLRenderPipelineState> pso = active ? bp_fx_compile_locked(fx, destination.pixelFormat) : nil;
    BpFxParamsV2 params = bp_fx_v2_read_locked(fx);
    os_unfair_lock_unlock(&fx->_lock);
    if (!pso) {
        if (source.width == destination.width && source.height == destination.height && source.pixelFormat == destination.pixelFormat) {
            id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
            [blit copyFromTexture:source sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
                       sourceSize:MTLSizeMake(source.width, source.height, 1) toTexture:destination
                 destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)];
            [blit endEncoding]; return;
        }
        BpErr perr = BP_OK; BpMacFxState *pass = bp_mac_fx_create(&perr);
        if (pass && bp_mac_fx_set_source(pass, @"") == BP_OK) {
            os_unfair_lock_lock(&pass->_lock);
            id<MTLRenderPipelineState> ppso = bp_fx_compile_locked(pass, destination.pixelFormat);
            os_unfair_lock_unlock(&pass->_lock);
            if (ppso) bp_fx_draw_pass(pass, cmd, ppso, source, destination, &params, time_sec, dpr, mouse_x, mouse_y);
        }
        return;
    }
    bp_fx_draw_pass(fx, cmd, pso, source, destination, &params, time_sec, dpr, mouse_x, mouse_y);
}

void bp_mac_fx_teardown(BpMacFxState *fx) {
    if (!fx) return;
    os_unfair_lock_lock(&fx->_lock);
    [fx->_cache removeAllObjects]; fx->_source = nil; fx->_active = NO;
    objc_setAssociatedObject(fx, &kBpFxParamsV2Key, nil, OBJC_ASSOCIATION_ASSIGN);
    os_unfair_lock_unlock(&fx->_lock);
}

static float bp_fx_clampf(float v, float lo, float hi, float def) { return !isfinite(v) ? def : (v < lo ? lo : (v > hi ? hi : v)); }

static float bp_fx_parse_mode_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return bp_fx_clampf([obj floatValue], 0.0f, 24.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    static const char *kNames[25] = { "none", "ascii", "halftone", "bayer_dither", "retro_quantize",
        "braille_led", "halftone_cmyk", "blue_noise_dither", "pixel_art", "matrix_rain", "duotone",
        "posterize", "ink_sobel", "thermal", "gaussian_blur", "frosted_glass", "tilt_shift", "radial_blur",
        "bloom", "halation", "orton_glow", "liquid_refraction", "kaleidoscope", "vhs", "glitch" };
    const char *u = s.UTF8String;
    for (int i = 0; i < 25; i++) if (!strcmp(u, kNames[i])) return (float)i;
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
    return fallback;
}

static float bp_fx_parse_palette_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return bp_fx_clampf([obj floatValue], 0.0f, 6.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    if ([s isEqualToString:@"1bit"] || [s isEqualToString:@"1-bit"] || [s isEqualToString:@"one_bit"] || [s isEqualToString:@"mono"]) return 1.0f;
    if ([s isEqualToString:@"gameboy"] || [s isEqualToString:@"gb"]) return 2.0f;
    if ([s isEqualToString:@"cga"]) return 3.0f;
    if ([s isEqualToString:@"pico8"] || [s isEqualToString:@"pico-8"]) return 4.0f;
    if ([s isEqualToString:@"c64"] || [s isEqualToString:@"commodore64"]) return 5.0f;
    if ([s isEqualToString:@"custom"]) return 6.0f;
    return [s isEqualToString:@"original"] ? 0.0f : fallback;
}

BpErr bp_mac_parse_fx_json_dict(NSDictionary *obj, NSData *base, NSData **out_params) {
    if (!obj || !out_params) return BP_ERR_INVALID_ARG;
    BpFxParamsV2 out = bp_fx_v2_defaults();
    if (base.length == BP_FX_PARAMS_V1_BYTES || base.length == BP_FX_PARAMS_V2_BYTES) memcpy(out.v, base.bytes, base.length);
    float *v = out.v;
    if (obj[@"mode"]) v[0] = bp_fx_parse_mode_val(obj[@"mode"], v[0]);
    if (obj[@"primary_mode"]) v[0] = bp_fx_parse_mode_val(obj[@"primary_mode"], v[0]);
    if ([obj[@"density"] isKindOfClass:[NSNumber class]]) v[1] = bp_fx_clampf([obj[@"density"] floatValue], 16, 128, v[1]);
    if ([obj[@"scale"] isKindOfClass:[NSNumber class]]) v[2] = bp_fx_clampf([obj[@"scale"] floatValue], 0.25f, 2, v[2]);
    if ([obj[@"bayer_size"] isKindOfClass:[NSNumber class]]) {
        float b = [obj[@"bayer_size"] floatValue]; v[3] = (!isfinite(b) || b <= 2.5f) ? 2.0f : (b <= 6.0f ? 4.0f : 8.0f);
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

static bool bp_mac_write_png_atomic_fd(const uint8_t *rgba, int32_t width, int32_t height, const char *out_path) {
    size_t row = (size_t)width * 4u;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGDataProviderRef prov = cs ? CGDataProviderCreateWithData(NULL, rgba, row * (size_t)height, NULL) : NULL;
    CGImageRef img = prov ? CGImageCreate((size_t)width, (size_t)height, 8, 32, row, cs,
        kCGImageAlphaLast | kCGBitmapByteOrderDefault, prov, NULL, false, kCGRenderingIntentDefault) : NULL;
    CFMutableDataRef png = img ? CFDataCreateMutable(kCFAllocatorDefault, 0) : NULL;
    CGImageDestinationRef dst = png ? CGImageDestinationCreateWithData(png, (__bridge CFStringRef)UTTypePNG.identifier, 1, NULL) : NULL;
    bool encOk = false;
    if (dst) { CGImageDestinationAddImage(dst, img, NULL); encOk = CGImageDestinationFinalize(dst); CFRelease(dst); }
    if (img) CGImageRelease(img); if (prov) CGDataProviderRelease(prov); if (cs) CGColorSpaceRelease(cs);
    if (!encOk || !png) { if (png) CFRelease(png); return false; }
    size_t plen = strlen(out_path); char *tmpl = (char *)malloc(plen + 16u);
    if (!tmpl) { CFRelease(png); return false; }
    snprintf(tmpl, plen + 16u, "%s.XXXXXX", out_path);
    int fd = mkstemp(tmpl); bool ok = false;
    if (fd >= 0) {
        const uint8_t *p = CFDataGetBytePtr(png); size_t rem = (size_t)CFDataGetLength(png), off = 0; ok = true;
        while (off < rem) { ssize_t w = write(fd, p + off, rem - off); if (w <= 0) { ok = false; break; } off += (size_t)w; }
        if (close(fd) != 0) ok = false;
        if (ok && rename(tmpl, out_path) != 0) ok = false;
        if (!ok) (void)unlink(tmpl);
    }
    free(tmpl); CFRelease(png); return ok;
}

BpErr bp_host_render_image_fx_png(const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    const char *fx_src, size_t fx_len, const uint8_t *fx_params, size_t fx_params_len,
    float time_sec, const char *out_png_path) {
    if (!rgba || width <= 0 || height <= 0 || !out_png_path || out_png_path[0] == '\0') return BP_ERR_INVALID_ARG;
    bool valid_p = fx_params ? (fx_params_len == BP_FX_PARAMS_V1_BYTES || fx_params_len == BP_FX_PARAMS_V2_BYTES) : (fx_params_len == 0u);
    if ((!fx_src && fx_len > 0) || !valid_p) return BP_ERR_INVALID_ARG;
    if ((size_t)width > 16384 || (size_t)height > 16384 || (size_t)width * (size_t)height > 67108864u) return BP_ERR_INVALID_ARG;
    if (rgba_len < (size_t)width * (size_t)height * 4u) return BP_ERR_INVALID_ARG;
    static os_unfair_lock s_fx_lock = OS_UNFAIR_LOCK_INIT; static BpMacFxState *s_fx = nil;
    @autoreleasepool {
        size_t row = (size_t)width * 4u; uint8_t *out = malloc(row * (size_t)height); if (!out) return BP_ERR_INTERNAL;
        os_unfair_lock_lock(&s_fx_lock); BpErr err = BP_OK;
        if (!s_fx) s_fx = bp_mac_fx_create(&err);
        if (!s_fx) { os_unfair_lock_unlock(&s_fx_lock); free(out); return err; }
        NSString *source = fx_len > 0 ? [[NSString alloc] initWithBytes:fx_src length:fx_len encoding:NSUTF8StringEncoding]
            : [NSString stringWithUTF8String:bp_fx_default_msl];
        if (!source) { os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_INVALID_ARG; }
        os_unfair_lock_lock(&s_fx->_lock);
        NSString *oldSrc = s_fx->_source; uint64_t oldHash = s_fx->_hash; BOOL changed = ![oldSrc isEqualToString:source];
        if (changed) { s_fx->_source = source; s_fx->_hash = bp_fx_hash(source); }
        id<MTLRenderPipelineState> okPso = bp_fx_compile_locked(s_fx, MTLPixelFormatRGBA8Unorm);
        if (!okPso) {
            if (changed) { s_fx->_source = oldSrc; s_fx->_hash = oldHash; }
            os_unfair_lock_unlock(&s_fx->_lock); os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_COMPILE_FAILED;
        }
        if (changed) {
            NSString *k = [NSString stringWithFormat:@"%016llx-%lu", s_fx->_hash, (unsigned long)MTLPixelFormatRGBA8Unorm];
            [s_fx->_cache removeAllObjects]; s_fx->_cache[k] = okPso;
        }
        BpFxParamsV2 v2 = bp_fx_v2_defaults();
        if (fx_params) { memset(&v2, 0, sizeof(v2)); memcpy(&v2, fx_params, fx_params_len); s_fx->_hasParams = YES; }
        else s_fx->_hasParams = NO;
        bp_fx_v2_store_locked(s_fx, &v2);
        s_fx->_active = s_fx->_source.length > 0 && s_fx->_hasParams && bp_fx_params_v2_effect(&v2);
        os_unfair_lock_unlock(&s_fx->_lock);
        id<MTLCommandQueue> queue = bp_mac_offscreen_queue(s_fx->_device);
        @autoreleasepool {
            MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
            td.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget; td.storageMode = MTLStorageModeShared;
            id<MTLTexture> src = [s_fx->_device newTextureWithDescriptor:td], dst = [s_fx->_device newTextureWithDescriptor:td];
            if (!src || !dst || !queue) { os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_DEVICE_LOST; }
            [src replaceRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height) mipmapLevel:0 withBytes:rgba bytesPerRow:row];
            id<MTLCommandBuffer> cmd = [queue commandBuffer];
            bp_mac_fx_encode(s_fx, cmd, src, dst, time_sec, 1.0f, 0.5f, 0.5f);
            [cmd commit]; [cmd waitUntilCompleted];
            if (cmd.status != MTLCommandBufferStatusCompleted) { os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_DEVICE_LOST; }
            [dst getBytes:out bytesPerRow:row fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height) mipmapLevel:0];
        }
        os_unfair_lock_unlock(&s_fx_lock);
        bool ok = bp_mac_write_png_atomic_fd(out, width, height, out_png_path); free(out);
        return ok ? BP_OK : BP_ERR_IO;
    }
}
