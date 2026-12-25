#include "bp_mac_internal.h"
#include <fcntl.h>
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

typedef struct BpFxParams { float v[16]; } BpFxParams;
_Static_assert(sizeof(BpFxParams) == 64, "FxParams must be 64 bytes");

static const char *bp_fx_default_msl =
"#include <metal_stdlib>\n"
"using namespace metal;\n"
"struct Frame { float2 resolution; float time; float dt; float2 mouse; float speed; float pad; };\n"
"struct FxParams { float4 c0; float4 c1; float4 c2; float4 c3; };\n"
"vertex float4 fx_vs(uint i [[vertex_id]]) {\n"
"  float2 p = float2(float((i << 1u) & 2u), float(i & 2u));\n"
"  return float4(p * 2.0 - 1.0, 0.0, 1.0);\n"
"}\n"
"fragment float4 fx_fs(float4 pos [[position]], constant Frame &f [[buffer(0)]], constant FxParams &p [[buffer(1)]], texture2d<float> source_tex [[texture(0)]], sampler source_samp [[sampler(0)]]) {\n"
"  (void)p;\n"
"  return source_tex.sample(source_samp, clamp(pos.xy / f.resolution, float2(0.0), float2(1.0)));\n"
"}\n";

@interface BpMacFxState : NSObject {
@public
    os_unfair_lock _lock;
    id<MTLDevice> _device;
    id<MTLSamplerState> _sampler;
    NSMutableDictionary<NSString *, id<MTLRenderPipelineState>> *_cache;
    NSString *_source;
    uint64_t _hash;
    BpFxParams _params;
    BOOL _hasParams;
    BOOL _active;
}
@end
@implementation BpMacFxState
- (instancetype)init {
    if ((self = [super init])) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _device = MTLCreateSystemDefaultDevice();
        MTLSamplerDescriptor *sd = [[MTLSamplerDescriptor alloc] init];
        sd.minFilter = MTLSamplerMinMagFilterLinear;
        sd.magFilter = MTLSamplerMinMagFilterLinear;
        sd.sAddressMode = MTLSamplerAddressModeClampToEdge;
        sd.tAddressMode = MTLSamplerAddressModeClampToEdge;
        _sampler = [_device newSamplerStateWithDescriptor:sd];
        _cache = [NSMutableDictionary dictionary];
        _params = (BpFxParams){ .v = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 } };
    }
    return self;
}
@end

static uint64_t bp_fx_hash(NSString *source) {
    uint64_t h = 14695981039346656037ULL;
    const char *p = source.UTF8String;
    size_t n = strlen(p);
    for (size_t i = 0; i < n; i++) { h ^= p[i]; h *= 1099511628211ULL; }
    return h;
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
            fprintf(stderr, "bloodpaper: FX MSL compile error: %s\n", error.localizedDescription.UTF8String ?: "missing fx_vs/fx_fs");
            return nil;
        }
        MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
        desc.vertexFunction = vs;
        desc.fragmentFunction = fs;
        desc.colorAttachments[0].pixelFormat = format;
        pso = [fx->_device newRenderPipelineStateWithDescriptor:desc error:&error];
        if (!pso) fprintf(stderr, "bloodpaper: FX pipeline error: %s\n", error.localizedDescription.UTF8String ?: "unknown");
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

static BOOL bp_fx_params_effect(BpFxParams p) {
    return p.v[0] > 0.5f || p.v[4] > 0.5f || p.v[5] > 0.0001f || p.v[6] > 0.0001f
        || p.v[7] > 0.0001f || fabsf(p.v[11] - 1.0f) > 0.0001f
        || fabsf(p.v[12] - 1.0f) > 0.0001f || fabsf(p.v[13] - 1.0f) > 0.0001f
        || fabsf(p.v[14] - 1.0f) > 0.0001f;
}

BpErr bp_mac_fx_set_source(BpMacFxState *fx, NSString *source) {
    if (!fx) return BP_ERR_INVALID_ARG;
    NSString *resolved = source.length > 0 ? source : [NSString stringWithUTF8String:bp_fx_default_msl];
    if (!resolved) return BP_ERR_INVALID_ARG;
    BpErr result = BP_OK;
    os_unfair_lock_lock(&fx->_lock);
    if (![fx->_source isEqualToString:resolved]) {
        id<MTLRenderPipelineState> test = nil;
        NSString *old = fx->_source;
        fx->_source = resolved;
        fx->_hash = bp_fx_hash(resolved);
        test = bp_fx_compile_locked(fx, MTLPixelFormatBGRA8Unorm);
        if (!test) { fx->_source = old; fx->_hash = old ? bp_fx_hash(old) : 0; result = BP_ERR_COMPILE_FAILED; }
        else { [fx->_cache removeAllObjects]; fx->_cache[[NSString stringWithFormat:@"%016llx-%lu", fx->_hash, (unsigned long)MTLPixelFormatBGRA8Unorm]] = test; }
    }
    fx->_active = fx->_source.length > 0 && fx->_hasParams && bp_fx_params_effect(fx->_params);
    os_unfair_lock_unlock(&fx->_lock);
    return result;
}

BpErr bp_mac_fx_set_params(BpMacFxState *fx, NSData *params) {
    if (!fx || !params || params.length != sizeof(BpFxParams)) return BP_ERR_INVALID_ARG;
    os_unfair_lock_lock(&fx->_lock);
    memcpy(&fx->_params, params.bytes, sizeof(BpFxParams));
    fx->_hasParams = YES;
    fx->_active = fx->_source.length > 0 && bp_fx_params_effect(fx->_params);
    os_unfair_lock_unlock(&fx->_lock);
    return BP_OK;
}

bool bp_mac_fx_is_active(BpMacFxState *fx) {
    if (!fx) return false;
    os_unfair_lock_lock(&fx->_lock);
    bool active = fx->_active;
    os_unfair_lock_unlock(&fx->_lock);
    return active;
}

static void bp_fx_draw_pass(
    BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLRenderPipelineState> pso,
    id<MTLTexture> source, id<MTLTexture> destination, BpFxParams params,
    float time_sec, float dpr, float mouse_x, float mouse_y
) {
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = destination;
    rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    BpShaderFrame frame = { (float)destination.width, (float)destination.height, time_sec, dpr, mouse_x, mouse_y, 1.0f, 0.0f };
    [enc setRenderPipelineState:pso];
    [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&params length:sizeof(params) atIndex:1];
    [enc setFragmentTexture:source atIndex:0];
    [enc setFragmentSamplerState:fx->_sampler atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
}

void bp_mac_fx_encode(
    BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLTexture> source,
    id<MTLTexture> destination, float time_sec, float dpr, float mouse_x, float mouse_y
) {
    if (!fx || !cmd || !source || !destination) return;
    os_unfair_lock_lock(&fx->_lock);
    BOOL active = fx->_active && fx->_source != nil;
    id<MTLRenderPipelineState> pso = active ? bp_fx_compile_locked(fx, destination.pixelFormat) : nil;
    BpFxParams params = fx->_params;
    os_unfair_lock_unlock(&fx->_lock);
    if (!pso) {
        if (source.width == destination.width && source.height == destination.height && source.pixelFormat == destination.pixelFormat) {
            id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
            [blit copyFromTexture:source sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0,0,0)
                       sourceSize:MTLSizeMake(source.width,source.height,1)
                        toTexture:destination destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0,0,0)];
            [blit endEncoding];
            return;
        }
        BpErr perr = BP_OK;
        BpMacFxState *pass = bp_mac_fx_create(&perr);
        if (pass && bp_mac_fx_set_source(pass, @"") == BP_OK) {
            os_unfair_lock_lock(&pass->_lock);
            id<MTLRenderPipelineState> ppso = bp_fx_compile_locked(pass, destination.pixelFormat);
            os_unfair_lock_unlock(&pass->_lock);
            if (ppso) bp_fx_draw_pass(pass, cmd, ppso, source, destination, params, time_sec, dpr, mouse_x, mouse_y);
        }
        return;
    }
    bp_fx_draw_pass(fx, cmd, pso, source, destination, params, time_sec, dpr, mouse_x, mouse_y);
}

void bp_mac_fx_teardown(BpMacFxState *fx) {
    if (!fx) return;
    os_unfair_lock_lock(&fx->_lock);
    [fx->_cache removeAllObjects];
    fx->_source = nil;
    fx->_active = NO;
    os_unfair_lock_unlock(&fx->_lock);
}

static float bp_fx_clampf(float v, float lo, float hi, float def) { return !isfinite(v) ? def : (v < lo ? lo : (v > hi ? hi : v)); }

static float bp_fx_parse_mode_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return bp_fx_clampf([obj floatValue], 0.0f, 4.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    if ([s isEqualToString:@"ascii"]) return 1.0f;
    if ([s isEqualToString:@"halftone"] || [s isEqualToString:@"half_tone"]) return 2.0f;
    if ([s isEqualToString:@"dither"] || [s isEqualToString:@"bayer_dither"] || [s isEqualToString:@"bayerdither"] || [s isEqualToString:@"bayer"]) return 3.0f;
    if ([s isEqualToString:@"quantize"] || [s isEqualToString:@"retro_quantize"] || [s isEqualToString:@"retroquantize"] || [s isEqualToString:@"retro"]) return 4.0f;
    return [s isEqualToString:@"none"] ? 0.0f : fallback;
}

static float bp_fx_parse_palette_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return bp_fx_clampf([obj floatValue], 0.0f, 4.0f, fallback);
    if (![obj isKindOfClass:[NSString class]]) return fallback;
    NSString *s = ((NSString *)obj).lowercaseString;
    if ([s isEqualToString:@"1bit"] || [s isEqualToString:@"1-bit"] || [s isEqualToString:@"onebit"] || [s isEqualToString:@"one_bit"] || [s isEqualToString:@"mono"]) return 1.0f;
    if ([s isEqualToString:@"gameboy"] || [s isEqualToString:@"game_boy"] || [s isEqualToString:@"gb"]) return 2.0f;
    if ([s isEqualToString:@"cga"]) return 3.0f;
    if ([s isEqualToString:@"pico8"] || [s isEqualToString:@"pico-8"] || [s isEqualToString:@"pico_8"]) return 4.0f;
    return [s isEqualToString:@"original"] ? 0.0f : fallback;
}

BpErr bp_mac_parse_fx_json_dict(NSDictionary *obj, NSData *base, NSData **out_params) {
    if (!obj || !out_params) return BP_ERR_INVALID_ARG;
    float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    if (base.length == sizeof(v)) memcpy(v, base.bytes, sizeof(v));
    if (obj[@"mode"]) v[0] = bp_fx_parse_mode_val(obj[@"mode"], v[0]);
    if (obj[@"primary_mode"]) v[0] = bp_fx_parse_mode_val(obj[@"primary_mode"], v[0]);
    if ([obj[@"density"] isKindOfClass:[NSNumber class]]) v[1] = bp_fx_clampf([obj[@"density"] floatValue], 16.0f, 128.0f, v[1]);
    if ([obj[@"scale"] isKindOfClass:[NSNumber class]]) v[2] = bp_fx_clampf([obj[@"scale"] floatValue], 0.25f, 2.0f, v[2]);
    if ([obj[@"bayer_size"] isKindOfClass:[NSNumber class]]) {
        float b = [obj[@"bayer_size"] floatValue];
        v[3] = (!isfinite(b) || b <= 2.5f) ? 2.0f : (b <= 6.0f ? 4.0f : 8.0f);
    }
    if (obj[@"palette"]) v[4] = bp_fx_parse_palette_val(obj[@"palette"], v[4]);
    if (obj[@"palette_id"]) v[4] = bp_fx_parse_palette_val(obj[@"palette_id"], v[4]);
    if ([obj[@"crt"] isKindOfClass:[NSNumber class]]) v[5] = bp_fx_clampf([obj[@"crt"] floatValue], 0.0f, 1.0f, v[5]);
    if ([obj[@"crt_amount"] isKindOfClass:[NSNumber class]]) v[5] = bp_fx_clampf([obj[@"crt_amount"] floatValue], 0.0f, 1.0f, v[5]);
    if ([obj[@"chromatic"] isKindOfClass:[NSNumber class]]) v[6] = bp_fx_clampf([obj[@"chromatic"] floatValue], 0.0f, 1.0f, v[6]);
    if ([obj[@"chroma_amount"] isKindOfClass:[NSNumber class]]) v[6] = bp_fx_clampf([obj[@"chroma_amount"] floatValue], 0.0f, 1.0f, v[6]);
    if ([obj[@"grain"] isKindOfClass:[NSNumber class]]) v[7] = bp_fx_clampf([obj[@"grain"] floatValue], 0.0f, 1.0f, v[7]);
    if ([obj[@"grain_amount"] isKindOfClass:[NSNumber class]]) v[7] = bp_fx_clampf([obj[@"grain_amount"] floatValue], 0.0f, 1.0f, v[7]);
    if (obj[@"split_enabled"] && obj[@"split_enabled"] != [NSNull null]) {
        if (CFGetTypeID((__bridge CFTypeRef)obj[@"split_enabled"]) != CFBooleanGetTypeID()) return BP_ERR_INVALID_ARG;
        v[8] = [obj[@"split_enabled"] boolValue] ? 1.0f : 0.0f;
    }
    if ([obj[@"split_pos"] isKindOfClass:[NSNumber class]]) v[9] = bp_fx_clampf([obj[@"split_pos"] floatValue], 0.0f, 1.0f, v[9]);
    if ([obj[@"color_mix"] isKindOfClass:[NSNumber class]]) v[10] = bp_fx_clampf([obj[@"color_mix"] floatValue], 0.0f, 1.0f, v[10]);
    if ([obj[@"contrast"] isKindOfClass:[NSNumber class]]) v[11] = bp_fx_clampf([obj[@"contrast"] floatValue], 0.5f, 2.0f, v[11]);
    if ([obj[@"tint_r"] isKindOfClass:[NSNumber class]]) v[12] = bp_fx_clampf([obj[@"tint_r"] floatValue], 0.0f, 1.0f, v[12]);
    if ([obj[@"tint_g"] isKindOfClass:[NSNumber class]]) v[13] = bp_fx_clampf([obj[@"tint_g"] floatValue], 0.0f, 1.0f, v[13]);
    if ([obj[@"tint_b"] isKindOfClass:[NSNumber class]]) v[14] = bp_fx_clampf([obj[@"tint_b"] floatValue], 0.0f, 1.0f, v[14]);
    *out_params = [NSData dataWithBytes:v length:sizeof(v)];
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
    size_t plen = strlen(out_path);
    char *tmpl = (char *)malloc(plen + 16u);
    if (!tmpl) { CFRelease(png); return false; }
    snprintf(tmpl, plen + 16u, "%s.XXXXXX", out_path);
    int fd = mkstemp(tmpl);
    bool ok = false;
    if (fd >= 0) {
        const uint8_t *p = CFDataGetBytePtr(png);
        size_t rem = (size_t)CFDataGetLength(png), off = 0;
        ok = true;
        while (off < rem) { ssize_t w = write(fd, p + off, rem - off); if (w <= 0) { ok = false; break; } off += (size_t)w; }
        if (close(fd) != 0) ok = false;
        if (ok && rename(tmpl, out_path) != 0) ok = false;
        if (!ok) (void)unlink(tmpl);
    }
    free(tmpl); CFRelease(png);
    return ok;
}

BpErr bp_host_render_image_fx_png(
    const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    const char *fx_src, size_t fx_len, const uint8_t *fx_params, size_t fx_params_len,
    float time_sec, const char *out_png_path
) {
    if (!rgba || width <= 0 || height <= 0 || !out_png_path || out_png_path[0] == '\0') return BP_ERR_INVALID_ARG;
    if ((!fx_src && fx_len > 0) || (fx_params ? fx_params_len != 64u : fx_params_len != 0u)) return BP_ERR_INVALID_ARG;
    if ((size_t)width > 16384 || (size_t)height > 16384 || (size_t)width * (size_t)height > 67108864u) return BP_ERR_INVALID_ARG;
    if (rgba_len < (size_t)width * (size_t)height * 4u) return BP_ERR_INVALID_ARG;
    static os_unfair_lock s_fx_lock = OS_UNFAIR_LOCK_INIT;
    static BpMacFxState *s_fx = nil;
    @autoreleasepool {
        size_t row = (size_t)width * 4u;
        uint8_t *out = malloc(row * (size_t)height);
        if (!out) return BP_ERR_INTERNAL;
        os_unfair_lock_lock(&s_fx_lock);
        BpErr err = BP_OK;
        if (!s_fx) s_fx = bp_mac_fx_create(&err);
        if (!s_fx) { os_unfair_lock_unlock(&s_fx_lock); free(out); return err; }
        NSString *source = fx_len > 0 ? [[NSString alloc] initWithBytes:fx_src length:fx_len encoding:NSUTF8StringEncoding] : [NSString stringWithUTF8String:bp_fx_default_msl];
        if (!source) { os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_INVALID_ARG; }
        os_unfair_lock_lock(&s_fx->_lock);
        NSString *oldSrc = s_fx->_source; uint64_t oldHash = s_fx->_hash;
        BOOL changed = ![oldSrc isEqualToString:source];
        if (changed) { s_fx->_source = source; s_fx->_hash = bp_fx_hash(source); }
        id<MTLRenderPipelineState> okPso = bp_fx_compile_locked(s_fx, MTLPixelFormatRGBA8Unorm);
        if (!okPso) {
            if (changed) { s_fx->_source = oldSrc; s_fx->_hash = oldHash; }
            os_unfair_lock_unlock(&s_fx->_lock); os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_COMPILE_FAILED;
        }
        if (changed) { [s_fx->_cache removeAllObjects]; s_fx->_cache[[NSString stringWithFormat:@"%016llx-%lu", s_fx->_hash, (unsigned long)MTLPixelFormatRGBA8Unorm]] = okPso; }
        if (fx_params) { memcpy(&s_fx->_params, fx_params, 64u); s_fx->_hasParams = YES; }
        else { s_fx->_params = (BpFxParams){ .v = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 } }; s_fx->_hasParams = NO; }
        s_fx->_active = s_fx->_source.length > 0 && s_fx->_hasParams && bp_fx_params_effect(s_fx->_params);
        os_unfair_lock_unlock(&s_fx->_lock);
        id<MTLCommandQueue> queue = bp_mac_offscreen_queue(s_fx->_device);
        @autoreleasepool {
            MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
            td.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget;
            td.storageMode = MTLStorageModeShared;
            id<MTLTexture> src = [s_fx->_device newTextureWithDescriptor:td];
            id<MTLTexture> dst = [s_fx->_device newTextureWithDescriptor:td];
            if (!src || !dst || !queue) { os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_DEVICE_LOST; }
            [src replaceRegion:MTLRegionMake2D(0,0,(NSUInteger)width,(NSUInteger)height) mipmapLevel:0 withBytes:rgba bytesPerRow:row];
            id<MTLCommandBuffer> cmd = [queue commandBuffer];
            bp_mac_fx_encode(s_fx, cmd, src, dst, time_sec, 1.0f, 0.5f, 0.5f);
            [cmd commit]; [cmd waitUntilCompleted];
            if (cmd.status != MTLCommandBufferStatusCompleted) { os_unfair_lock_unlock(&s_fx_lock); free(out); return BP_ERR_DEVICE_LOST; }
            [dst getBytes:out bytesPerRow:row fromRegion:MTLRegionMake2D(0,0,(NSUInteger)width,(NSUInteger)height) mipmapLevel:0];
        }
        os_unfair_lock_unlock(&s_fx_lock);
        bool ok = bp_mac_write_png_atomic_fd(out, width, height, out_png_path); free(out);
        return ok ? BP_OK : BP_ERR_IO;
    }
}
