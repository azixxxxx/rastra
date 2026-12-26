#import <Metal/Metal.h>
#import <Foundation/Foundation.h>
#import <os/lock.h>
#include "bp_ui.h"
#include "bp_ui_metal_preview.h"
#include "../bp_host.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>

typedef struct { float resolution[2], time, dt, mouse[2], speed, pad; } BpPreviewFrame;
typedef struct BpPreviewState {
    os_unfair_lock lock;
    __strong id<MTLDevice> device;
    __strong id<MTLTexture> target, lumaTexture;
    __strong id<MTLRenderPipelineState> pso;
    __strong id<MTLComputePipelineState> lumaPso;
    __strong id<MTLLibrary> lumaLibrary;
    __strong id<MTLSamplerState> lumaSampler;
    __strong NSString *source;
    uint32_t width, height;
    uint64_t bytes, lastLumaMs;
    float luma;
    bool hasLuma;
} BpPreviewState;

static uint64_t bp_preview_ms(void) {
    return (uint64_t)(clock_gettime_nsec_np(CLOCK_UPTIME_RAW) / 1000000ULL);
}

static const char *bp_preview_luma_msl =
    "#include <metal_stdlib>\n"
    "using namespace metal;\n"
    "kernel void luma8(texture2d<float, access::sample> src [[texture(0)]],\n"
    " sampler samp [[sampler(0)]], texture2d<float, access::write> dst [[texture(1)]],\n"
    " uint2 gid [[thread_position_in_grid]]) {\n"
    " if (gid.x >= 8 || gid.y >= 8) return;\n"
    " float2 uv = (float2(gid) + 0.5) / 8.0; float sum = 0.0;\n"
    " for (int y=0;y<4;y++) for (int x=0;x<4;x++) {\n"
    "  float3 c = src.sample(samp, uv + (float2(float(x),float(y))-1.5)/float2(src.get_width(),src.get_height())).rgb;\n"
    "  sum += dot(c, float3(0.2126,0.7152,0.0722));\n"
    " }\n"
    " dst.write(float4(sum/16.0), gid);\n"
    "}\n";

void *bp_ui_metal_preview_create(void) {
    BpPreviewState *state = (BpPreviewState *)calloc(1u, sizeof(*state));
    if (state) state->lock = (os_unfair_lock)OS_UNFAIR_LOCK_INIT;
    return state;
}

static void bp_preview_clear_locked(BpPreviewState *state) {
    state->target = nil; state->lumaTexture = nil; state->lumaPso = nil;
    state->lumaLibrary = nil; state->lumaSampler = nil;
    state->width = state->height = 0; state->bytes = 0;
    state->lastLumaMs = 0; state->hasLuma = false; state->luma = 0;
}

void bp_ui_metal_preview_destroy(void *opaque) {
    BpPreviewState *state = (BpPreviewState *)opaque;
    if (!state) return;
    bp_preview_clear_locked(state);
    state->pso = nil; state->source = nil; state->device = nil;
    free(state);
}

void bp_ui_metal_preview_clear(void *opaque) {
    BpPreviewState *state = (BpPreviewState *)opaque;
    if (!state) return;
    os_unfair_lock_lock(&state->lock);
    bp_preview_clear_locked(state);
    os_unfair_lock_unlock(&state->lock);
}

static BpUiErr bp_preview_pipeline(BpPreviewState *state, id<MTLDevice> device, NSString *source) {
    if (state->device == device && state->pso && [state->source isEqualToString:source]) return BP_UI_OK;
    NSError *error = nil;
    MTLCompileOptions *options = [MTLCompileOptions new];
    options.fastMathEnabled = NO;
    id<MTLLibrary> library = [device newLibraryWithSource:source options:options error:&error];
    id<MTLFunction> vs = library ? [library newFunctionWithName:@"shader_vs"] : nil;
    id<MTLFunction> fs = library ? [library newFunctionWithName:@"shader_fs"] : nil;
    if (!vs || !fs) {
        fprintf(stderr, "rastra UI: preview MSL: %s\n", error.localizedDescription.UTF8String ?: "missing entry points");
        return BP_UI_ERR_COMPILE;
    }
    MTLRenderPipelineDescriptor *desc = [MTLRenderPipelineDescriptor new];
    desc.vertexFunction = vs; desc.fragmentFunction = fs;
    desc.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    id<MTLRenderPipelineState> pso = [device newRenderPipelineStateWithDescriptor:desc error:&error];
    if (!pso) {
        fprintf(stderr, "rastra UI: preview pipeline: %s\n", error.localizedDescription.UTF8String ?: "unknown");
        return BP_UI_ERR_COMPILE;
    }
    state->device = device; state->source = source; state->pso = pso;
    return BP_UI_OK;
}

static BpUiErr bp_preview_target(BpPreviewState *state, id<MTLDevice> device, uint32_t width, uint32_t height) {
    if (state->target && state->device == device && state->width == width && state->height == height) return BP_UI_OK;
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
        width:width height:height mipmapped:NO];
    desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    desc.storageMode = MTLStorageModePrivate;
    id<MTLTexture> target = [device newTextureWithDescriptor:desc];
    if (!target) return BP_UI_ERR_DEVICE;
    state->target = target; state->width = width; state->height = height;
    state->bytes = (uint64_t)width * height * 4u + (state->lumaTexture ? 64u : 0u);
    return BP_UI_OK;
}

static BpUiErr bp_preview_read_luma(BpPreviewState *state, id<MTLDevice> device, id<MTLCommandBuffer> cmd) {
    if (!state->lumaTexture) {
        MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm
            width:8 height:8 mipmapped:NO];
        desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
        desc.storageMode = MTLStorageModeShared;
        state->lumaTexture = [device newTextureWithDescriptor:desc];
        if (!state->lumaTexture) return BP_UI_ERR_DEVICE;
        state->bytes += 64u;
    }
    if (!state->lumaLibrary) {
        NSError *error = nil;
        state->lumaLibrary = [device newLibraryWithSource:[NSString stringWithUTF8String:bp_preview_luma_msl]
            options:nil error:&error];
        if (!state->lumaLibrary) {
            fprintf(stderr, "rastra UI: luma MSL: %s\n", error.localizedDescription.UTF8String ?: "unknown");
            return BP_UI_ERR_COMPILE;
        }
        id<MTLFunction> fn = [state->lumaLibrary newFunctionWithName:@"luma8"];
        MTLComputePipelineDescriptor *desc = [MTLComputePipelineDescriptor new];
        desc.computeFunction = fn;
        state->lumaPso = [device newComputePipelineStateWithDescriptor:desc options:0 reflection:NULL error:&error];
        if (!state->lumaPso) return BP_UI_ERR_COMPILE;
    }
    if (!state->lumaSampler) {
        MTLSamplerDescriptor *sampler = [MTLSamplerDescriptor new];
        sampler.minFilter = MTLSamplerMinMagFilterLinear; sampler.magFilter = sampler.minFilter;
        state->lumaSampler = [device newSamplerStateWithDescriptor:sampler];
        if (!state->lumaSampler) return BP_UI_ERR_DEVICE;
    }
    id<MTLComputeCommandEncoder> enc = [cmd computeCommandEncoder];
    if (!enc) return BP_UI_ERR_DEVICE;
    [enc setComputePipelineState:state->lumaPso];
    [enc setTexture:state->target atIndex:0]; [enc setTexture:state->lumaTexture atIndex:1];
    [enc setSamplerState:state->lumaSampler atIndex:0];
    [enc dispatchThreads:MTLSizeMake(8,8,1) threadsPerThreadgroup:MTLSizeMake(8,8,1)];
    [enc endEncoding];
    [cmd commit]; [cmd waitUntilCompleted];
    if (cmd.status != MTLCommandBufferStatusCompleted) return BP_UI_ERR_DEVICE;
    uint8_t pixels[64] = {0};
    [state->lumaTexture getBytes:pixels bytesPerRow:8 fromRegion:MTLRegionMake2D(0,0,8,8) mipmapLevel:0];
    uint32_t sum = 0; for (uint32_t i = 0; i < 64; i++) sum += pixels[i];
    state->luma = (float)sum / (64.0f * 255.0f);
    state->hasLuma = true;
    return BP_UI_OK;
}

static BpUiErr bp_preview_render_impl(void *opaque, id<MTLDevice> device, id<MTLCommandQueue> queue,
    const char *source, size_t source_len, const uint8_t *params, size_t params_len,
    uint32_t width, uint32_t height, float time_sec, float *out_luma) {
    BpPreviewState *state = (BpPreviewState *)opaque;
    if (!state || !device || !queue || !source || !source_len || source_len > BP_HOST_MAX_SHADER_BYTES ||
        !width || !height || width > BP_HOST_MAX_PREVIEW_DIM || height > BP_HOST_MAX_PREVIEW_DIM ||
        (uint64_t)width * height * 4u > BP_HOST_MAX_ALLOC_BYTES || params_len > BP_HOST_MAX_PARAMS_BYTES ||
        (!params && params_len) || !isfinite(time_sec)) return BP_UI_ERR_INVALID_ARG;
    NSString *text = [[NSString alloc] initWithBytes:source length:source_len encoding:NSUTF8StringEncoding];
    if (!text) return BP_UI_ERR_INVALID_ARG;
    os_unfair_lock_lock(&state->lock);
    if (state->device != device) bp_preview_clear_locked(state);
    BpUiErr err = bp_preview_pipeline(state, device, text);
    if (err == BP_UI_OK) err = bp_preview_target(state, device, width, height);
    if (err != BP_UI_OK) { os_unfair_lock_unlock(&state->lock); return err; }
    id<MTLCommandBuffer> cmd = [queue commandBuffer];
    if (!cmd) { os_unfair_lock_unlock(&state->lock); return BP_UI_ERR_DEVICE; }
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = state->target;
    rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
    rpd.colorAttachments[0].clearColor = MTLClearColorMake(0,0,0,1);
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    if (!enc) { os_unfair_lock_unlock(&state->lock); return BP_UI_ERR_DEVICE; }
    BpPreviewFrame frame = {{(float)width,(float)height},time_sec,1.0f,{0.5f,0.5f},0.0f,0.0f};
    uint8_t defaults[16] = {0};
    const void *paramBytes = params && params_len ? params : defaults;
    size_t paramLength = params && params_len ? params_len : sizeof(defaults);
    [enc setRenderPipelineState:state->pso];
    [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
    [enc setFragmentBytes:paramBytes length:paramLength atIndex:1];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
    uint64_t now = bp_preview_ms();
    bool sample = !state->hasLuma || now - state->lastLumaMs >= 500u;
    if (sample) err = bp_preview_read_luma(state, device, cmd);
    else [cmd commit];
    if (err == BP_UI_OK) {
        if (sample) state->lastLumaMs = now;
        if (out_luma) *out_luma = state->luma;
    }
    os_unfair_lock_unlock(&state->lock);
    return err;
}

BpUiErr bp_ui_metal_preview_render(void *opaque, id<MTLDevice> device, id<MTLCommandQueue> queue,
    const char *source, size_t source_len, const uint8_t *params, size_t params_len,
    uint32_t width, uint32_t height, float time_sec, float *out_luma) {
    @autoreleasepool {
        return bp_preview_render_impl(opaque, device, queue, source, source_len, params, params_len,
            width, height, time_sec, out_luma);
    }
}

id<MTLTexture> bp_ui_metal_preview_texture(void *opaque) {
    BpPreviewState *state = (BpPreviewState *)opaque;
    if (!state) return nil;
    os_unfair_lock_lock(&state->lock);
    id<MTLTexture> texture = state->target;
    os_unfair_lock_unlock(&state->lock);
    return texture;
}

uint64_t bp_ui_metal_preview_bytes(void *opaque) {
    BpPreviewState *state = (BpPreviewState *)opaque;
    if (!state) return 0;
    os_unfair_lock_lock(&state->lock);
    uint64_t bytes = state->bytes;
    os_unfair_lock_unlock(&state->lock);
    return bytes;
}
