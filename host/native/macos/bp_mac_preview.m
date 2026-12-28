#include "bp_mac_internal.h"
#include <CoreVideo/CoreVideo.h>
#include <IOSurface/IOSurface.h>
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>

typedef struct BpPreviewSlot {
    IOSurfaceRef surface;
    id<MTLTexture> surfaceTexture;
    id<MTLTexture> privateTarget;
    uint32_t width;
    uint32_t height;
} BpPreviewSlot;

static os_unfair_lock g_preview_lock = OS_UNFAIR_LOCK_INIT;
static id<MTLDevice> g_preview_device;
static id<MTLRenderPipelineState> g_preview_pso;
static NSString *g_preview_source;
static BpPreviewSlot g_preview_slots[BP_PREVIEW_SLOTS];

static void bp_preview_release_slot(BpPreviewSlot *slot) {
    if (slot->surface) CFRelease(slot->surface);
    slot->surface = NULL;
    slot->surfaceTexture = nil;
    slot->privateTarget = nil;
    slot->width = 0;
    slot->height = 0;
}

static id<MTLRenderPipelineState> bp_preview_pipeline(id<MTLDevice> device, NSString *source, BpErr *out_err) {
    if (!device || source.length == 0) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    if (g_preview_device == device && [g_preview_source isEqualToString:source] && g_preview_pso) return g_preview_pso;
    NSError *error = nil;
    id<MTLLibrary> library = [device newLibraryWithSource:source options:bp_mac_mtl_compile_options() error:&error];
    id<MTLFunction> vs = library ? [library newFunctionWithName:@"shader_vs"] : nil;
    id<MTLFunction> fs = library ? [library newFunctionWithName:@"shader_fs"] : nil;
    if (!vs || !fs) {
        fprintf(stderr, "rastra: preview MSL error: %s\n", error.localizedDescription.UTF8String ?: "missing entry points");
        if (out_err) *out_err = BP_ERR_COMPILE_FAILED;
        return nil;
    }
    MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
    desc.vertexFunction = vs;
    desc.fragmentFunction = fs;
    desc.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    id<MTLRenderPipelineState> pso = [device newRenderPipelineStateWithDescriptor:desc error:&error];
    if (!pso) {
        fprintf(stderr, "rastra: preview pipeline error: %s\n", error.localizedDescription.UTF8String ?: "unknown");
        if (out_err) *out_err = BP_ERR_COMPILE_FAILED;
        return nil;
    }
    g_preview_device = device;
    g_preview_source = source;
    g_preview_pso = pso;
    if (out_err) *out_err = BP_OK;
    return pso;
}

static BpErr bp_preview_prepare_slot(BpPreviewSlot *slot, id<MTLDevice> device, uint32_t width, uint32_t height) {
    if (slot->surface && slot->width == width && slot->height == height && slot->surfaceTexture && slot->privateTarget
        && slot->surfaceTexture.device == device && slot->privateTarget.device == device
        && [slot->privateTarget setPurgeableState:MTLPurgeableStateNonVolatile] != MTLPurgeableStateEmpty) return BP_OK;
    bp_preview_release_slot(slot);
    NSDictionary *properties = @{
        (__bridge NSString *)kIOSurfaceWidth: @(width),
        (__bridge NSString *)kIOSurfaceHeight: @(height),
        (__bridge NSString *)kIOSurfaceBytesPerElement: @4,
        (__bridge NSString *)kIOSurfacePixelFormat: @(kCVPixelFormatType_32RGBA),
    };
    IOSurfaceRef surface = IOSurfaceCreate((__bridge CFDictionaryRef)properties);
    if (!surface) return BP_ERR_DEVICE_LOST;
    MTLTextureDescriptor *sharedDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
        width:width height:height mipmapped:NO];
    sharedDesc.usage = MTLTextureUsageShaderRead;
    sharedDesc.storageMode = MTLStorageModeShared;
    MTLTextureDescriptor *privateDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
        width:width height:height mipmapped:NO];
    privateDesc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    privateDesc.storageMode = MTLStorageModePrivate;
    id<MTLTexture> shared = [device newTextureWithDescriptor:sharedDesc iosurface:surface plane:0];
    id<MTLTexture> target = nil;
    for (int attempt = 0; attempt < 2 && !target; attempt++) {
        id<MTLTexture> candidate = [device newTextureWithDescriptor:privateDesc];
        if (candidate && [candidate setPurgeableState:MTLPurgeableStateNonVolatile] != MTLPurgeableStateEmpty) target = candidate;
    }
    if (!shared || !target) { CFRelease(surface); return BP_ERR_DEVICE_LOST; }
    slot->surface = surface;
    slot->surfaceTexture = shared;
    slot->privateTarget = target;
    slot->width = width;
    slot->height = height;
    return BP_OK;
}

static BpErr bp_preview_render_locked(
    const char *shader_src, size_t shader_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, uint32_t slot,
    uint8_t *out_rgba, size_t out_cap, size_t *out_len
) {
    if (out_len) *out_len = 0;
    if (!shader_src || shader_len == 0 || shader_len > BP_HOST_MAX_SHADER_BYTES || !out_len || !out_rgba
        || slot >= BP_PREVIEW_SLOTS || width <= 0 || height <= 0
        || (uint32_t)width > BP_HOST_MAX_PREVIEW_DIM || (uint32_t)height > BP_HOST_MAX_PREVIEW_DIM
        || params_len > BP_HOST_MAX_PARAMS_BYTES || (!params && params_len) || !isfinite(time_sec)) return BP_ERR_INVALID_ARG;
    size_t needed = (size_t)width * (size_t)height * 4u;
    if (needed > BP_HOST_MAX_ALLOC_BYTES) return BP_ERR_TOO_LARGE;
    *out_len = needed;
    if (out_cap < needed) return BP_ERR_TOO_LARGE;
    *out_len = 0;
    @autoreleasepool {
        NSString *source = [[NSString alloc] initWithBytes:shader_src length:shader_len encoding:NSUTF8StringEncoding];
        if (!source) return BP_ERR_INVALID_ARG;
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return BP_ERR_UNSUPPORTED;
        id<MTLCommandQueue> queue = bp_mac_offscreen_queue(device);
        if (!queue) return BP_ERR_DEVICE_LOST;
        BpErr err = BP_OK;
        id<MTLRenderPipelineState> pso = bp_preview_pipeline(device, source, &err);
        if (!pso) return err;
        err = bp_preview_prepare_slot(&g_preview_slots[slot], device, (uint32_t)width, (uint32_t)height);
        if (err == BP_OK) {
            BpPreviewSlot *ring = &g_preview_slots[slot];
            MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
            rpd.colorAttachments[0].texture = ring->privateTarget;
            rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
        rpd.colorAttachments[0].clearColor = MTLClearColorMake(0.0, 0.0, 0.0, 1.0);
            rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
            id<MTLCommandBuffer> cmd = [queue commandBuffer];
            id<MTLRenderCommandEncoder> enc = cmd ? [cmd renderCommandEncoderWithDescriptor:rpd] : nil;
            if (!cmd || !enc) return BP_ERR_DEVICE_LOST;
            BpShaderFrame frame = { (float)width, (float)height, time_sec, 1.0f, 0.5f, 0.5f, 0.0f, 0.0f };
            uint8_t defaults[16] = {0};
            const void *paramBytes = defaults;
            size_t paramLength = sizeof(defaults);
            if (params && params_len >= 16u) {
                paramBytes = params;
                paramLength = params_len;
            } else if (params && params_len > 0) {
                memcpy(defaults, params, params_len);
            }
            [enc setRenderPipelineState:pso];
            [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
            [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
            [enc setFragmentBytes:paramBytes length:paramLength atIndex:1];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
            [enc endEncoding];
            id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
            [blit copyFromTexture:ring->privateTarget sourceSlice:0 sourceLevel:0
                     sourceOrigin:MTLOriginMake(0, 0, 0) sourceSize:MTLSizeMake(width, height, 1)
                        toTexture:ring->surfaceTexture destinationSlice:0 destinationLevel:0
                destinationOrigin:MTLOriginMake(0, 0, 0)];
            [blit endEncoding];
            [cmd commit];
            [cmd waitUntilCompleted];
            if (cmd.status == MTLCommandBufferStatusCompleted) {
                if (IOSurfaceLock(ring->surface, kIOSurfaceLockReadOnly, NULL) == kIOReturnSuccess) {
                    size_t stride = IOSurfaceGetBytesPerRow(ring->surface);
                    const uint8_t *base = IOSurfaceGetBaseAddress(ring->surface);
                    size_t row = (size_t)width * 4u;
                    if (base && stride >= row) {
                        for (int32_t y = 0; y < height; y++) memcpy(out_rgba + (size_t)y * row, base + (size_t)y * stride, row);
                        if (out_len) *out_len = needed;
                    } else err = BP_ERR_DEVICE_LOST;
                    IOSurfaceUnlock(ring->surface, kIOSurfaceLockReadOnly, NULL);
                } else err = BP_ERR_DEVICE_LOST;
            } else err = BP_ERR_DEVICE_LOST;
            [ring->privateTarget setPurgeableState:MTLPurgeableStateVolatile];
        }
        return err;
    }
}

BpErr bp_host_render_preview_rgba(
    const char *shader_src, size_t shader_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, uint32_t slot,
    uint8_t *out_rgba, size_t out_cap, size_t *out_len
) {
    os_unfair_lock_lock(&g_preview_lock);
    BpErr err = bp_preview_render_locked(shader_src, shader_len, params, params_len,
        width, height, time_sec, slot, out_rgba, out_cap, out_len);
    os_unfair_lock_unlock(&g_preview_lock);
    return err;
}

void bp_host_preview_release(void) {
    os_unfair_lock_lock(&g_preview_lock);
    for (uint32_t i = 0; i < BP_PREVIEW_SLOTS; i++) bp_preview_release_slot(&g_preview_slots[i]);
    g_preview_pso = nil;
    g_preview_source = nil;
    g_preview_device = nil;
    bp_mac_offscreen_release();
    os_unfair_lock_unlock(&g_preview_lock);
}

static bool bp_decode_utf8_path(const char *path) {
    @autoreleasepool { return path && [NSString stringWithUTF8String:path] != nil; }
}

BpErr bp_host_decode_scaled_rgba(
    const char *path, uint32_t max_width, uint32_t max_height,
    uint8_t **out_rgba, size_t *out_len, int32_t *out_width, int32_t *out_height
) {
    if (out_rgba) *out_rgba = NULL;
    if (out_len) *out_len = 0;
    if (out_width) *out_width = 0;
    if (out_height) *out_height = 0;
    if (!bp_decode_utf8_path(path) || path[0] == '\0' || !max_width || !max_height
        || max_width > BP_HOST_MAX_IMAGE_DIM || max_height > BP_HOST_MAX_IMAGE_DIM
        || (!out_rgba && !out_len && !out_width && !out_height)
        || (out_rgba && (!out_len || !out_width || !out_height))) return BP_ERR_INVALID_ARG;
    struct stat info;
    if (stat(path, &info) != 0) return bp_mac_errno_to_err(errno);
    if (!S_ISREG(info.st_mode)) return BP_ERR_INVALID_ARG;
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:[NSString stringWithUTF8String:path]];
        CGImageSourceRef source = url ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL) : NULL;
        if (!source) return BP_ERR_IO;
        CFDictionaryRef raw = CGImageSourceCopyPropertiesAtIndex(source, 0, NULL);
        NSNumber *nw = raw && CFGetTypeID(raw) == CFDictionaryGetTypeID()
            && CFDictionaryGetValue(raw, kCGImagePropertyPixelWidth)
            && CFGetTypeID(CFDictionaryGetValue(raw, kCGImagePropertyPixelWidth)) == CFNumberGetTypeID()
            ? (__bridge NSNumber *)CFDictionaryGetValue(raw, kCGImagePropertyPixelWidth) : nil;
        NSNumber *nh = raw && CFGetTypeID(raw) == CFDictionaryGetTypeID()
            && CFDictionaryGetValue(raw, kCGImagePropertyPixelHeight)
            && CFGetTypeID(CFDictionaryGetValue(raw, kCGImagePropertyPixelHeight)) == CFNumberGetTypeID()
            ? (__bridge NSNumber *)CFDictionaryGetValue(raw, kCGImagePropertyPixelHeight) : nil;
        NSNumber *orientation = raw && CFGetTypeID(raw) == CFDictionaryGetTypeID()
            && CFDictionaryGetValue(raw, kCGImagePropertyOrientation)
            && CFGetTypeID(CFDictionaryGetValue(raw, kCGImagePropertyOrientation)) == CFNumberGetTypeID()
            ? (__bridge NSNumber *)CFDictionaryGetValue(raw, kCGImagePropertyOrientation) : nil;
        uint32_t sourceW = nw ? nw.unsignedIntValue : 0u, sourceH = nh ? nh.unsignedIntValue : 0u;
        if (orientation.intValue >= 5 && orientation.intValue <= 8) { uint32_t swap = sourceW; sourceW = sourceH; sourceH = swap; }
        if (raw) CFRelease(raw);
        if (!sourceW || !sourceH) { CFRelease(source); return BP_ERR_IO; }
        if (sourceW > BP_HOST_MAX_IMAGE_DIM || sourceH > BP_HOST_MAX_IMAGE_DIM) { CFRelease(source); return BP_ERR_TOO_LARGE; }
        double scale = fmin(1.0, fmin((double)max_width / sourceW, (double)max_height / sourceH));
        uint32_t w = (uint32_t)fmax(1.0, fmin((double)max_width, llround((double)sourceW * scale)));
        uint32_t h = (uint32_t)fmax(1.0, fmin((double)max_height, llround((double)sourceH * scale)));
        size_t bytes = (size_t)w * (size_t)h * 4u;
        if (bytes > BP_HOST_MAX_ALLOC_BYTES) { CFRelease(source); return BP_ERR_TOO_LARGE; }
        if (!out_rgba) {
            CFRelease(source);
            if (out_len) *out_len = bytes;
            if (out_width) *out_width = (int32_t)w;
            if (out_height) *out_height = (int32_t)h;
            return BP_OK;
        }
        NSDictionary *options = @{
            (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
            (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
            (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @(MAX(w, h)),
            (__bridge NSString *)kCGImageSourceShouldCache: @NO,
        };
        CGImageRef thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
        CFRelease(source);
        if (!thumbnail) return BP_ERR_IO;
        size_t row = (size_t)w * 4u;
        uint8_t *rgba = calloc(bytes, 1u);
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGContextRef ctx = (rgba && cs) ? CGBitmapContextCreate(rgba, w, h, 8, row, cs,
            kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
        if (!ctx) { if (cs) CGColorSpaceRelease(cs); free(rgba); CGImageRelease(thumbnail); return BP_ERR_IO; }
        CGContextDrawImage(ctx, CGRectMake(0, 0, w, h), thumbnail);
        CGContextRelease(ctx); CGColorSpaceRelease(cs); CGImageRelease(thumbnail);
        for (size_t i = 0; i < (size_t)w * h; i++) {
            uint8_t b = rgba[i * 4u], g = rgba[i * 4u + 1u], r = rgba[i * 4u + 2u], a = rgba[i * 4u + 3u];
            rgba[i * 4u] = a ? (uint8_t)fmin(255.0, ((unsigned)r * 255u + a / 2u) / a) : 0u;
            rgba[i * 4u + 1u] = a ? (uint8_t)fmin(255.0, ((unsigned)g * 255u + a / 2u) / a) : 0u;
            rgba[i * 4u + 2u] = a ? (uint8_t)fmin(255.0, ((unsigned)b * 255u + a / 2u) / a) : 0u;
            rgba[i * 4u + 3u] = a;
        }
        *out_rgba = rgba; *out_len = bytes; *out_width = (int32_t)w; *out_height = (int32_t)h;
        return BP_OK;
    }
}

void bp_host_free(void *ptr) { free(ptr); }
