#include "bp_mac_internal.h"

#include <math.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

@class BpMacSceneTarget;

typedef struct BpSceneColor { float r, g, b, a; } BpSceneColor;
@interface BpMacSceneLayer : NSObject
@property (nonatomic, strong) id<MTLTexture> texture;
@property (nonatomic, assign) CGRect rect;
@property (nonatomic, assign) BpSceneColor color;
@property (nonatomic, assign) float parallaxX;
@property (nonatomic, assign) float parallaxY;
@property (nonatomic, assign) float alpha;
@property (nonatomic, assign) BOOL additive;
@end
@implementation BpMacSceneLayer
@end

@interface BpMacScene : NSObject
@property (nonatomic, strong) id<MTLDevice> device;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) id<MTLRenderPipelineState> normalPso;
@property (nonatomic, strong) id<MTLRenderPipelineState> additivePso;
@property (nonatomic, strong) id<MTLRenderPipelineState> normalBgraPso;
@property (nonatomic, strong) id<MTLRenderPipelineState> additiveBgraPso;
@property (nonatomic, strong) id<MTLSamplerState> sampler;
@property (nonatomic, strong) NSMutableArray<BpMacSceneLayer *> *layers;
@property (nonatomic, assign) MTLClearColor clear;
@property (nonatomic, assign) float orthoW;
@property (nonatomic, assign) float orthoH;
@property (nonatomic, assign) float parallaxAmount;
@property (nonatomic, assign) BOOL parallaxEnabled;
@property (nonatomic, assign) BOOL staticFrame;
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
    *x = dx; *y = dy;
    if (![value isKindOfClass:[NSArray class]] || [(NSArray *)value count] != 2u) return false;
    return bp_scene_number(((NSArray *)value)[0], x) && bp_scene_number(((NSArray *)value)[1], y);
}

static id<MTLTexture> bp_scene_texture(id<MTLDevice> device, NSString *path, uint64_t remaining, uint32_t *out_w, uint32_t *out_h) {
    CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    if (!source) return nil;
    CFDictionaryRef props = CGImageSourceCopyPropertiesAtIndex(source, 0, NULL);
    NSNumber *pw = props ? (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelWidth) : nil;
    NSNumber *ph = props ? (__bridge NSNumber *)CFDictionaryGetValue(props, kCGImagePropertyPixelHeight) : nil;
    uint64_t preW = pw ? pw.unsignedLongLongValue : 0u, preH = ph ? ph.unsignedLongLongValue : 0u;
    if (props) CFRelease(props);
    if (preW == 0u || preH == 0u || preW > 16384u || preH > 16384u || preW * preH * 4u > remaining) { CFRelease(source); return nil; }
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) return nil;
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (w == 0u || h == 0u || w > 16384u || h > 16384u || (uint64_t)w * h * 4u > remaining) { CGImageRelease(image); return nil; }
    size_t row = w * 4u;
    uint8_t *bgra = calloc(row * h, 1u);
    if (!bgra) { CGImageRelease(image); return nil; }
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGContextRef ctx = cs ? CGBitmapContextCreate(bgra, w, h, 8u, row, cs, kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
    if (!ctx) { free(bgra); if (cs) CGColorSpaceRelease(cs); CGImageRelease(image); return nil; }
    CGContextDrawImage(ctx, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), image);
    CGContextRelease(ctx); CGColorSpaceRelease(cs); CGImageRelease(image);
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
    MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead; td.storageMode = MTLStorageModeShared;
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
    "fragment float4 scene_fs(VOut in [[stage_in]], constant Layer &l [[buffer(0)]], texture2d<float> tx [[texture(0)]], sampler sm [[sampler(0)]]) {\n"
    " float4 c=tx.sample(sm,in.uv); return float4(c.rgb*l.color.rgb,c.a*l.color.a); }\n";

static id<MTLRenderPipelineState> bp_scene_pso(BpMacScene *scene, id<MTLLibrary> lib, MTLPixelFormat format, BOOL additive) {
    MTLRenderPipelineDescriptor *pd = [[MTLRenderPipelineDescriptor alloc] init];
    pd.vertexFunction = [lib newFunctionWithName:@"scene_vs"]; pd.fragmentFunction = [lib newFunctionWithName:@"scene_fs"];
    pd.colorAttachments[0].pixelFormat = format; pd.colorAttachments[0].blendingEnabled = YES;
    pd.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
    pd.colorAttachments[0].destinationRGBBlendFactor = additive ? MTLBlendFactorOne : MTLBlendFactorOneMinusSourceAlpha;
    pd.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorOne;
    pd.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    return [scene.device newRenderPipelineStateWithDescriptor:pd error:NULL];
}

static BpErr bp_scene_load(NSString *path, BpMacScene **out) {
    if (out) *out = nil;
    if (!path.length) return BP_ERR_INVALID_ARG;
    NSString *root = [path stringByDeletingLastPathComponent];
    NSData *json = [NSData dataWithContentsOfFile:path];
    if (!json || json.length == 0u || json.length > 1048576u) return BP_ERR_INVALID_ARG;
    id doc = json ? [NSJSONSerialization JSONObjectWithData:json options:0 error:NULL] : nil;
    if (![doc isKindOfClass:[NSDictionary class]]) return BP_ERR_INVALID_ARG;
    if (![[doc objectForKey:@"v"] isKindOfClass:[NSNumber class]] || [[doc objectForKey:@"v"] intValue] != 1) return BP_ERR_INVALID_ARG;
    NSArray *rawLayers = [doc objectForKey:@"layers"];
    if (![rawLayers isKindOfClass:[NSArray class]] || rawLayers.count > 64u) return BP_ERR_INVALID_ARG;
    BpMacScene *scene = [[BpMacScene alloc] init];
    scene.device = MTLCreateSystemDefaultDevice();
    if (!scene.device) return BP_ERR_UNSUPPORTED;
    scene.queue = [scene.device newCommandQueue];
    scene.layers = [NSMutableArray arrayWithCapacity:rawLayers.count];
    scene.clear = MTLClearColorMake(0.06, 0.07, 0.11, 1.0);
    scene.orthoW = 1920.0; scene.orthoH = 1080.0; scene.parallaxEnabled = YES; scene.parallaxAmount = 0.5;
    if ([[doc objectForKey:@"clear"] isKindOfClass:[NSArray class]]) {
        NSArray *c = doc[@"clear"]; float r, g, b;
        if (c.count == 3u && bp_scene_number(c[0], &r) && bp_scene_number(c[1], &g) && bp_scene_number(c[2], &b)) scene.clear = MTLClearColorMake(fmax(0,fmin(1,r)),fmax(0,fmin(1,g)),fmax(0,fmin(1,b)),1);
    }
    if ([[doc objectForKey:@"ortho"] isKindOfClass:[NSArray class]]) {
        float w, h; if (bp_scene_vec(doc[@"ortho"], &w, &h, scene.orthoW, scene.orthoH) && w > 0 && h > 0) { scene.orthoW=w; scene.orthoH=h; }
    }
    if ([doc[@"parallax_enabled"] isKindOfClass:[NSNumber class]]) scene.parallaxEnabled = [doc[@"parallax_enabled"] boolValue];
    float pa; if (bp_scene_number(doc[@"parallax_amount"], &pa)) scene.parallaxAmount = fmaxf(0.0f, fminf(4.0f, pa));
    NSError *error = nil;
    id<MTLLibrary> lib = [scene.device newLibraryWithSource:[NSString stringWithUTF8String:bp_scene_msl] options:bp_mac_mtl_compile_options() error:&error];
    id<MTLFunction> vs = lib ? [lib newFunctionWithName:@"scene_vs"] : nil;
    id<MTLFunction> fs = lib ? [lib newFunctionWithName:@"scene_fs"] : nil;
    if (!vs || !fs) { fprintf(stderr, "bloodpaper: scene MSL compile error: %s\n", error.localizedDescription.UTF8String ?: "missing scene entry points"); return BP_ERR_COMPILE_FAILED; }
    scene.normalPso = bp_scene_pso(scene, lib, MTLPixelFormatRGBA8Unorm, NO);
    scene.additivePso = bp_scene_pso(scene, lib, MTLPixelFormatRGBA8Unorm, YES);
    scene.normalBgraPso = bp_scene_pso(scene, lib, MTLPixelFormatBGRA8Unorm, NO);
    scene.additiveBgraPso = bp_scene_pso(scene, lib, MTLPixelFormatBGRA8Unorm, YES);
    if (!scene.normalPso || !scene.additivePso || !scene.normalBgraPso || !scene.additiveBgraPso) return BP_ERR_COMPILE_FAILED;
    MTLSamplerDescriptor *sampler = [[MTLSamplerDescriptor alloc] init];
    sampler.minFilter = MTLSamplerMinMagFilterLinear; sampler.magFilter = MTLSamplerMinMagFilterLinear;
    sampler.sAddressMode = MTLSamplerAddressModeClampToEdge; sampler.tAddressMode = MTLSamplerAddressModeClampToEdge;
    scene.sampler = [scene.device newSamplerStateWithDescriptor:sampler];
    uint64_t total = 0u;
    for (id item in rawLayers) {
        if (![item isKindOfClass:[NSDictionary class]]) return BP_ERR_INVALID_ARG;
        NSDictionary *d = item; NSString *file = [d[@"file"] isKindOfClass:[NSString class]] ? d[@"file"] : @"";
        if (!bp_scene_flat_layer(file)) return BP_ERR_INVALID_ARG;
        uint32_t tw = 0u, th = 0u;
        NSString *assetPath = bp_scene_asset_path(root, file);
        if (!assetPath) return BP_ERR_INVALID_ARG;
        id<MTLTexture> texture = bp_scene_texture(scene.device, assetPath, 268435456u - total, &tw, &th);
        if (!texture || tw == 0u || th == 0u || (uint64_t)tw * th * 4u > 268435456u - total) return BP_ERR_INVALID_ARG;
        total += (uint64_t)tw * th * 4u;
        BpMacSceneLayer *layer = [[BpMacSceneLayer alloc] init];
        float ox = tw * 0.5f, oy = th * 0.5f, sw = (float)tw, sh = (float)th, sx = 1, sy = 1, alpha = 1, px = 0, py = 0;
        (void)bp_scene_vec(d[@"origin"], &ox, &oy, ox, oy); (void)bp_scene_vec(d[@"size"], &sw, &sh, sw, sh);
        (void)bp_scene_vec(d[@"scale"], &sx, &sy, 1, 1); (void)bp_scene_vec(d[@"parallax"], &px, &py, 0, 0);
        (void)bp_scene_number(d[@"alpha"], &alpha);
        layer.texture = texture; layer.alpha = fmaxf(0.0f, fminf(1.0f, alpha));
        layer.rect = CGRectMake(ox, oy, (sw > 0 ? sw : tw) * sx, (sh > 0 ? sh : th) * sy);
        layer.additive = [d[@"blend"] isKindOfClass:[NSString class]] && [d[@"blend"] isEqualToString:@"additive"];
        layer.parallaxX = px; layer.parallaxY = py;
        float cr = 1.0f, cg = 1.0f, cb = 1.0f;
        if ([d[@"color"] isKindOfClass:[NSArray class]]) {
            NSArray *colors = d[@"color"];
            if (colors.count == 3u) {
                (void)bp_scene_number(colors[0], &cr); (void)bp_scene_number(colors[1], &cg); (void)bp_scene_number(colors[2], &cb);
            }
        }
        layer.color = (BpSceneColor){ fmaxf(0.0f, fminf(1.0f, cr)), fmaxf(0.0f, fminf(1.0f, cg)), fmaxf(0.0f, fminf(1.0f, cb)), 1.0f };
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

static void bp_mac_scene_encode_with_base(BpMacScene *scene, id<MTLCommandBuffer> cmd, id<MTLTexture> destination, id<MTLTexture> __strong *cached_base, BpMacFxState *fx, float time_sec, float dpr) {
    if (!scene || !cmd || !destination) return;
    BOOL useFx = fx && bp_mac_fx_is_active(fx);
    id<MTLTexture> target = destination;
    if (useFx) {
        id<MTLTexture> base = cached_base ? *cached_base : nil;
        if (!base || base.width != destination.width || base.height != destination.height || base.pixelFormat != destination.pixelFormat) {
            MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:destination.pixelFormat width:destination.width height:destination.height mipmapped:NO];
            td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead; td.storageMode = MTLStorageModePrivate;
            base = [scene.device newTextureWithDescriptor:td];
            if (cached_base) *cached_base = base;
        }
        if (!base) return;
        target = base;
    }
    MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor];
    rp.colorAttachments[0].texture = target; rp.colorAttachments[0].loadAction = MTLLoadActionClear;
    rp.colorAttachments[0].clearColor = scene.clear; rp.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rp];
    float sx = (float)destination.width / scene.orthoW, sy = (float)destination.height / scene.orthoH;
    float px = scene.parallaxEnabled ? sinf(time_sec * 0.65f) * 0.035f * scene.orthoW * scene.parallaxAmount : 0.0f;
    float py = scene.parallaxEnabled ? cosf(time_sec * 0.45f) * 0.025f * scene.orthoH * scene.parallaxAmount : 0.0f;
    for (BpMacSceneLayer *l in scene.layers) {
        if (l.rect.size.width <= 0.0f || l.rect.size.height <= 0.0f) continue;
        float cx = (l.rect.origin.x + px * l.parallaxX) * sx;
        float cy = (scene.orthoH - (l.rect.origin.y + py * l.parallaxY)) * sy;
        float hw = l.rect.size.width * sx / (float)destination.width, hh = l.rect.size.height * sy / (float)destination.height;
        float layer[8] = { cx / (float)destination.width * 2.0f - 1.0f, 1.0f - cy / (float)destination.height * 2.0f, hw, hh,
                           l.color.r, l.color.g, l.color.b, l.alpha };
        BOOL bgra = destination.pixelFormat == MTLPixelFormatBGRA8Unorm;
        id<MTLRenderPipelineState> normal = bgra ? scene.normalBgraPso : scene.normalPso;
        id<MTLRenderPipelineState> additive = bgra ? scene.additiveBgraPso : scene.additivePso;
        [enc setRenderPipelineState:l.additive ? additive : normal];
        [enc setVertexBytes:layer length:sizeof(layer) atIndex:0]; [enc setFragmentBytes:layer length:sizeof(layer) atIndex:0];
        [enc setFragmentTexture:l.texture atIndex:0]; [enc setFragmentSamplerState:scene.sampler atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
    }
    [enc endEncoding];
    if (useFx) bp_mac_fx_encode(fx, cmd, target, destination, time_sec, dpr, 0.5f, 0.5f);
}

void bp_mac_scene_encode(BpMacScene *scene, id<MTLCommandBuffer> cmd, id<MTLTexture> destination, BpMacFxState *fx, float time_sec, float dpr) {
    bp_mac_scene_encode_with_base(scene, cmd, destination, NULL, fx, time_sec, dpr);
}

BpErr bp_mac_scene_render_png(NSString *path, int32_t width, int32_t height, float time_sec, BpMacFxState *fx, const char *out_path) {
    if (width <= 0 || height <= 0 || width > 16384 || height > 16384 || (uint64_t)width * height > 67108864u) return BP_ERR_INVALID_ARG;
    BpMacScene *scene = nil; BpErr err = bp_scene_load(path, &scene); if (err != BP_OK || !scene) return err;
    MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
    td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead; td.storageMode = MTLStorageModeShared;
    id<MTLTexture> dst = [scene.device newTextureWithDescriptor:td]; if (!dst) return BP_ERR_DEVICE_LOST;
    id<MTLCommandBuffer> cmd = [scene.queue commandBuffer];
    bp_mac_scene_encode(scene, cmd, dst, fx, time_sec, 1.0f); [cmd commit]; [cmd waitUntilCompleted];
    if (cmd.status != MTLCommandBufferStatusCompleted) return BP_ERR_DEVICE_LOST;
    size_t row = (size_t)width * 4u; uint8_t *rgba = malloc(row * height); if (!rgba) return BP_ERR_INTERNAL;
    [dst getBytes:rgba bytesPerRow:row fromRegion:MTLRegionMake2D(0,0,(NSUInteger)width,(NSUInteger)height) mipmapLevel:0];
    bool ok = bp_mac_write_png_rgba(rgba, width, height, out_path); free(rgba); return ok ? BP_OK : BP_ERR_IO;
}

@interface BpMacSceneTarget : BpMediaTarget
@property (nonatomic, strong) BpMacScene *scene;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) BpMacFxState *fxState;
@property (nonatomic, strong) id<MTLTexture> baseTexture;
@property (nonatomic, assign) BOOL oneShot;
@property (nonatomic, assign) BOOL rendered;
@end
@implementation BpMacSceneTarget
- (void)step:(NSTimer *)timer {
    (void)timer;
    if (self.displayPaused || self.globalPaused || self.rendered) return;
    @autoreleasepool {
        CGSize size = self.metalLayer.drawableSize;
        NSRect bounds = self.window.contentView.bounds;
        CGFloat scale = self.window.screen ? self.window.screen.backingScaleFactor : 1.0;
        if (size.width != bounds.size.width * scale * self.renderScale || size.height != bounds.size.height * scale * self.renderScale) {
            self.metalLayer.drawableSize = CGSizeMake(fmax(1, round(bounds.size.width * scale * self.renderScale)), fmax(1, round(bounds.size.height * scale * self.renderScale)));
        }
        id<CAMetalDrawable> drawable = [self.metalLayer nextDrawable]; if (!drawable) return;
        id<MTLCommandBuffer> cmd = [self.queue commandBuffer];
        id<MTLTexture> base = self.baseTexture;
        bp_mac_scene_encode_with_base(self.scene, cmd, drawable.texture, &base, self.fxState, (float)CACurrentMediaTime(), (float)self.metalLayer.contentsScale);
        self.baseTexture = base;
        [cmd presentDrawable:drawable]; [cmd commit];
        if (self.oneShot) { self.rendered = YES; [timer invalidate]; self.displayLink = nil; }
    }
}
- (void)requestRedraw {
    self.rendered = NO;
    [self.displayLink invalidate];
    self.displayLink = [NSTimer scheduledTimerWithTimeInterval:self.scene.staticFrame && bp_mac_fx_is_static_grain(self.fxState) ? 1.0/24.0 : 1.0/60.0
        target:self selector:@selector(step:) userInfo:nil repeats:YES];
}
@end

void bp_mac_scene_set_fx(BpMediaRenderer *renderer, BpMacFxState *fx) {
    if (!renderer || renderer.kind != BP_MODE_SCENE) return;
    for (BpMediaTarget *base in renderer.targets) {
        if ([base isKindOfClass:[BpMacSceneTarget class]]) {
            BpMacSceneTarget *target = (BpMacSceneTarget *)base;
            target.fxState = fx;
            target.oneShot = target.scene.staticFrame && !bp_mac_fx_is_static_grain(fx);
            [target requestRedraw];
        }
    }
}

BpMediaRenderer *bp_mac_scene_attach(NSArray<BpWallpaperWindow *> *windows, NSString *path, BpMacFxState *fx, BpErr *out_err) {
    BpMacScene *scene = nil; BpErr err = bp_scene_load(path, &scene); if (err != BP_OK) { if (out_err) *out_err = err; return nil; }
    BpMediaRenderer *r = [[BpMediaRenderer alloc] init]; r.kind = BP_MODE_SCENE; r.targets = [NSMutableArray array];
    for (BpWallpaperWindow *win in windows) {
        BpMacSceneTarget *t = [[BpMacSceneTarget alloc] init]; t.window = win; t.displayId = win.bpDisplayId ?: @"cg-0"; t.scene = scene; t.queue = scene.queue; t.fxState = fx;
        t.renderScale = 0.75f;
        CAMetalLayer *layer = [CAMetalLayer layer]; layer.device = scene.device; layer.pixelFormat = MTLPixelFormatBGRA8Unorm; layer.framebufferOnly = YES;
        layer.maximumDrawableCount = 2;
        layer.frame = win.contentView.bounds; layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        layer.contentsScale = win.screen ? win.screen.backingScaleFactor : 1.0;
        const CGFloat renderScale = 0.75;
        layer.drawableSize = CGSizeMake(fmax(1,round(layer.frame.size.width*layer.contentsScale*renderScale)),fmax(1,round(layer.frame.size.height*layer.contentsScale*renderScale)));
        t.metalLayer = layer;
        t.oneShot = scene.staticFrame && !bp_mac_fx_is_static_grain(fx);
        t.displayLink = [NSTimer scheduledTimerWithTimeInterval:scene.staticFrame && bp_mac_fx_is_static_grain(fx) ? 1.0/24.0 : 1.0/60.0 target:t selector:@selector(step:) userInfo:nil repeats:YES];
        [win.contentView.layer addSublayer:layer]; [r.targets addObject:t];
    }
    if (out_err) *out_err = BP_OK; return r;
}
