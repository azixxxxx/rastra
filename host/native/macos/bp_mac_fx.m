#include "bp_mac_internal.h"
#include <os/lock.h>
#include <stdatomic.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

typedef struct BpFxParams {
    float v[16];
} BpFxParams;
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
        _sampler = [_device newSamplerStateWithDescriptor:[[MTLSamplerDescriptor alloc] init]];
        _cache = [NSMutableDictionary dictionary];
        _params = (BpFxParams){ .v = { 1, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 } };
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
    id<MTLRenderPipelineState> pso = [fx->_device newRenderPipelineStateWithDescriptor:desc error:&error];
    if (pso) fx->_cache[key] = pso;
    else fprintf(stderr, "bloodpaper: FX pipeline error: %s\n", error.localizedDescription.UTF8String ?: "unknown");
    return pso;
}

BpMacFxState *bp_mac_fx_create(BpErr *out_err) {
    if (out_err) *out_err = BP_OK;
    BpMacFxState *fx = [[BpMacFxState alloc] init];
    if (!fx->_device) { if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil; }
    return fx;
}

static BOOL bp_fx_params_effect(BpFxParams p) {
    return p.v[0] > 0.5f || p.v[4] > 0.5f || p.v[5] > 0.001f || p.v[6] > 0.001f
        || p.v[7] > 0.001f || p.v[8] > 0.5f
        || fabsf(p.v[11] - 1.0f) > 0.001f || fabsf(p.v[12] - 1.0f) > 0.001f
        || fabsf(p.v[13] - 1.0f) > 0.001f || fabsf(p.v[14] - 1.0f) > 0.001f;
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

BpErr bp_mac_fx_validate_source(NSString *source) {
    BpErr err = BP_OK;
    BpMacFxState *fx = bp_mac_fx_create(&err);
    if (!fx) return err;
    err = bp_mac_fx_set_source(fx, source);
    return err;
}

void bp_mac_fx_encode(
    BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLTexture> source,
    id<MTLTexture> destination, float time_sec, float dpr, float mouse_x, float mouse_y
) {
    if (!fx || !cmd || !source || !destination) return;
    os_unfair_lock_lock(&fx->_lock);
    if (!fx->_active || !fx->_source) {
        os_unfair_lock_unlock(&fx->_lock);
        id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
        [blit copyFromTexture:source sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0,0,0) sourceSize:MTLSizeMake(source.width,source.height,1)
                   toTexture:destination destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0,0,0)];
        [blit endEncoding];
        return;
    }
    id<MTLRenderPipelineState> pso = bp_fx_compile_locked(fx, destination.pixelFormat);
    BpFxParams params = fx->_params;
    os_unfair_lock_unlock(&fx->_lock);
    if (!pso) {
        id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
        [blit copyFromTexture:source sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0,0,0) sourceSize:MTLSizeMake(source.width,source.height,1) toTexture:destination destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0,0,0)];
        [blit endEncoding];
        return;
    }
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = destination;
    rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    BpShaderFrame frame = { (float)destination.width, (float)destination.height, time_sec, dpr, mouse_x, mouse_y, 0, 0 };
    [enc setRenderPipelineState:pso];
    [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&params length:sizeof(params) atIndex:1];
    [enc setFragmentTexture:source atIndex:0];
    [enc setFragmentSamplerState:fx->_sampler atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
}

void bp_mac_fx_teardown(BpMacFxState *fx) {
    if (!fx) return;
    os_unfair_lock_lock(&fx->_lock);
    [fx->_cache removeAllObjects];
    fx->_source = nil;
    fx->_active = NO;
    os_unfair_lock_unlock(&fx->_lock);
}

static float bp_fx_parse_mode_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return [obj floatValue];
    if ([obj isKindOfClass:[NSString class]]) {
        NSString *s = ((NSString *)obj).lowercaseString;
        if ([s isEqualToString:@"ascii"]) return 1.0f;
        if ([s isEqualToString:@"halftone"]) return 2.0f;
        if ([s isEqualToString:@"dither"] || [s isEqualToString:@"bayer_dither"] || [s isEqualToString:@"bayer"]) return 3.0f;
        if ([s isEqualToString:@"quantize"] || [s isEqualToString:@"retro_quantize"] || [s isEqualToString:@"retro"]) return 4.0f;
        if ([s isEqualToString:@"none"]) return 0.0f;
    }
    return fallback;
}

static float bp_fx_parse_palette_val(id obj, float fallback) {
    if ([obj isKindOfClass:[NSNumber class]]) return [obj floatValue];
    if ([obj isKindOfClass:[NSString class]]) {
        NSString *s = ((NSString *)obj).lowercaseString;
        if ([s isEqualToString:@"1bit"] || [s isEqualToString:@"1-bit"] || [s isEqualToString:@"mono"]) return 1.0f;
        if ([s isEqualToString:@"gameboy"] || [s isEqualToString:@"gb"]) return 2.0f;
        if ([s isEqualToString:@"cga"]) return 3.0f;
        if ([s isEqualToString:@"pico8"] || [s isEqualToString:@"pico-8"]) return 4.0f;
        if ([s isEqualToString:@"original"]) return 0.0f;
    }
    return fallback;
}

BpErr bp_mac_parse_fx_json_dict(NSDictionary *obj, NSData *base, NSData **out_params) {
    if (!obj || !out_params) return BP_ERR_INVALID_ARG;
    float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    if (base.length == sizeof(v)) memcpy(v, base.bytes, sizeof(v));
    if (obj[@"mode"]) v[0] = bp_fx_parse_mode_val(obj[@"mode"], v[0]);
    if (obj[@"primary_mode"]) v[0] = bp_fx_parse_mode_val(obj[@"primary_mode"], v[0]);
    if ([obj[@"density"] isKindOfClass:[NSNumber class]]) v[1] = [obj[@"density"] floatValue];
    if ([obj[@"scale"] isKindOfClass:[NSNumber class]]) v[2] = [obj[@"scale"] floatValue];
    if ([obj[@"bayer_size"] isKindOfClass:[NSNumber class]]) v[3] = [obj[@"bayer_size"] floatValue];
    if (obj[@"palette"]) v[4] = bp_fx_parse_palette_val(obj[@"palette"], v[4]);
    if (obj[@"palette_id"]) v[4] = bp_fx_parse_palette_val(obj[@"palette_id"], v[4]);
    if ([obj[@"crt"] isKindOfClass:[NSNumber class]]) v[5] = [obj[@"crt"] floatValue];
    if ([obj[@"crt_amount"] isKindOfClass:[NSNumber class]]) v[5] = [obj[@"crt_amount"] floatValue];
    if ([obj[@"chromatic"] isKindOfClass:[NSNumber class]]) v[6] = [obj[@"chromatic"] floatValue];
    if ([obj[@"chroma_amount"] isKindOfClass:[NSNumber class]]) v[6] = [obj[@"chroma_amount"] floatValue];
    if ([obj[@"grain"] isKindOfClass:[NSNumber class]]) v[7] = [obj[@"grain"] floatValue];
    if ([obj[@"grain_amount"] isKindOfClass:[NSNumber class]]) v[7] = [obj[@"grain_amount"] floatValue];
    if ([obj[@"split_enabled"] isKindOfClass:[NSNumber class]]) v[8] = [obj[@"split_enabled"] boolValue] ? 1.0f : 0.0f;
    if ([obj[@"split_pos"] isKindOfClass:[NSNumber class]]) v[9] = [obj[@"split_pos"] floatValue];
    if ([obj[@"color_mix"] isKindOfClass:[NSNumber class]]) v[10] = [obj[@"color_mix"] floatValue];
    if ([obj[@"contrast"] isKindOfClass:[NSNumber class]]) v[11] = [obj[@"contrast"] floatValue];
    if ([obj[@"tint_r"] isKindOfClass:[NSNumber class]]) v[12] = [obj[@"tint_r"] floatValue];
    if ([obj[@"tint_g"] isKindOfClass:[NSNumber class]]) v[13] = [obj[@"tint_g"] floatValue];
    if ([obj[@"tint_b"] isKindOfClass:[NSNumber class]]) v[14] = [obj[@"tint_b"] floatValue];
    *out_params = [NSData dataWithBytes:v length:sizeof(v)];
    return BP_OK;
}

BpErr bp_host_render_image_fx_png(
    const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    const char *fx_src, size_t fx_len, const uint8_t *fx_params, size_t fx_params_len,
    float time_sec, const char *out_png_path
) {
    if (!rgba || width <= 0 || height <= 0 || !out_png_path) return BP_ERR_INVALID_ARG;
    if ((size_t)width > 16384 || (size_t)height > 16384 || (size_t)width * (size_t)height > 67108864u) return BP_ERR_INVALID_ARG;
    if (rgba_len < (size_t)width * (size_t)height * 4u) return BP_ERR_INVALID_ARG;
    if (fx_params && fx_params_len != 64) return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        BpErr err = BP_OK;
        BpMacFxState *fx = bp_mac_fx_create(&err);
        if (!fx) return err;
        NSString *source = fx_len > 0 ? [[NSString alloc] initWithBytes:fx_src length:fx_len encoding:NSUTF8StringEncoding] : @"";
        if (fx_len > 0 && !source) return BP_ERR_INVALID_ARG;
        err = bp_mac_fx_set_source(fx, source);
        if (err != BP_OK) return err;
        if (fx_params) { NSData *p = [NSData dataWithBytes:fx_params length:64]; err = bp_mac_fx_set_params(fx, p); if (err != BP_OK) return err; }
        MTLTextureDescriptor *sd = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
        sd.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget;
        MTLTextureDescriptor *dd = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
        dd.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        id<MTLTexture> src = [fx->_device newTextureWithDescriptor:sd];
        id<MTLTexture> dst = [fx->_device newTextureWithDescriptor:dd];
        id<MTLCommandQueue> queue = [fx->_device newCommandQueue];
        if (!src || !dst || !queue) return BP_ERR_DEVICE_LOST;
        size_t row = (size_t)width * 4u;
        [src replaceRegion:MTLRegionMake2D(0,0,(NSUInteger)width,(NSUInteger)height) mipmapLevel:0 withBytes:rgba bytesPerRow:row];
        id<MTLCommandBuffer> cmd = [queue commandBuffer];
        bp_mac_fx_encode(fx, cmd, src, dst, time_sec, 1.0f, 0.5f, 0.5f);
        [cmd commit];
        [cmd waitUntilCompleted];
        if (cmd.status != MTLCommandBufferStatusCompleted) return BP_ERR_DEVICE_LOST;
        uint8_t *out = malloc(row * (size_t)height);
        if (!out) return BP_ERR_INTERNAL;
        [dst getBytes:out bytesPerRow:row fromRegion:MTLRegionMake2D(0,0,(NSUInteger)width,(NSUInteger)height) mipmapLevel:0];
        size_t tmp_cap = strlen(out_png_path) + 32u;
        char *tmp_path = (char *)malloc(tmp_cap);
        if (!tmp_path) { free(out); return BP_ERR_INTERNAL; }
        snprintf(tmp_path, tmp_cap, "%s.tmp.%d", out_png_path, (int)getpid());
        bool ok = bp_mac_write_png_rgba(out, width, height, tmp_path);
        if (ok && rename(tmp_path, out_png_path) != 0) ok = false;
        if (!ok) (void)unlink(tmp_path);
        free(tmp_path);
        free(out);
        return ok ? BP_OK : BP_ERR_IO;
    }
}
