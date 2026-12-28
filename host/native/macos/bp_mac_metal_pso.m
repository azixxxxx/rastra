#include "bp_mac_internal.h"

#include <math.h>
#include <os/lock.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static os_unfair_lock g_offscreen_lock = OS_UNFAIR_LOCK_INIT;
static id<MTLDevice> g_offscreen_dev = nil;
static id<MTLCommandQueue> g_offscreen_queue = nil;
static uint64_t g_offscreen_pso_hash = 0;
static NSData *g_offscreen_pso_src = nil;
static id<MTLRenderPipelineState> g_offscreen_pso = nil;

id<MTLCommandQueue> bp_mac_offscreen_queue(id<MTLDevice> device) {
    if (!device) return nil;
    os_unfair_lock_lock(&g_offscreen_lock);
    if (g_offscreen_dev != device || !g_offscreen_queue) {
        g_offscreen_dev = device;
        g_offscreen_queue = [device newCommandQueue];
        g_offscreen_pso = nil;
        g_offscreen_pso_src = nil;
        g_offscreen_pso_hash = 0;
    }
    id<MTLCommandQueue> q = g_offscreen_queue;
    os_unfair_lock_unlock(&g_offscreen_lock);
    return q;
}

void bp_mac_offscreen_release(void) {
    os_unfair_lock_lock(&g_offscreen_lock);
    g_offscreen_pso = nil;
    g_offscreen_pso_src = nil;
    g_offscreen_pso_hash = 0;
    g_offscreen_queue = nil;
    g_offscreen_dev = nil;
    os_unfair_lock_unlock(&g_offscreen_lock);
}

MTLCompileOptions *bp_mac_mtl_compile_options(void) {
    MTLCompileOptions *opts = [[MTLCompileOptions alloc] init];
    if (@available(macOS 15.0, *)) {
        opts.mathMode = MTLMathModeSafe;
    } else {
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
        opts.fastMathEnabled = NO;
#pragma clang diagnostic pop
    }
    return opts;
}

static uint64_t bp_fnv1a64(uint64_t seed, const void *data, size_t len) {
    uint64_t h = seed;
    const uint8_t *p = (const uint8_t *)data;
    for (size_t i = 0; i < len; i++) {
        h ^= (uint64_t)p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

static NSURL *bp_mac_pso_cache_url(id<MTLDevice> device, NSString *msl_src, MTLPixelFormat fmt) {
    NSString *home = NSHomeDirectory() ?: @"/tmp";
    NSString *dir = [home stringByAppendingPathComponent:@"Library/Caches/Rastra/pso"];
    NSError *dirErr = nil;
    if (![[NSFileManager defaultManager] createDirectoryAtPath:dir
                                   withIntermediateDirectories:YES
                                                    attributes:@{ NSFilePosixPermissions : @(0700) }
                                                         error:&dirErr]) {
        fprintf(stderr, "rastra: PSO cache dir error: %s\n", dirErr.localizedDescription.UTF8String ?: "unknown");
        return nil;
    }
    const char *devName = device.name.UTF8String ?: "metal";
    const char *srcUtf8 = msl_src.UTF8String ?: "";
    const char *osVersion = NSProcessInfo.processInfo.operatingSystemVersionString.UTF8String ?: "unknown";
    uint32_t fmtTag = (uint32_t)fmt;
    uint64_t h1 = bp_fnv1a64(14695981039346656037ULL, devName, strlen(devName));
    h1 = bp_fnv1a64(h1, osVersion, strlen(osVersion));
    h1 = bp_fnv1a64(h1, &fmtTag, sizeof(fmtTag));
    h1 = bp_fnv1a64(h1, srcUtf8, strlen(srcUtf8));
    uint64_t h2 = bp_fnv1a64(0x9e3779b97f4a7c15ULL, srcUtf8, strlen(srcUtf8));
    h2 = bp_fnv1a64(h2, devName, strlen(devName));
    h2 = bp_fnv1a64(h2, osVersion, strlen(osVersion));
    NSString *fname = [NSString stringWithFormat:@"pso_%016llx%016llx.bin", h1, h2];
    return [NSURL fileURLWithPath:[dir stringByAppendingPathComponent:fname]];
}

id<MTLRenderPipelineState> bp_mac_compile_pso(
    id<MTLDevice> device, NSString *msl_src, MTLPixelFormat pixel_format, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (!device || msl_src.length == 0) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    id<MTLRenderPipelineState> pso = nil;
    @autoreleasepool {
        NSError *err = nil;
        id<MTLLibrary> lib = [device newLibraryWithSource:msl_src options:bp_mac_mtl_compile_options() error:&err];
        if (!lib) {
            fprintf(stderr, "rastra: MSL compile error: %s\n", err.localizedDescription.UTF8String ?: "unknown");
            if (out_err) *out_err = BP_ERR_COMPILE_FAILED;
            return nil;
        }
        id<MTLFunction> vs = [lib newFunctionWithName:@"shader_vs"];
        id<MTLFunction> fs = [lib newFunctionWithName:@"shader_fs"];
        if (!vs || !fs) {
            fprintf(stderr, "rastra: missing shader_vs or shader_fs entry points\n");
            if (out_err) *out_err = BP_ERR_COMPILE_FAILED;
            return nil;
        }

        MTLRenderPipelineDescriptor *pdesc = [[MTLRenderPipelineDescriptor alloc] init];
        pdesc.vertexFunction = vs;
        pdesc.fragmentFunction = fs;
        pdesc.colorAttachments[0].pixelFormat = pixel_format;

        NSURL *cacheURL = bp_mac_pso_cache_url(device, msl_src, pixel_format);
        BOOL cacheHit = NO;
        if (cacheURL && [[NSFileManager defaultManager] fileExistsAtPath:cacheURL.path]) {
            MTLBinaryArchiveDescriptor *bdesc = [[MTLBinaryArchiveDescriptor alloc] init];
            bdesc.url = cacheURL;
            id<MTLBinaryArchive> archive = [device newBinaryArchiveWithDescriptor:bdesc error:NULL];
            if (archive) {
                pdesc.binaryArchives = @[ archive ];
                cacheHit = YES;
            }
        }

        pso = [device newRenderPipelineStateWithDescriptor:pdesc error:&err];
        if (!pso && cacheHit) {
            pdesc.binaryArchives = nil;
            err = nil;
            pso = [device newRenderPipelineStateWithDescriptor:pdesc error:&err];
            cacheHit = NO;
        }
        if (!pso) {
            fprintf(stderr, "rastra: Metal pipeline error: %s\n", err.localizedDescription.UTF8String ?: "unknown");
            if (out_err) *out_err = BP_ERR_COMPILE_FAILED;
            return nil;
        }

        if (!cacheHit && cacheURL) {
            MTLBinaryArchiveDescriptor *wdesc = [[MTLBinaryArchiveDescriptor alloc] init];
            wdesc.url = nil;
            id<MTLBinaryArchive> archive = [device newBinaryArchiveWithDescriptor:wdesc error:NULL];
            if (archive && [archive addRenderPipelineFunctionsWithDescriptor:pdesc error:NULL]) {
                NSString *tmpPath = [cacheURL.path stringByAppendingFormat:@".tmp.%d.%u", (int)getpid(), (unsigned)arc4random()];
                NSURL *tmpURL = [NSURL fileURLWithPath:tmpPath];
                if ([archive serializeToURL:tmpURL error:NULL]) {
                    if (rename(tmpPath.UTF8String, cacheURL.path.UTF8String) != 0) {
                        fprintf(stderr, "rastra: PSO cache rename failed: %s\n", strerror(errno));
                        (void)unlink(tmpPath.UTF8String);
                    }
                } else {
                    (void)unlink(tmpPath.UTF8String);
                }
            }
        }
    }
    return pso;
}

BpErr bp_host_render_shader_png(
    const char *msl_src, size_t msl_len, const uint8_t *params, size_t params_len,
    int32_t width, int32_t height, float time_sec, const char *out_png_path
) {
    if (!msl_src || msl_len == 0 || msl_len > BP_HOST_MAX_SHADER_BYTES ||
        !out_png_path || out_png_path[0] == '\0' || (!params && params_len > 0) ||
        !isfinite(time_sec) || width <= 0 || height <= 0) {
        return BP_ERR_INVALID_ARG;
    }
    if ((size_t)width > BP_HOST_MAX_IMAGE_DIM || (size_t)height > BP_HOST_MAX_IMAGE_DIM ||
        (uint64_t)width * (uint64_t)height > 67108864ULL) {
        return BP_ERR_INVALID_ARG;
    }
    @autoreleasepool {
        NSString *incoming = [[NSString alloc] initWithBytes:msl_src length:msl_len encoding:NSUTF8StringEncoding];
        if (!incoming) return BP_ERR_INVALID_ARG;
        if ([incoming.lowercaseString hasSuffix:@".bp-scene.json"]) {
            if (params_len > 0 && (params_len < 64u || params_len > 64u + BP_HOST_MAX_SHADER_BYTES)) {
                return BP_ERR_INVALID_ARG;
            }
            BpMacFxState *fx = nil;
            if (params && params_len >= 64u) {
                BpErr fxErr = BP_OK;
                fx = bp_mac_fx_create(&fxErr);
                if (!fx) return fxErr;
                if (params_len > 64u) {
                    NSString *fxSource = [[NSString alloc] initWithBytes:params + 64u
                        length:params_len - 64u encoding:NSUTF8StringEncoding];
                    if (!fxSource || bp_mac_fx_set_source(fx, fxSource) != BP_OK) {
                        bp_mac_fx_teardown(fx);
                        return BP_ERR_COMPILE_FAILED;
                    }
                }
                if (bp_mac_fx_set_params(fx, [NSData dataWithBytes:params length:64u]) != BP_OK) {
                    bp_mac_fx_teardown(fx);
                    return BP_ERR_INVALID_ARG;
                }
            }
            BpErr sceneErr = bp_mac_scene_render_png(incoming, width, height, time_sec, fx, out_png_path);
            if (fx) bp_mac_fx_teardown(fx);
            return sceneErr;
        }
        if (params_len > BP_HOST_MAX_PARAMS_BYTES) return BP_ERR_INVALID_ARG;
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) return BP_ERR_UNSUPPORTED;
        id<MTLCommandQueue> queue = bp_mac_offscreen_queue(device);
        if (!queue) return BP_ERR_DEVICE_LOST;

        uint64_t sh_hash = bp_fnv1a64(14695981039346656037ULL, msl_src, msl_len);
        id<MTLRenderPipelineState> pso = nil;
        os_unfair_lock_lock(&g_offscreen_lock);
        if (g_offscreen_dev == device && g_offscreen_pso && g_offscreen_pso_hash == sh_hash &&
            g_offscreen_pso_src && g_offscreen_pso_src.length == msl_len &&
            memcmp(g_offscreen_pso_src.bytes, msl_src, msl_len) == 0) {
            pso = g_offscreen_pso;
        }
        os_unfair_lock_unlock(&g_offscreen_lock);
        if (!pso) {
            NSString *source = [[NSString alloc] initWithBytes:msl_src length:msl_len encoding:NSUTF8StringEncoding];
            if (!source) return BP_ERR_INVALID_ARG;
            BpErr cerr = BP_OK;
            pso = bp_mac_compile_pso(device, source, MTLPixelFormatRGBA8Unorm, &cerr);
            if (!pso) return cerr;
            NSData *srcCopy = [NSData dataWithBytes:msl_src length:msl_len];
            os_unfair_lock_lock(&g_offscreen_lock);
            if (g_offscreen_dev == device) {
                g_offscreen_pso = pso;
                g_offscreen_pso_src = srcCopy;
                g_offscreen_pso_hash = sh_hash;
            }
            os_unfair_lock_unlock(&g_offscreen_lock);
        }

        size_t row_bytes = (size_t)width * 4u;
        uint8_t *rgba = (uint8_t *)malloc(row_bytes * (size_t)height);
        if (!rgba) return BP_ERR_INTERNAL;
        @autoreleasepool {
            MTLTextureDescriptor *tdesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
                                                                                             width:(NSUInteger)width
                                                                                            height:(NSUInteger)height
                                                                                         mipmapped:NO];
            tdesc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            tdesc.storageMode = MTLStorageModeShared;
            id<MTLTexture> tex = [device newTextureWithDescriptor:tdesc];
            if (!tex) { free(rgba); return BP_ERR_DEVICE_LOST; }

            id<MTLCommandBuffer> cmd = [queue commandBuffer];
            MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
            rpd.colorAttachments[0].texture = tex;
            rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
            rpd.colorAttachments[0].clearColor = MTLClearColorMake(0.0, 0.0, 0.0, 1.0);
            rpd.colorAttachments[0].storeAction = MTLStoreActionStore;

            id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
            [enc setRenderPipelineState:pso];
            BpShaderFrame frame = { (float)width, (float)height, time_sec, 1.0f, 0.5f, 0.5f, 0.0f, 0.0f };
            [enc setVertexBytes:&frame length:sizeof(frame) atIndex:0];
            [enc setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
            uint8_t zero_params[16] = {0};
            const void *pbytes = zero_params;
            NSUInteger plen = sizeof(zero_params);
            if (params && params_len >= 16u) {
                pbytes = params;
                plen = (NSUInteger)params_len;
            } else if (params && params_len > 0) {
                memcpy(zero_params, params, params_len);
            }
            [enc setFragmentBytes:pbytes length:plen atIndex:1];
            [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
            [enc endEncoding];
            [cmd commit];
            [cmd waitUntilCompleted];
            if (cmd.status != MTLCommandBufferStatusCompleted) { free(rgba); return BP_ERR_DEVICE_LOST; }

            [tex getBytes:rgba bytesPerRow:row_bytes
               fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height) mipmapLevel:0];
        }
        bool ok = bp_mac_write_png_rgba(rgba, width, height, out_png_path);
        free(rgba);
        return ok ? BP_OK : BP_ERR_IO;
    }
}
