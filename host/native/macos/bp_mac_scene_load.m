#include "bp_mac_scene_private.h"
#include <limits.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

@implementation BpMacSceneLayer
@end
@implementation BpMacScene
@end

static bool bp_scene_flat_layer(NSString *name) {
    if (![name hasPrefix:@"layer_"] || ![name hasSuffix:@".png"]) return false;
    if (name.length < 11u) return false;
    for (NSUInteger i = 6u; i + 4u < name.length; i++) {
        unichar c = [name characterAtIndex:i];
        if (c < '0' || c > '9') return false;
    }
    return true;
}

static NSString *bp_scene_asset_path(NSString *root, NSString *file) {
    char canonicalRoot[PATH_MAX];
    if (!realpath(root.fileSystemRepresentation, canonicalRoot)) return nil;
    NSString *candidate = [root stringByAppendingPathComponent:file];
    char canonicalFile[PATH_MAX];
    if (!realpath(candidate.fileSystemRepresentation, canonicalFile)) return nil;
    NSString *resolvedRoot = [NSString stringWithUTF8String:canonicalRoot];
    NSString *resolvedFile = [NSString stringWithUTF8String:canonicalFile];
    if (![resolvedFile hasPrefix:[resolvedRoot stringByAppendingString:@"/"]]) return nil;
    return resolvedFile;
}

static bool bp_scene_number(id value, float *out) {
    if (![value isKindOfClass:[NSNumber class]]) return false;
    float v = [value floatValue];
    if (!isfinite(v)) return false;
    *out = v;
    return true;
}

static bool bp_scene_vec(id value, float *x, float *y, float dx, float dy) {
    *x = dx;
    *y = dy;
    if (![value isKindOfClass:[NSArray class]] || [(NSArray *)value count] != 2u) return false;
    return bp_scene_number(((NSArray *)value)[0], x) && bp_scene_number(((NSArray *)value)[1], y);
}

static id<MTLTexture> bp_scene_texture(id<MTLDevice> device, NSString *path,
    uint64_t remaining, uint32_t *out_w, uint32_t *out_h) {
    CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    if (!source) return nil;
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(source, 0, NULL);
    NSNumber *pw = props ? (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth) : nil;
    NSNumber *ph = props ? (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight) : nil;
    uint64_t preW = pw ? pw.unsignedLongLongValue : 0u, preH = ph ? ph.unsignedLongLongValue : 0u;
    if (props) CFRelease(props);
    if (preW == 0u || preH == 0u || preW > 16384u || preH > 16384u || preW * preH * 4u > remaining) {
        CFRelease(source);
        return nil;
    }
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) return nil;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (w == 0u || h == 0u || w > 16384u || h > 16384u || (uint64_t)w * h * 4u > remaining) {
        CGImageRelease(image);
        return nil;
    }
    size_t row = w * 4u;
    uint8_t *bgra = calloc(row * h, 1u);
    if (!bgra) { CGImageRelease(image); return nil; }
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = cs ? CGBitmapContextCreate(bgra, w, h, 8u, row, cs,
        kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
    if (!ctx) { free(bgra); if (cs) CGColorSpaceRelease(cs); CGImageRelease(image); return nil; }
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), image);
    CGContextRelease(ctx);
    CGColorSpaceRelease(cs);
    CGImageRelease(image);
    uint8_t *rgba = malloc(row * h);
    if (!rgba) { free(bgra); return nil; }
    for (size_t i = 0u; i < w * h; i++) {
        uint8_t a = bgra[i * 4u + 3u];
        rgba[i * 4u] = a ? (uint8_t)fminf(255.0f, ((unsigned)bgra[i * 4u + 2u] * 255u + a / 2u) / a) : 0u;
        rgba[i * 4u + 1u] = a ? (uint8_t)fminf(255.0f, ((unsigned)bgra[i * 4u + 1u] * 255u + a / 2u) / a) : 0u;
        rgba[i * 4u + 2u] = a ? (uint8_t)fminf(255.0f, ((unsigned)bgra[i * 4u] * 255u + a / 2u) / a) : 0u;
        rgba[i * 4u + 3u] = a;
    }
    free(bgra);
    MTLTextureDescriptor *td = [MTLTextureDescriptor
        texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead;
    td.storageMode = MTLStorageModeShared;
    id<MTLTexture> texture = [device newTextureWithDescriptor:td];
    if (texture) [texture replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:rgba bytesPerRow:row];
    free(rgba);
    if (texture) { *out_w = (uint32_t)w; *out_h = (uint32_t)h; }
    return texture;
}

static const char *bp_scene_msl =
    "#include <metal_stdlib>\nusing namespace metal;\n"
    "struct VOut { float4 pos [[position]]; float2 uv; };\n"
    "struct Layer { float4 rect; float4 color; };\n"
    "vertex VOut scene_vs(uint i [[vertex_id]], constant Layer &l [[buffer(0)]]) {\n"
    " float2 corners[6]={float2(-1,-1),float2(1,-1),float2(1,1),float2(-1,-1),float2(1,1),float2(-1,1)};\n"
    " float2 p=(corners[i]+1.0)*0.5; VOut o;\n"
    " o.pos=float4(l.rect.xy+((p*2.0)-1.0)*l.rect.zw,0,1); o.uv=float2(p.x,1.0-p.y); return o; }\n"
    "fragment float4 scene_fs(VOut in [[stage_in]], constant Layer &l [[buffer(0)]],\n"
    " texture2d<float> tx [[texture(0)]], sampler sm [[sampler(0)]]) {\n"
    " float4 c=tx.sample(sm,in.uv); return float4(c.rgb*l.color.rgb,c.a*l.color.a); }\n";

static id<MTLRenderPipelineState> bp_scene_pso(BpMacScene *scene, id<MTLLibrary> lib,
    MTLPixelFormat format, BOOL additive) {
    MTLRenderPipelineDescriptor *pd = [[MTLRenderPipelineDescriptor alloc] init];
    pd.vertexFunction = [lib newFunctionWithName:@"scene_vs"];
    pd.fragmentFunction = [lib newFunctionWithName:@"scene_fs"];
    pd.colorAttachments[0].pixelFormat = format;
    pd.colorAttachments[0].blendingEnabled = YES;
    pd.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
    pd.colorAttachments[0].destinationRGBBlendFactor = additive ? MTLBlendFactorOne : MTLBlendFactorOneMinusSourceAlpha;
    pd.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorOne;
    pd.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    return [scene.device newRenderPipelineStateWithDescriptor:pd error:NULL];
}

BpErr bp_mac_scene_load_file(NSString *path, BpMacScene **out) {
    if (out) *out = nil;
    if (!path.length) return BP_ERR_INVALID_ARG;
    NSString *root = [path stringByDeletingLastPathComponent];
    NSData *json = [NSData dataWithContentsOfFile:path];
    if (!json || json.length == 0u || json.length > 1048576u) return BP_ERR_INVALID_ARG;
    id doc = [NSJSONSerialization JSONObjectWithData:json options:0 error:NULL];
    if (![doc isKindOfClass:[NSDictionary class]]) return BP_ERR_INVALID_ARG;
    if (![[doc objectForKey:@"v"] isKindOfClass:[NSNumber class]] || [[doc objectForKey:@"v"] intValue] != 1) {
        return BP_ERR_INVALID_ARG;
    }
    NSArray *rawLayers = [doc objectForKey:@"layers"];
    if (![rawLayers isKindOfClass:[NSArray class]] || rawLayers.count > 64u) return BP_ERR_INVALID_ARG;
    BpMacScene *scene = [[BpMacScene alloc] init];
    scene.device = MTLCreateSystemDefaultDevice();
    if (!scene.device) return BP_ERR_UNSUPPORTED;
    scene.queue = [scene.device newCommandQueue];
    if (!scene.queue) return BP_ERR_DEVICE_LOST;
    scene.layers = [NSMutableArray arrayWithCapacity:rawLayers.count];
    scene.clear = MTLClearColorMake(0.06, 0.07, 0.11, 1.0);
    scene.orthoW = 1920.0f;
    scene.orthoH = 1080.0f;
    scene.parallaxEnabled = YES;
    scene.parallaxAmount = 0.5f;
    if ([[doc objectForKey:@"clear"] isKindOfClass:[NSArray class]]) {
        NSArray *c = doc[@"clear"];
        float r, g, b;
        if (c.count == 3u && bp_scene_number(c[0], &r) && bp_scene_number(c[1], &g) && bp_scene_number(c[2], &b)) {
            scene.clear = MTLClearColorMake(fmax(0, fmin(1, r)), fmax(0, fmin(1, g)), fmax(0, fmin(1, b)), 1);
        }
    }
    if ([[doc objectForKey:@"ortho"] isKindOfClass:[NSArray class]]) {
        float w, h;
        if (bp_scene_vec(doc[@"ortho"], &w, &h, scene.orthoW, scene.orthoH) && w > 0 && h > 0) {
            scene.orthoW = w;
            scene.orthoH = h;
        }
    }
    if ([doc[@"parallax_enabled"] isKindOfClass:[NSNumber class]]) {
        scene.parallaxEnabled = [doc[@"parallax_enabled"] boolValue];
    }
    float pa;
    if (bp_scene_number(doc[@"parallax_amount"], &pa)) scene.parallaxAmount = fmaxf(0.0f, fminf(4.0f, pa));
    NSError *error = nil;
    id<MTLLibrary> lib = [scene.device newLibraryWithSource:[NSString stringWithUTF8String:bp_scene_msl]
        options:bp_mac_mtl_compile_options() error:&error];
    id<MTLFunction> vs = lib ? [lib newFunctionWithName:@"scene_vs"] : nil;
    id<MTLFunction> fs = lib ? [lib newFunctionWithName:@"scene_fs"] : nil;
    if (!vs || !fs) {
        fprintf(stderr, "rastra: scene MSL compile error: %s\n",
            error.localizedDescription.UTF8String ?: "missing scene entry points");
        return BP_ERR_COMPILE_FAILED;
    }
    scene.normalPso = bp_scene_pso(scene, lib, MTLPixelFormatRGBA8Unorm, NO);
    scene.additivePso = bp_scene_pso(scene, lib, MTLPixelFormatRGBA8Unorm, YES);
    scene.normalBgraPso = bp_scene_pso(scene, lib, MTLPixelFormatBGRA8Unorm, NO);
    scene.additiveBgraPso = bp_scene_pso(scene, lib, MTLPixelFormatBGRA8Unorm, YES);
    if (!scene.normalPso || !scene.additivePso || !scene.normalBgraPso || !scene.additiveBgraPso) {
        return BP_ERR_COMPILE_FAILED;
    }
    MTLSamplerDescriptor *sampler = [[MTLSamplerDescriptor alloc] init];
    sampler.minFilter = MTLSamplerMinMagFilterLinear;
    sampler.magFilter = MTLSamplerMinMagFilterLinear;
    sampler.sAddressMode = MTLSamplerAddressModeClampToEdge;
    sampler.tAddressMode = MTLSamplerAddressModeClampToEdge;
    scene.sampler = [scene.device newSamplerStateWithDescriptor:sampler];
    if (!scene.sampler) return BP_ERR_DEVICE_LOST;
    uint64_t total = 0u;
    for (id item in rawLayers) {
        if (![item isKindOfClass:[NSDictionary class]]) return BP_ERR_INVALID_ARG;
        NSDictionary *d = item;
        NSString *file = [d[@"file"] isKindOfClass:[NSString class]] ? d[@"file"] : @"";
        if (!bp_scene_flat_layer(file)) return BP_ERR_INVALID_ARG;
        uint32_t tw = 0u, th = 0u;
        NSString *assetPath = bp_scene_asset_path(root, file);
        if (!assetPath) return BP_ERR_INVALID_ARG;
        id<MTLTexture> texture = bp_scene_texture(scene.device, assetPath, 268435456u - total, &tw, &th);
        if (!texture || tw == 0u || th == 0u || (uint64_t)tw * th * 4u > 268435456u - total) {
            return BP_ERR_INVALID_ARG;
        }
        total += (uint64_t)tw * th * 4u;
        BpMacSceneLayer *layer = [[BpMacSceneLayer alloc] init];
        float ox = tw * 0.5f, oy = th * 0.5f, sw = (float)tw, sh = (float)th;
        float sx = 1, sy = 1, alpha = 1, px = 0, py = 0;
        (void)bp_scene_vec(d[@"origin"], &ox, &oy, ox, oy);
        (void)bp_scene_vec(d[@"size"], &sw, &sh, sw, sh);
        (void)bp_scene_vec(d[@"scale"], &sx, &sy, 1, 1);
        (void)bp_scene_vec(d[@"parallax"], &px, &py, 0, 0);
        (void)bp_scene_number(d[@"alpha"], &alpha);
        layer.texture = texture;
        layer.alpha = fmaxf(0.0f, fminf(1.0f, alpha));
        layer.rect = CGRectMake(ox, oy, (sw > 0 ? sw : tw) * sx, (sh > 0 ? sh : th) * sy);
        layer.additive = [d[@"blend"] isKindOfClass:[NSString class]] &&
            [((NSString *)d[@"blend"]).lowercaseString isEqualToString:@"additive"];
        layer.parallaxX = px;
        layer.parallaxY = py;
        float cr = 1.0f, cg = 1.0f, cb = 1.0f;
        if ([d[@"color"] isKindOfClass:[NSArray class]] && [(NSArray *)d[@"color"] count] == 3u) {
            NSArray *colors = d[@"color"];
            (void)bp_scene_number(colors[0], &cr);
            (void)bp_scene_number(colors[1], &cg);
            (void)bp_scene_number(colors[2], &cb);
        }
        layer.color = (BpSceneColor){
            fmaxf(0.0f, fminf(1.0f, cr)), fmaxf(0.0f, fminf(1.0f, cg)), fmaxf(0.0f, fminf(1.0f, cb)), 1.0f
        };
        [scene.layers addObject:layer];
    }
    BOOL animated = NO;
    if (scene.parallaxEnabled && scene.parallaxAmount != 0.0f) {
        for (BpMacSceneLayer *layer in scene.layers) {
            if (layer.parallaxX != 0.0f || layer.parallaxY != 0.0f) { animated = YES; break; }
        }
    }
    scene.staticFrame = !animated;
    if (out) *out = scene;
    return BP_OK;
}
