#import <CoreFoundation/CoreFoundation.h>
#import <Metal/Metal.h>
#import <Foundation/Foundation.h>
#import <os/lock.h>
#include "bp_ui_metal_preview.h"
#include "../bp_host.h"
#include <math.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
enum { BP_PV_FX_V1_BYTES = 64u, BP_PV_FX_V2_BYTES = 256u, BP_PV_SHADER_CACHE_CAP = 6u, BP_PV_FX_CACHE_CAP = 8u, BP_PV_FAILED_CACHE_CAP = 64u };
typedef struct { float resolution[2], time, dpr, mouse[2], seed, pad; } BpPreviewFrame;
@interface BpPreviewState : NSObject { @public
    id<MTLRenderPipelineState> lastFx; uint8_t lastParams[BP_PV_FX_V2_BYTES];
    os_unfair_lock lock; id<MTLDevice> device;
    id<MTLTexture> baseTex, target, lumaTexture, depthTex, defDepthTex;
    id<MTLRenderPipelineState> copyPso; id<MTLComputePipelineState> lumaPso; id<MTLSamplerState> linSampler;
    NSMutableDictionary<NSNumber *, id<MTLRenderPipelineState>> *shaderCache, *fxCache;
    NSMutableArray<NSNumber *> *shaderOrder, *fxOrder; NSMutableSet<NSNumber *> *compilingKeys, *failedKeys;
    NSNumber *wantedKeys[2]; dispatch_queue_t compileQueues[2];
    dispatch_semaphore_t lumaSem; uint32_t width, height; uint64_t bytes, depthBytes, lastLumaMs;
    _Atomic uint32_t lumaBits; _Atomic uint64_t gen; bool hasLuma, compilePending, destroyed;
} @end
@implementation BpPreviewState @end
static uint64_t bp_preview_ms(void) { return (uint64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL); }
static uint64_t bp_pv_hash(const char *s, size_t n) {
    uint64_t h = 14695981039346656037ULL; for (size_t i = 0; i < n; i++) { h ^= (uint8_t)s[i]; h *= 1099511628211ULL; } return h ^ (uint64_t)n;
}
static float bp_pv_clamp01(float f) { return isfinite(f) ? fminf(1.0f, fmaxf(0.0f, f)) : 0.0f; }
static float bp_pv_load_luma(BpPreviewState *st) {
    uint32_t b = atomic_load_explicit(&st->lumaBits, memory_order_acquire); float f = 0; memcpy(&f, &b, 4u); return bp_pv_clamp01(f);
}
static void bp_pv_store_luma(BpPreviewState *st, float f) {
    float c = bp_pv_clamp01(f); uint32_t b = 0; memcpy(&b, &c, 4u); atomic_store_explicit(&st->lumaBits, b, memory_order_release);
}
static void bp_pv_sanitize_fx(uint8_t fxp[BP_PV_FX_V2_BYTES]) {
    float v[64]; memcpy(v, fxp, sizeof(v)); static const float def[16] = {0,64,0.75f,4,0,0,0,0,0,0.5f,0.85f,1,1,1,1,0};
    for (int i = 0; i < 64; i++) if (!isfinite(v[i])) v[i] = i < 16 ? def[i] : (i == 34 || i == 47 ? 1.0f : 0.0f); memcpy(fxp, v, sizeof(v));
}
static const char *bp_pv_helper_msl =
    "#include <metal_stdlib>\nusing namespace metal;\n"
    "kernel void luma8(texture2d<float,access::sample> src[[texture(0)]],sampler samp[[sampler(0)]],\n"
    " texture2d<float,access::write> dst[[texture(1)]],uint2 gid[[thread_position_in_grid]]){\n"
    " if(gid.x>=8||gid.y>=8)return; float2 uv=(float2(gid)+0.5)/8.0,dim=float2(max(src.get_width(),1u),max(src.get_height(),1u));\n"
    " float sum=0.0; for(int y=0;y<4;y++)for(int x=0;x<4;x++)\n"
    "  sum+=dot(src.sample(samp,clamp(uv+(float2(float(x),float(y))-1.5)/dim,float2(0.0),float2(1.0))).rgb,float3(0.2126,0.7152,0.0722));\n"
    " dst.write(float4(sum/16.0),gid);}\n"
    "vertex float4 cp_vs(uint vid[[vertex_id]]){float2 p=float2(float((vid<<1u)&2u),float(vid&2u));return float4(p*2.0-1.0,0.0,1.0);}\n"
    "fragment float4 cp_fs(float4 pos[[position]],constant float2 &res[[buffer(0)]],texture2d<float> tex[[texture(0)]],sampler samp[[sampler(0)]]){\n"
    " return float4(tex.sample(samp,clamp(pos.xy/max(res,float2(1.0)),float2(0.0),float2(1.0))).rgb,1.0);}\n";
void *bp_ui_metal_preview_create(void) {
    BpPreviewState *st = [BpPreviewState new]; if (!st) return NULL;
    st->lock = (os_unfair_lock)OS_UNFAIR_LOCK_INIT;
    st->shaderCache = [NSMutableDictionary dictionary]; st->fxCache = [NSMutableDictionary dictionary];
    st->shaderOrder = [NSMutableArray array]; st->fxOrder = [NSMutableArray array];
    st->compilingKeys = [NSMutableSet set]; st->failedKeys = [NSMutableSet set];
    dispatch_queue_attr_t attr = dispatch_queue_attr_make_with_qos_class(DISPATCH_QUEUE_SERIAL, QOS_CLASS_USER_INITIATED, 0);
    st->compileQueues[0] = dispatch_queue_create("rastra.ui.preview.shader", attr); st->compileQueues[1] = dispatch_queue_create("rastra.ui.preview.fx", attr);
    st->lumaSem = dispatch_semaphore_create(1); return (__bridge_retained void *)st;
}
static void bp_preview_clear_locked(BpPreviewState *st) {
    atomic_fetch_add_explicit(&st->gen, 1u, memory_order_acq_rel); [st->failedKeys removeAllObjects];
    st->wantedKeys[0] = nil; st->wantedKeys[1] = nil; st->compilePending = false;
    st->lastFx = nil; st->baseTex = nil; st->target = nil; st->lumaTexture = nil;
    st->width = st->height = 0; st->bytes = 0; st->lastLumaMs = 0; st->hasLuma = false; bp_pv_store_luma(st, 0.0f);
}
static void bp_pv_reset_caches_locked(BpPreviewState *st) {
    [st->shaderCache removeAllObjects]; [st->fxCache removeAllObjects]; [st->shaderOrder removeAllObjects];
    [st->fxOrder removeAllObjects]; [st->compilingKeys removeAllObjects]; [st->failedKeys removeAllObjects];
    st->copyPso = nil; st->lumaPso = nil; st->linSampler = nil; st->depthTex = nil; st->defDepthTex = nil; st->depthBytes = 0;
}
void bp_ui_metal_preview_destroy(void *opaque) {
    if (!opaque) return; BpPreviewState *st = (__bridge_transfer BpPreviewState *)opaque;
    os_unfair_lock_lock(&st->lock); st->destroyed = true; dispatch_semaphore_t sem = st->lumaSem;
    bp_preview_clear_locked(st); os_unfair_lock_unlock(&st->lock);
    if (sem) { dispatch_semaphore_wait(sem, DISPATCH_TIME_FOREVER); dispatch_semaphore_signal(sem); }
    os_unfair_lock_lock(&st->lock); bp_pv_reset_caches_locked(st); st->device = nil; st->lumaSem = nil; os_unfair_lock_unlock(&st->lock);
}
void bp_ui_metal_preview_clear(void *opaque) {
    BpPreviewState *st = (__bridge BpPreviewState *)opaque; if (!st) return;
    os_unfair_lock_lock(&st->lock); bp_preview_clear_locked(st); os_unfair_lock_unlock(&st->lock);
}
static id<MTLTexture> bp_pv_mk_r8(id<MTLDevice> dev, const uint8_t *r8, uint32_t w, uint32_t h) {
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:w height:h mipmapped:NO];
    d.usage = MTLTextureUsageShaderRead; d.storageMode = MTLStorageModeShared; id<MTLTexture> tex = [dev newTextureWithDescriptor:d];
    if (tex && r8) [tex replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:r8 bytesPerRow:w]; return tex;
}
static id<MTLRenderPipelineState> bp_pv_compile_pso(id<MTLDevice> dev, NSString *src, NSString *vsName, NSString *fsName) {
    NSError *error = nil; MTLCompileOptions *opts = [MTLCompileOptions new]; opts.fastMathEnabled = NO;
    id<MTLLibrary> lib = [dev newLibraryWithSource:src options:opts error:&error];
    id<MTLFunction> vs = lib ? [lib newFunctionWithName:vsName] : nil, fs = lib ? [lib newFunctionWithName:fsName] : nil;
    if (!vs || !fs) {
        fprintf(stderr, "rastra UI: preview MSL (%s/%s): %s\n", vsName.UTF8String, fsName.UTF8String,
            error.localizedDescription.UTF8String ?: "missing entry points"); return nil;
    }
    MTLRenderPipelineDescriptor *d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = vs; d.fragmentFunction = fs; d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    id<MTLRenderPipelineState> pso = [dev newRenderPipelineStateWithDescriptor:d error:&error];
    if (!pso) fprintf(stderr, "rastra UI: preview PSO: %s\n", error.localizedDescription.UTF8String ?: "unknown"); return pso;
}
static void bp_pv_cache_insert_locked(BpPreviewState *st, bool isFx, NSNumber *key, id<MTLRenderPipelineState> pso) {
    NSMutableDictionary *c = isFx ? st->fxCache : st->shaderCache; NSMutableArray *order = isFx ? st->fxOrder : st->shaderOrder;
    NSUInteger cap = isFx ? BP_PV_FX_CACHE_CAP : BP_PV_SHADER_CACHE_CAP; NSNumber *want = st->wantedKeys[isFx ? 1 : 0];
    if (!c[key]) {
        while (order.count >= cap) {
            NSUInteger evict = (want && order.count > 1 && [order[0] isEqual:want]) ? 1u : 0u;
            NSNumber *e = order[evict]; [order removeObjectAtIndex:evict]; if (e) [c removeObjectForKey:e];
        }
        [order addObject:key];
    }
    c[key] = pso;
}
static void bp_pv_bind_device_locked(BpPreviewState *st, id<MTLDevice> dev) {
    if (st->device != dev) { bp_preview_clear_locked(st); bp_pv_reset_caches_locked(st); st->device = dev; }
}
BpUiErr bp_ui_metal_preview_upload_depth_r8(void *opaque, id<MTLDevice> device, const uint8_t *r8, uint32_t width, uint32_t height) {
    @autoreleasepool {
        BpPreviewState *st = (__bridge BpPreviewState *)opaque;
        if (!st || !device || (r8 && (!width || !height || width > 4096u || height > 4096u))) return BP_UI_ERR_INVALID_ARG;
        id<MTLTexture> tex = r8 ? bp_pv_mk_r8(device, r8, width, height) : nil; if (r8 && !tex) return BP_UI_ERR_OOM;
        os_unfair_lock_lock(&st->lock); bp_pv_bind_device_locked(st, device);
        if (!st->destroyed && st->device == device) { st->depthTex = tex; st->depthBytes = tex ? (uint64_t)width * height : 0u; }
        os_unfair_lock_unlock(&st->lock); return BP_UI_OK;
    }
}
static void bp_pv_mark_failed_locked(BpPreviewState *st, NSNumber *key) {
    if (st->failedKeys.count >= BP_PV_FAILED_CACHE_CAP) [st->failedKeys removeAllObjects]; [st->failedKeys addObject:key];
}
static id<MTLRenderPipelineState> bp_pv_get_pso(BpPreviewState *st, id<MTLDevice> dev, bool isFx, bool syncMode,
    const char *src, size_t len, NSString *vsName, NSString *fsName, bool *outPending) {
    if (outPending) *outPending = false;
    int ch = isFx ? 1 : 0; NSNumber *key = @(bp_pv_hash(src, len));
    os_unfair_lock_lock(&st->lock); bp_pv_bind_device_locked(st, dev); st->wantedKeys[ch] = key;
    id<MTLRenderPipelineState> cached = (isFx ? st->fxCache : st->shaderCache)[key];
    if (cached) { os_unfair_lock_unlock(&st->lock); return cached; }
    if (!syncMode) {
        if ([st->failedKeys containsObject:key]) { os_unfair_lock_unlock(&st->lock); return nil; }
        BOOL already = [st->compilingKeys containsObject:key]; if (!already) [st->compilingKeys addObject:key];
        dispatch_queue_t q = st->compileQueues[ch] ?: dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0);
        os_unfair_lock_unlock(&st->lock); if (outPending) *outPending = true;
        if (!already) {
            NSString *text = [[NSString alloc] initWithBytes:src length:len encoding:NSUTF8StringEncoding];
            if (!text) {
                os_unfair_lock_lock(&st->lock); [st->compilingKeys removeObject:key]; bp_pv_mark_failed_locked(st, key);
                os_unfair_lock_unlock(&st->lock); if (outPending) *outPending = false; return nil;
            }
            dispatch_async(q, ^{ @autoreleasepool {
                os_unfair_lock_lock(&st->lock);
                bool stillWanted = !st->destroyed && st->device == dev && [st->wantedKeys[ch] isEqual:key];
                if (!stillWanted) { [st->compilingKeys removeObject:key]; os_unfair_lock_unlock(&st->lock); return; }
                os_unfair_lock_unlock(&st->lock);
                id<MTLRenderPipelineState> compiled = bp_pv_compile_pso(dev, text, vsName, fsName);
                os_unfair_lock_lock(&st->lock); [st->compilingKeys removeObject:key];
                bool wake = !st->destroyed && st->device == dev && [st->wantedKeys[ch] isEqual:key];
                if (!st->destroyed && st->device == dev) {
                    if (compiled) bp_pv_cache_insert_locked(st, isFx, key, compiled); else bp_pv_mark_failed_locked(st, key);
                }
                os_unfair_lock_unlock(&st->lock); if (wake) CFRunLoopWakeUp(CFRunLoopGetMain());
            } });
        }
        return nil;
    }
    os_unfair_lock_unlock(&st->lock);
    NSString *text = [[NSString alloc] initWithBytes:src length:len encoding:NSUTF8StringEncoding];
    id<MTLRenderPipelineState> pso = text ? bp_pv_compile_pso(dev, text, vsName, fsName) : nil; if (!pso) return nil;
    os_unfair_lock_lock(&st->lock); if (!st->destroyed && st->device == dev) bp_pv_cache_insert_locked(st, isFx, key, pso);
    os_unfair_lock_unlock(&st->lock); return pso;
}
static BpUiErr bp_pv_ensure_helpers(BpPreviewState *st, id<MTLDevice> dev,
    id<MTLComputePipelineState> *outLumaPso, id<MTLRenderPipelineState> *outCopyPso,
    id<MTLSamplerState> *outSamp, id<MTLTexture> *outDepth) {
    os_unfair_lock_lock(&st->lock); bp_pv_bind_device_locked(st, dev);
    id<MTLComputePipelineState> lp = st->lumaPso; id<MTLRenderPipelineState> cp = st->copyPso;
    id<MTLSamplerState> smp = st->linSampler; id<MTLTexture> dd = st->defDepthTex, dt = st->depthTex;
    os_unfair_lock_unlock(&st->lock);
    if (!lp || !cp || !smp || !dd) {
        NSError *err = nil;
        id<MTLLibrary> lib = (!lp || !cp) ? [dev newLibraryWithSource:[NSString stringWithUTF8String:bp_pv_helper_msl] options:nil error:&err] : nil;
        if ((!lp || !cp) && !lib) return BP_UI_ERR_COMPILE;
        if (!lp) {
            MTLComputePipelineDescriptor *cd = [MTLComputePipelineDescriptor new]; cd.computeFunction = [lib newFunctionWithName:@"luma8"];
            lp = [dev newComputePipelineStateWithDescriptor:cd options:0 reflection:NULL error:&err]; if (!lp) return BP_UI_ERR_COMPILE;
        }
        if (!cp) {
            MTLRenderPipelineDescriptor *rd = [MTLRenderPipelineDescriptor new]; rd.vertexFunction = [lib newFunctionWithName:@"cp_vs"];
            rd.fragmentFunction = [lib newFunctionWithName:@"cp_fs"]; rd.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
            cp = [dev newRenderPipelineStateWithDescriptor:rd error:&err]; if (!cp) return BP_UI_ERR_COMPILE;
        }
        if (!smp) {
            MTLSamplerDescriptor *sd = [MTLSamplerDescriptor new]; sd.minFilter = sd.magFilter = MTLSamplerMinMagFilterLinear;
            sd.sAddressMode = sd.tAddressMode = MTLSamplerAddressModeClampToEdge; smp = [dev newSamplerStateWithDescriptor:sd];
            if (!smp) return BP_UI_ERR_DEVICE;
        }
        if (!dd) { uint8_t mid = 0x80u; dd = bp_pv_mk_r8(dev, &mid, 1u, 1u); if (!dd) return BP_UI_ERR_DEVICE; }
        os_unfair_lock_lock(&st->lock);
        if (!st->destroyed && st->device == dev) { st->lumaPso = lp; st->copyPso = cp; st->linSampler = smp; st->defDepthTex = dd; if (!dt) dt = st->depthTex; }
        os_unfair_lock_unlock(&st->lock);
    }
    *outLumaPso = lp; *outCopyPso = cp; *outSamp = smp; *outDepth = dt ?: dd; return BP_UI_OK;
}
static id<MTLTexture> bp_pv_mk_rt(id<MTLDevice> dev, uint32_t w, uint32_t h) {
    MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
    d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead; d.storageMode = MTLStorageModePrivate; return [dev newTextureWithDescriptor:d];
}
static BpUiErr bp_pv_ensure_targets(BpPreviewState *st, id<MTLDevice> dev, uint32_t w, uint32_t h, bool needBase,
    id<MTLTexture> *outBase, id<MTLTexture> *outTarget, id<MTLTexture> *outLuma) {
    os_unfair_lock_lock(&st->lock); bp_pv_bind_device_locked(st, dev);
    id<MTLTexture> b = (st->width == w && st->height == h) ? st->baseTex : nil;
    id<MTLTexture> t = (st->width == w && st->height == h) ? st->target : nil, l = st->lumaTexture;
    os_unfair_lock_unlock(&st->lock);
    if (!t) t = bp_pv_mk_rt(dev, w, h); if (needBase && !b) b = bp_pv_mk_rt(dev, w, h);
    if (!l) {
        MTLTextureDescriptor *ld = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:8 height:8 mipmapped:NO];
        ld.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite; ld.storageMode = MTLStorageModeShared; l = [dev newTextureWithDescriptor:ld];
    }
    if (!t || (needBase && !b) || !l) return BP_UI_ERR_DEVICE;
    os_unfair_lock_lock(&st->lock);
    if (!st->destroyed && st->device == dev) {
        st->target = t; st->baseTex = needBase ? b : nil; st->lumaTexture = l; st->width = w; st->height = h;
        st->bytes = (uint64_t)w * h * 4u * (needBase ? 2u : 1u) + 64u;
    }
    os_unfair_lock_unlock(&st->lock); *outBase = b; *outTarget = t; *outLuma = l; return BP_UI_OK;
}
static float bp_pv_compute_luma_bytes(id<MTLTexture> lumaTex) {
    uint8_t px[64] = {0}; [lumaTex getBytes:px bytesPerRow:8 fromRegion:MTLRegionMake2D(0, 0, 8, 8) mipmapLevel:0];
    uint32_t sum = 0; for (uint32_t i = 0; i < 64; i++) sum += px[i]; return (float)sum / (64.0f * 255.0f);
}
static void bp_pv_commit_luma_locked(BpPreviewState *st, uint64_t curGen, float lv, uint64_t now, bool setMs) {
    if (st->destroyed || atomic_load_explicit(&st->gen, memory_order_acquire) != curGen) return;
    bp_pv_store_luma(st, lv); st->hasLuma = true; if (setMs) st->lastLumaMs = now;
}
static void bp_pv_encode_luma(id<MTLCommandBuffer> cmd, id<MTLComputePipelineState> lumaPso,
    id<MTLSamplerState> samp, id<MTLTexture> target, id<MTLTexture> lumaTex) {
    id<MTLComputeCommandEncoder> ce = [cmd computeCommandEncoder]; if (!ce) return;
    [ce setComputePipelineState:lumaPso]; [ce setTexture:target atIndex:0]; [ce setTexture:lumaTex atIndex:1];
    [ce setSamplerState:samp atIndex:0]; [ce dispatchThreads:MTLSizeMake(8, 8, 1) threadsPerThreadgroup:MTLSizeMake(8, 8, 1)]; [ce endEncoding];
}
BpUiErr bp_ui_metal_preview_render_ex(void *opaque, id<MTLDevice> device, id<MTLCommandQueue> queue,
    const char *shader_src, size_t shader_len, const uint8_t *params, size_t params_len,
    id<MTLTexture> source_tex, const char *fx_src, size_t fx_len, const uint8_t *fx_params, size_t fx_params_len,
    uint32_t width, uint32_t height, float time_sec, float dpr, bool sync_mode, float *out_luma) {
    @autoreleasepool {
        BpPreviewState *st = (__bridge BpPreviewState *)opaque;
        bool hasShader = shader_src && shader_len > 0, hasFx = fx_src && fx_len > 0;
        bool validFxP = fx_params ? (fx_params_len == BP_PV_FX_V1_BYTES || fx_params_len == BP_PV_FX_V2_BYTES) : (fx_params_len == 0u);
        if (!st || !device || !queue || (!hasShader && !source_tex) || (shader_len && !shader_src)
            || shader_len > BP_HOST_MAX_SHADER_BYTES || (fx_len && !fx_src) || fx_len > BP_HOST_MAX_SHADER_BYTES
            || (params_len && !params) || params_len > BP_HOST_MAX_PARAMS_BYTES || !validFxP
            || !width || !height || width > BP_HOST_MAX_PREVIEW_DIM || height > BP_HOST_MAX_PREVIEW_DIM
            || (uint64_t)width * height * 4u > BP_HOST_MAX_ALLOC_BYTES || !isfinite(time_sec)) return BP_UI_ERR_INVALID_ARG;
        os_unfair_lock_lock(&st->lock); bp_pv_bind_device_locked(st, device); os_unfair_lock_unlock(&st->lock);
        bool shPending = false, fxPending = false;
        id<MTLRenderPipelineState> shaderPso = hasShader
            ? bp_pv_get_pso(st, device, false, sync_mode, shader_src, shader_len, @"shader_vs", @"shader_fs", &shPending) : nil;
        id<MTLRenderPipelineState> fxPso = (!hasShader || shaderPso || shPending) && hasFx
            ? bp_pv_get_pso(st, device, true, sync_mode, fx_src, fx_len, @"fx_vs", @"fx_fs", &fxPending) : nil;
        if ((hasShader && !shaderPso && !shPending) || (hasFx && !fxPso && !fxPending)) {
            os_unfair_lock_lock(&st->lock); st->compilePending = false; os_unfair_lock_unlock(&st->lock); return BP_UI_ERR_COMPILE;
        }
        uint8_t fxp[BP_PV_FX_V2_BYTES] = {0}; os_unfair_lock_lock(&st->lock); st->compilePending = shPending || fxPending;
        bool copyFb = fxPending && !hasShader && source_tex != nil && st->target == nil;
        if (!hasFx || !hasShader) st->lastFx = nil;
        if (fxPending && shaderPso) { fxPso = st->lastFx; hasFx = fxPso != nil; memcpy(fxp, st->lastParams, sizeof(fxp)); }
        else if (copyFb) { hasFx = false; }
        if ((!hasFx || !hasShader) && st->baseTex) { st->baseTex = nil; st->bytes -= (uint64_t)st->width * st->height * 4u; }
        os_unfair_lock_unlock(&st->lock);
        if (shPending || (fxPending && !shaderPso && !copyFb)) { if (out_luma) *out_luma = bp_pv_load_luma(st); return BP_UI_OK; }
        id<MTLComputePipelineState> lumaPso = nil; id<MTLRenderPipelineState> copyPso = nil;
        id<MTLSamplerState> samp = nil; id<MTLTexture> depthTex = nil, baseTex = nil, targetTex = nil, lumaTex = nil;
        BpUiErr err = bp_pv_ensure_helpers(st, device, &lumaPso, &copyPso, &samp, &depthTex); if (err != BP_UI_OK) return err;
        bool needBase = hasShader && hasFx;
        err = bp_pv_ensure_targets(st, device, width, height, needBase, &baseTex, &targetTex, &lumaTex); if (err != BP_UI_OK) return err;
        id<MTLCommandBuffer> cmd = [queue commandBuffer]; if (!cmd) return BP_UI_ERR_DEVICE;
        float safeDpr = (isfinite(dpr) && dpr > 0.0f) ? dpr : 1.0f;
        BpPreviewFrame frame = { {(float)width, (float)height}, time_sec, safeDpr, {0.5f, 0.5f}, 0.0f, 0.0f };
        if (hasShader) {
            MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
            rpd.colorAttachments[0].texture = needBase ? baseTex : targetTex; rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
            rpd.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1); rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
            id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd]; if (!enc) return BP_UI_ERR_DEVICE;
            uint8_t defP[16] = {0}; const void *pb = defP; size_t pl = 16u;
            if (params && params_len >= 16u) { pb = params; pl = params_len; } else if (params && params_len) memcpy(defP, params, params_len);
            [enc setRenderPipelineState:shaderPso]; [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
            [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0]; [enc setFragmentBytes:pb length:pl atIndex:1];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3]; [enc endEncoding];
        }
        id<MTLTexture> pass2In = hasShader ? baseTex : source_tex;
        if (hasFx || (!hasShader && source_tex)) {
            MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor]; rpd.colorAttachments[0].texture = targetTex;
            rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare; rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
            id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd]; if (!enc) return BP_UI_ERR_DEVICE;
            if (hasFx) {
                if (!fxPending) {
                    if (fx_params && fx_params_len) { memcpy(fxp, fx_params, fx_params_len); bp_pv_sanitize_fx(fxp); }
                    else { const float d[16] = {0,64,0.75f,4,0,0,0,0,0,0.5f,0.85f,1,1,1,1,0}; memcpy(fxp, d, 64u); }
                    if (hasShader) {
                        os_unfair_lock_lock(&st->lock); st->lastFx = fxPso; memcpy(st->lastParams, fxp, sizeof(fxp)); os_unfair_lock_unlock(&st->lock);
                    }
                }
                [enc setRenderPipelineState:fxPso]; [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
                [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0]; [enc setFragmentBytes:fxp length:sizeof(fxp) atIndex:1];
                [enc setFragmentTexture:pass2In atIndex:0]; [enc setFragmentTexture:depthTex atIndex:1]; [enc setFragmentSamplerState:samp atIndex:0];
            } else {
                float res2[2] = {(float)width, (float)height}; [enc setRenderPipelineState:copyPso]; [enc setFragmentBytes:res2 length:sizeof(res2) atIndex:0];
                [enc setFragmentTexture:pass2In atIndex:0]; [enc setFragmentSamplerState:samp atIndex:0];
            }
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3]; [enc endEncoding];
        }
        uint64_t now = bp_preview_ms(), curGen = atomic_load_explicit(&st->gen, memory_order_acquire);
        os_unfair_lock_lock(&st->lock);
        bool firstLuma = !st->hasLuma, wantAsync = !firstLuma && (now - st->lastLumaMs >= 500u);
        dispatch_semaphore_t sem = st->lumaSem; os_unfair_lock_unlock(&st->lock);
        if ((firstLuma || wantAsync) && sync_mode) {
            bp_pv_encode_luma(cmd, lumaPso, samp, targetTex, lumaTex); [cmd commit]; [cmd waitUntilCompleted];
            if (cmd.status != MTLCommandBufferStatusCompleted) return BP_UI_ERR_DEVICE;
            float lv = bp_pv_compute_luma_bytes(lumaTex);
            os_unfair_lock_lock(&st->lock); bp_pv_commit_luma_locked(st, curGen, lv, now, true); os_unfair_lock_unlock(&st->lock);
        } else if ((firstLuma || wantAsync) && sem && dispatch_semaphore_wait(sem, DISPATCH_TIME_NOW) == 0) {
            bp_pv_encode_luma(cmd, lumaPso, samp, targetTex, lumaTex);
            [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) { @autoreleasepool {
                if (cb.status == MTLCommandBufferStatusCompleted) {
                    float lv = bp_pv_compute_luma_bytes(lumaTex); os_unfair_lock_lock(&st->lock);
                    bp_pv_commit_luma_locked(st, curGen, lv, 0, false); os_unfair_lock_unlock(&st->lock);
                }
                dispatch_semaphore_signal(sem);
            } }];
            [cmd commit]; os_unfair_lock_lock(&st->lock); st->lastLumaMs = now; os_unfair_lock_unlock(&st->lock);
        } else { [cmd commit]; }
        if (out_luma) *out_luma = bp_pv_load_luma(st); return BP_UI_OK;
    }
}
BpUiErr bp_ui_metal_preview_render(void *opaque, id<MTLDevice> device, id<MTLCommandQueue> queue, const char *source, size_t source_len,
    const uint8_t *params, size_t params_len, uint32_t width, uint32_t height, float time_sec, bool sync_mode, float *out_luma) {
    return bp_ui_metal_preview_render_ex(opaque, device, queue, source, source_len, params, params_len,
        nil, NULL, 0, NULL, 0, width, height, time_sec, 1.0f, sync_mode, out_luma);
}
id<MTLTexture> bp_ui_metal_preview_texture(void *opaque) {
    BpPreviewState *st = (__bridge BpPreviewState *)opaque; if (!st) return nil;
    os_unfair_lock_lock(&st->lock); id<MTLTexture> t = st->target; os_unfair_lock_unlock(&st->lock); return t;
}
uint64_t bp_ui_metal_preview_bytes(void *opaque) {
    BpPreviewState *st = (__bridge BpPreviewState *)opaque; if (!st) return 0;
    os_unfair_lock_lock(&st->lock); uint64_t b = st->bytes + st->depthBytes; os_unfair_lock_unlock(&st->lock); return b;
}
bool bp_ui_metal_preview_pending(const void *opaque) {
    BpPreviewState *st = (__bridge BpPreviewState *)opaque; if (!st) return false;
    os_unfair_lock_lock(&st->lock); bool p = st->compilePending; os_unfair_lock_unlock(&st->lock); return p;
}
