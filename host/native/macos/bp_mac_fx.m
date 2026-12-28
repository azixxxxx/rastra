#include "bp_mac_internal.h"
#import "bp_mac_fx_private.h"
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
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

static const char *bp_fx_default_msl =
    "#include <metal_stdlib>\nusing namespace metal;\n"
    "struct Frame { float2 resolution; float time; float dt; float2 mouse; float speed; float pad; };\n"
    "struct FxParams { float4 c[16]; };\n"
    "vertex float4 fx_vs(uint i [[vertex_id]]) {\n"
    " float2 p = float2(float((i<<1u)&2u), float(i&2u)); return float4(p*2.0-1.0,0,1); }\n"
    "fragment float4 fx_fs(float4 pos [[position]], constant Frame &f [[buffer(0)]],\n"
    " constant FxParams &p [[buffer(1)]], texture2d<float> source_tex [[texture(0)]],\n"
    " sampler source_samp [[sampler(0)]]) {\n"
    " (void)p; return source_tex.sample(source_samp, clamp(pos.xy / f.resolution, float2(0.0), float2(1.0))); }\n";

static uint64_t bp_fx_hash(NSString *source) {
    uint64_t h = 14695981039346656037ULL;
    const char *p = source.UTF8String;
    size_t n = strlen(p);
    for (size_t i = 0; i < n; i++) { h ^= (uint8_t)p[i]; h *= 1099511628211ULL; }
    return h;
}

static BpFxParams bp_fx_defaults(void) {
    BpFxParams out;
    memset(&out, 0, sizeof(out));
    const float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    memcpy(out.v, v, BP_FX_PARAMS_V1_BYTES);
    return out;
}

static void bp_fx_sanitize(BpFxParams *p) {
    BpFxParams def = bp_fx_defaults();
    for (int i = 0; i < 64; i++) { if (!isfinite(p->v[i])) p->v[i] = def.v[i]; }
}

static BOOL bp_fx_gt(float x, float t) { return isfinite(x) && x > t; }
static BOOL bp_fx_neq1(float x) { return isfinite(x) && fabsf(x - 1.0f) > 0.0001f; }

static BOOL bp_fx_params_effect(const BpFxParams *p) {
    const float *v = p->v;
    if (bp_fx_gt(v[0], 0.5f) || bp_fx_gt(v[4], 0.5f) || bp_fx_gt(v[5], 0.0001f) || bp_fx_gt(v[6], 0.0001f)
        || bp_fx_gt(v[7], 0.0001f) || (isfinite(v[8]) && v[8] >= 0.5f) || bp_fx_gt(v[15], 0.5f)
        || bp_fx_neq1(v[11]) || bp_fx_neq1(v[12]) || bp_fx_neq1(v[13]) || bp_fx_neq1(v[14])) {
        return YES;
    }
    if (isfinite(v[35]) && v[35] >= 0.5f) {
        if (bp_fx_gt(v[16], 0.0001f) || bp_fx_gt(v[17], 0.0001f) || bp_fx_gt(v[18], 0.0001f) || bp_fx_gt(v[19], 0.5f)
            || bp_fx_gt(v[20], 0.0001f) || bp_fx_gt(v[21], 0.0001f) || bp_fx_gt(v[23], 0.0001f) || bp_fx_gt(v[24], 0.0001f)
            || bp_fx_gt(v[25], 0.0001f) || bp_fx_gt(v[26], 0.0001f) || bp_fx_gt(v[28], 0.0001f) || bp_fx_gt(v[29], 0.0001f)
            || bp_fx_gt(v[31], 0.0001f) || bp_fx_gt(v[32], 0.0001f)) return YES;
        for (int i = 52; i <= 57; i++) if (bp_fx_gt(v[i], 0.0001f)) return YES;
    }
    return NO;
}

static id<MTLRenderPipelineState> bp_fx_compile_pso(id<MTLDevice> dev, NSString *src, MTLPixelFormat format) {
    if (!dev || src.length == 0) return nil;
    id<MTLRenderPipelineState> pso = nil;
    @autoreleasepool {
        NSError *error = nil;
        id<MTLLibrary> lib = [dev newLibraryWithSource:src options:bp_mac_mtl_compile_options() error:&error];
        id<MTLFunction> vs = lib ? [lib newFunctionWithName:@"fx_vs"] : nil;
        id<MTLFunction> fs = lib ? [lib newFunctionWithName:@"fx_fs"] : nil;
        if (!vs || !fs) {
            fprintf(stderr, "rastra: FX MSL compile error: %s\n",
                error.localizedDescription.UTF8String ?: "missing fx_vs/fx_fs");
            return nil;
        }
        MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
        desc.vertexFunction = vs;
        desc.fragmentFunction = fs;
        desc.colorAttachments[0].pixelFormat = format;
        pso = [dev newRenderPipelineStateWithDescriptor:desc error:&error];
        if (!pso) {
            fprintf(stderr, "rastra: FX pipeline error: %s\n",
                error.localizedDescription.UTF8String ?: "unknown");
        }
    }
    return pso;
}

static id<MTLRenderPipelineState> bp_fx_get_or_compile(
    BpMacFxState *fx, id<MTLDevice> dev, NSString *src, uint64_t hash, MTLPixelFormat format) {
    NSString *key = [NSString stringWithFormat:@"%016llx-%lu", hash, (unsigned long)format];
    os_unfair_lock_lock(&fx->_lock);
    id<MTLRenderPipelineState> cached = (fx->_hash == hash) ? fx->_cache[key] : nil;
    os_unfair_lock_unlock(&fx->_lock);
    if (cached) return cached;
    id<MTLRenderPipelineState> pso = bp_fx_compile_pso(dev, src, format);
    if (!pso) return nil;
    os_unfair_lock_lock(&fx->_lock);
    if (fx->_hash == hash && fx->_source != nil) fx->_cache[key] = pso;
    os_unfair_lock_unlock(&fx->_lock);
    return pso;
}

BpErr bp_mac_fx_set_source(BpMacFxState *fx, NSString *source) {
    if (!fx) return BP_ERR_INVALID_ARG;
    NSString *resolved = source.length > 0 ? source : [NSString stringWithUTF8String:bp_fx_default_msl];
    if (!resolved) return BP_ERR_INVALID_ARG;
    uint64_t newHash = bp_fx_hash(resolved);
    os_unfair_lock_lock(&fx->_lock);
    BOOL same = [fx->_source isEqualToString:resolved];
    id<MTLDevice> dev = fx->_device;
    if (same) {
        bool act = fx->_source.length > 0 && fx->_hasParams && bp_fx_params_effect(&fx->_params);
        atomic_store_explicit(&fx->_active, act, memory_order_release);
        os_unfair_lock_unlock(&fx->_lock);
        return BP_OK;
    }
    os_unfair_lock_unlock(&fx->_lock);

    id<MTLRenderPipelineState> pso = bp_fx_compile_pso(dev, resolved, MTLPixelFormatBGRA8Unorm);
    if (!pso) return BP_ERR_COMPILE_FAILED;
    NSString *k = [NSString stringWithFormat:@"%016llx-%lu", newHash, (unsigned long)MTLPixelFormatBGRA8Unorm];
    os_unfair_lock_lock(&fx->_lock);
    fx->_source = resolved;
    fx->_hash = newHash;
    [fx->_cache removeAllObjects];
    fx->_cache[k] = pso;
    bool act = fx->_source.length > 0 && fx->_hasParams && bp_fx_params_effect(&fx->_params);
    atomic_store_explicit(&fx->_active, act, memory_order_release);
    os_unfair_lock_unlock(&fx->_lock);
    return BP_OK;
}

BpErr bp_mac_fx_set_params(BpMacFxState *fx, NSData *params) {
    if (!fx || !params || (params.length != BP_FX_PARAMS_V1_BYTES && params.length != BP_FX_PARAMS_V2_BYTES)) {
        return BP_ERR_INVALID_ARG;
    }
    BpFxParams v2;
    memset(&v2, 0, sizeof(v2));
    memcpy(&v2, params.bytes, params.length);
    bp_fx_sanitize(&v2);
    os_unfair_lock_lock(&fx->_lock);
    fx->_params = v2;
    fx->_hasParams = YES;
    bool act = fx->_source.length > 0 && bp_fx_params_effect(&v2);
    atomic_store_explicit(&fx->_active, act, memory_order_release);
    if (!act) [fx->_cache removeAllObjects];
    os_unfair_lock_unlock(&fx->_lock);
    return BP_OK;
}

bool bp_mac_fx_is_active(BpMacFxState *fx) {
    if (!fx) return false;
    return atomic_load_explicit(&fx->_active, memory_order_acquire);
}

static void bp_fx_draw_pass(id<MTLSamplerState> sampler, id<MTLCommandBuffer> cmd, id<MTLRenderPipelineState> pso,
    id<MTLTexture> source, id<MTLTexture> depthTex, id<MTLTexture> destination, const BpFxParams *params,
    float time_sec, float dpr, float mouse_x, float mouse_y) {
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = destination;
    rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    BpShaderFrame frame = {
        (float)destination.width, (float)destination.height, time_sec, dpr, mouse_x, mouse_y, 1.0f, 0.0f
    };
    [enc setRenderPipelineState:pso];
    [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:params length:sizeof(*params) atIndex:1];
    [enc setFragmentTexture:source atIndex:0];
    if (depthTex) [enc setFragmentTexture:depthTex atIndex:1];
    [enc setFragmentSamplerState:sampler atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
}

void bp_mac_fx_encode(BpMacFxState *fx, id<MTLCommandBuffer> cmd, id<MTLTexture> source,
    id<MTLTexture> destination, float time_sec, float dpr, float mouse_x, float mouse_y) {
    if (!fx || !cmd || !source || !destination) return;
    os_unfair_lock_lock(&fx->_lock);
    BOOL active = atomic_load_explicit(&fx->_active, memory_order_acquire) && fx->_source != nil;
    NSString *src = active ? fx->_source : nil;
    uint64_t hash = fx->_hash;
    id<MTLDevice> dev = fx->_device;
    id<MTLSamplerState> samp = fx->_sampler;
    id<MTLTexture> depthTex = fx->_defaultDepthTex;
    BpFxParams params = fx->_params;
    os_unfair_lock_unlock(&fx->_lock);

    id<MTLRenderPipelineState> pso = active ? bp_fx_get_or_compile(fx, dev, src, hash, destination.pixelFormat) : nil;
    if (!pso) {
        if (source.width == destination.width && source.height == destination.height
            && source.pixelFormat == destination.pixelFormat) {
            id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
            [blit copyFromTexture:source sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
                       sourceSize:MTLSizeMake(source.width, source.height, 1) toTexture:destination
                 destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)];
            [blit endEncoding];
            return;
        }
        NSString *defSrc = [NSString stringWithUTF8String:bp_fx_default_msl];
        id<MTLRenderPipelineState> ppso = bp_fx_compile_pso(dev, defSrc, destination.pixelFormat);
        if (ppso) bp_fx_draw_pass(samp, cmd, ppso, source, depthTex, destination, &params, time_sec, dpr, mouse_x, mouse_y);
        return;
    }
    bp_fx_draw_pass(samp, cmd, pso, source, depthTex, destination, &params, time_sec, dpr, mouse_x, mouse_y);
}

static bool bp_mac_write_png_atomic_fd(const uint8_t *rgba, int32_t width, int32_t height, const char *out_path) {
    size_t row = (size_t)width * 4u;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGDataProviderRef prov = cs ? CGDataProviderCreateWithData(NULL, rgba, row * (size_t)height, NULL) : NULL;
    CGImageRef img = prov ? CGImageCreate((size_t)width, (size_t)height, 8, 32, row, cs,
        kCGImageAlphaLast | kCGBitmapByteOrderDefault, prov, NULL, false, kCGRenderingIntentDefault) : NULL;
    CFMutableDataRef png = img ? CFDataCreateMutable(kCFAllocatorDefault, 0) : NULL;
    CGImageDestinationRef dst = png
        ? CGImageDestinationCreateWithData(png, (__bridge CFStringRef)UTTypePNG.identifier, 1, NULL) : NULL;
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
        while (off < rem) {
            ssize_t w = write(fd, p + off, rem - off);
            if (w <= 0) { ok = false; break; }
            off += (size_t)w;
        }
        if (close(fd) != 0) ok = false;
        if (ok && rename(tmpl, out_path) != 0) ok = false;
        if (!ok) (void)unlink(tmpl);
    }
    free(tmpl);
    CFRelease(png);
    return ok;
}

BpErr bp_host_render_image_fx_png(const uint8_t *rgba, size_t rgba_len, int32_t width, int32_t height,
    const char *fx_src, size_t fx_len, const uint8_t *fx_params, size_t fx_params_len,
    float time_sec, const char *out_png_path) {
    if (!rgba || width <= 0 || height <= 0 || !isfinite(time_sec) || !out_png_path || out_png_path[0] == '\0') {
        return BP_ERR_INVALID_ARG;
    }
    bool valid_p = fx_params
        ? (fx_params_len == BP_FX_PARAMS_V1_BYTES || fx_params_len == BP_FX_PARAMS_V2_BYTES) : (fx_params_len == 0u);
    if ((!fx_src && fx_len > 0) || !valid_p) return BP_ERR_INVALID_ARG;
    if ((size_t)width > 16384 || (size_t)height > 16384 || (size_t)width * (size_t)height > 67108864u) {
        return BP_ERR_INVALID_ARG;
    }
    if (rgba_len < (size_t)width * (size_t)height * 4u) return BP_ERR_INVALID_ARG;

    static os_unfair_lock s_off_lock = OS_UNFAIR_LOCK_INIT;
    static id<MTLDevice> s_off_dev = nil;
    static id<MTLSamplerState> s_off_samp = nil;
    static id<MTLTexture> s_off_depth = nil;
    static NSMutableDictionary<NSString *, id<MTLRenderPipelineState>> *s_off_cache = nil;

    @autoreleasepool {
        size_t row = (size_t)width * 4u;
        uint8_t *out = malloc(row * (size_t)height);
        if (!out) return BP_ERR_INTERNAL;
        NSString *source = fx_len > 0 ? [[NSString alloc] initWithBytes:fx_src length:fx_len encoding:NSUTF8StringEncoding]
            : [NSString stringWithUTF8String:bp_fx_default_msl];
        if (!source) { free(out); return BP_ERR_INVALID_ARG; }

        os_unfair_lock_lock(&s_off_lock);
        id<MTLDevice> dev = s_off_dev;
        id<MTLSamplerState> samp = s_off_samp;
        id<MTLTexture> depthTex = s_off_depth;
        os_unfair_lock_unlock(&s_off_lock);
        if (!dev || !samp || !depthTex) {
            id<MTLDevice> newDev = MTLCreateSystemDefaultDevice();
            MTLSamplerDescriptor *sd = [[MTLSamplerDescriptor alloc] init];
            sd.minFilter = sd.magFilter = MTLSamplerMinMagFilterLinear;
            sd.sAddressMode = sd.tAddressMode = MTLSamplerAddressModeClampToEdge;
            id<MTLSamplerState> newSamp = newDev ? [newDev newSamplerStateWithDescriptor:sd] : nil;
            id<MTLTexture> newDepth = bp_mac_fx_make_default_depth_tex(newDev);
            if (!newDev || !newSamp || !newDepth) { free(out); return BP_ERR_UNSUPPORTED; }
            os_unfair_lock_lock(&s_off_lock);
            if (!s_off_dev) {
                s_off_dev = newDev; s_off_samp = newSamp; s_off_depth = newDepth;
                s_off_cache = [NSMutableDictionary dictionary];
            }
            dev = s_off_dev; samp = s_off_samp; depthTex = s_off_depth;
            os_unfair_lock_unlock(&s_off_lock);
        }

        NSString *key = [NSString stringWithFormat:@"%016llx", bp_fx_hash(source)];
        os_unfair_lock_lock(&s_off_lock);
        id<MTLRenderPipelineState> pso = s_off_cache[key];
        os_unfair_lock_unlock(&s_off_lock);
        if (!pso) {
            pso = bp_fx_compile_pso(dev, source, MTLPixelFormatRGBA8Unorm);
            if (!pso) { free(out); return BP_ERR_COMPILE_FAILED; }
            os_unfair_lock_lock(&s_off_lock);
            if (s_off_cache.count >= 16u) [s_off_cache removeAllObjects];
            s_off_cache[key] = pso;
            os_unfair_lock_unlock(&s_off_lock);
        }

        BpFxParams v2 = bp_fx_defaults();
        if (fx_params) { memset(&v2, 0, sizeof(v2)); memcpy(&v2, fx_params, fx_params_len); bp_fx_sanitize(&v2); }
        BOOL active = fx_params != NULL && bp_fx_params_effect(&v2);
        id<MTLCommandQueue> queue = bp_mac_offscreen_queue(dev);
        MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
            width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
        td.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget;
        td.storageMode = MTLStorageModeShared;
        id<MTLTexture> src = [dev newTextureWithDescriptor:td], dst = [dev newTextureWithDescriptor:td];
        if (!src || !dst || !queue) { free(out); return BP_ERR_DEVICE_LOST; }
        [src replaceRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height) mipmapLevel:0 withBytes:rgba bytesPerRow:row];
        id<MTLCommandBuffer> cmd = [queue commandBuffer];
        if (!cmd) { free(out); return BP_ERR_DEVICE_LOST; }
        if (active) {
            bp_fx_draw_pass(samp, cmd, pso, src, depthTex, dst, &v2, time_sec, 1.0f, 0.5f, 0.5f);
        } else {
            id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
            [blit copyFromTexture:src sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
                       sourceSize:MTLSizeMake((NSUInteger)width, (NSUInteger)height, 1) toTexture:dst
                 destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)];
            [blit endEncoding];
        }
        [cmd commit];
        [cmd waitUntilCompleted];
        if (cmd.status != MTLCommandBufferStatusCompleted) { free(out); return BP_ERR_DEVICE_LOST; }
        [dst getBytes:out bytesPerRow:row fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height) mipmapLevel:0];
        bool ok = bp_mac_write_png_atomic_fd(out, width, height, out_png_path);
        free(out);
        return ok ? BP_OK : BP_ERR_IO;
    }
}
