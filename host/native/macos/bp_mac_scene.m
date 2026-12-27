#include "bp_mac_scene_private.h"
#include "bp_mac_util.h"
#include <math.h>
#include <stdlib.h>

static bool bp_mac_scene_encode_with_base(BpMacScene *scene, id<MTLCommandBuffer> cmd,
    id<MTLTexture> destination, id<MTLTexture> __strong *cached_base,
    BpMacFxState *fx, float time_sec, float dpr) {
    if (!scene || !cmd || !destination) return false;
    BOOL useFx = fx && bp_mac_fx_is_active(fx);
    id<MTLTexture> target = destination;
    if (useFx) {
        id<MTLTexture> base = cached_base ? *cached_base : nil;
        if (!base || base.width != destination.width || base.height != destination.height ||
            base.pixelFormat != destination.pixelFormat) {
            MTLTextureDescriptor *td = [MTLTextureDescriptor
                texture2DDescriptorWithPixelFormat:destination.pixelFormat
                width:destination.width height:destination.height mipmapped:NO];
            td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            td.storageMode = MTLStorageModePrivate;
            base = [scene.device newTextureWithDescriptor:td];
            if (cached_base) *cached_base = base;
        }
        if (!base) return false;
        target = base;
    } else if (cached_base && *cached_base) {
        [*cached_base setPurgeableState:MTLPurgeableStateEmpty];
        *cached_base = nil;
    }
    MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor];
    rp.colorAttachments[0].texture = target;
    rp.colorAttachments[0].loadAction = MTLLoadActionClear;
    rp.colorAttachments[0].clearColor = scene.clear;
    rp.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rp];
    if (!enc) return false;
    float sx = (float)destination.width / scene.orthoW;
    float sy = (float)destination.height / scene.orthoH;
    float px = scene.parallaxEnabled ? sinf(time_sec * 0.65f) * 0.035f * scene.orthoW * scene.parallaxAmount : 0.0f;
    float py = scene.parallaxEnabled ? cosf(time_sec * 0.45f) * 0.025f * scene.orthoH * scene.parallaxAmount : 0.0f;
    for (BpMacSceneLayer *l in scene.layers) {
        if (l.rect.size.width <= 0.0f || l.rect.size.height <= 0.0f) continue;
        float cx = (l.rect.origin.x + px * l.parallaxX) * sx;
        float cy = (scene.orthoH - (l.rect.origin.y + py * l.parallaxY)) * sy;
        float hw = l.rect.size.width * sx / (float)destination.width;
        float hh = l.rect.size.height * sy / (float)destination.height;
        float layer[8] = {
            cx / (float)destination.width * 2.0f - 1.0f,
            1.0f - cy / (float)destination.height * 2.0f,
            hw, hh, l.color.r, l.color.g, l.color.b, l.alpha
        };
        BOOL bgra = destination.pixelFormat == MTLPixelFormatBGRA8Unorm;
        id<MTLRenderPipelineState> normal = bgra ? scene.normalBgraPso : scene.normalPso;
        id<MTLRenderPipelineState> additive = bgra ? scene.additiveBgraPso : scene.additivePso;
        [enc setRenderPipelineState:l.additive ? additive : normal];
        [enc setVertexBytes:layer length:sizeof(layer) atIndex:0];
        [enc setFragmentBytes:layer length:sizeof(layer) atIndex:0];
        [enc setFragmentTexture:l.texture atIndex:0];
        [enc setFragmentSamplerState:scene.sampler atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6];
    }
    [enc endEncoding];
    if (useFx) bp_mac_fx_encode(fx, cmd, target, destination, time_sec, dpr, 0.5f, 0.5f);
    return true;
}

BpErr bp_mac_scene_render_png(NSString *path, int32_t width, int32_t height,
    float time_sec, BpMacFxState *fx, const char *out_path) {
    if (width <= 0 || height <= 0 || width > 16384 || height > 16384 ||
        (uint64_t)width * height > 67108864u || !isfinite(time_sec) || !out_path || !out_path[0]) {
        return BP_ERR_INVALID_ARG;
    }
    BpMacScene *scene = nil;
    BpErr err = bp_mac_scene_load_file(path, &scene);
    if (err != BP_OK || !scene) return err;
    MTLTextureDescriptor *td = [MTLTextureDescriptor
        texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
        width:(NSUInteger)width height:(NSUInteger)height mipmapped:NO];
    td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
    td.storageMode = MTLStorageModeShared;
    id<MTLTexture> dst = [scene.device newTextureWithDescriptor:td];
    if (!dst) return BP_ERR_DEVICE_LOST;
    id<MTLCommandBuffer> cmd = [scene.queue commandBuffer];
    if (!cmd || !bp_mac_scene_encode_with_base(scene, cmd, dst, NULL, fx, time_sec, 1.0f)) {
        return BP_ERR_DEVICE_LOST;
    }
    [cmd commit];
    [cmd waitUntilCompleted];
    if (cmd.status != MTLCommandBufferStatusCompleted) return BP_ERR_DEVICE_LOST;
    size_t row = (size_t)width * 4u;
    uint8_t *rgba = malloc(row * (size_t)height);
    if (!rgba) return BP_ERR_INTERNAL;
    [dst getBytes:rgba bytesPerRow:row
        fromRegion:MTLRegionMake2D(0, 0, (NSUInteger)width, (NSUInteger)height) mipmapLevel:0];
    bool ok = bp_mac_write_png_rgba(rgba, width, height, out_path);
    free(rgba);
    return ok ? BP_OK : BP_ERR_IO;
}

@interface BpMacSceneTarget : BpMediaTarget
@property (nonatomic, strong) BpMacScene *scene;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) BpMacFxState *fxState;
@property (nonatomic, strong) id<MTLTexture> baseTexture;
@property (nonatomic, assign) CFTimeInterval startTime;
@property (nonatomic, assign) BOOL oneShot;
@property (nonatomic, assign) BOOL rendered;
@end

static NSTimer *bp_scene_start_timer(BpMacSceneTarget *t) {
    NSTimeInterval dt = (t.scene.staticFrame && bp_mac_fx_is_animated(t.fxState)
        && !bp_mac_fx_is_spatial_animated(t.fxState)) ? 1.0 / 24.0 : 1.0 / 60.0;
    NSTimer *tm = [NSTimer timerWithTimeInterval:dt target:t selector:@selector(step:) userInfo:nil repeats:YES];
    [[NSRunLoop mainRunLoop] addTimer:tm forMode:NSRunLoopCommonModes];
    return tm;
}

@implementation BpMacSceneTarget
- (void)step:(NSTimer *)timer {
    (void)timer;
    if (self.displayPaused || self.globalPaused || self.rendered) return;
    @autoreleasepool {
        CGSize size = self.metalLayer.drawableSize;
        NSRect bounds = self.window.contentView.bounds;
        CGFloat scale = self.window.screen ? self.window.screen.backingScaleFactor : 1.0;
        CGSize targetSize = CGSizeMake(
            fmax(1, round(bounds.size.width * scale * self.renderScale)),
            fmax(1, round(bounds.size.height * scale * self.renderScale)));
        if (size.width != targetSize.width || size.height != targetSize.height) {
            self.metalLayer.drawableSize = targetSize;
        }
        id<CAMetalDrawable> drawable = [self.metalLayer nextDrawable];
        if (!drawable) return;
        id<MTLCommandBuffer> cmd = [self.queue commandBuffer];
        if (!cmd) return;
        id<MTLTexture> base = self.baseTexture;
        float elapsed = (float)(CACurrentMediaTime() - self.startTime);
        if (!bp_mac_scene_encode_with_base(self.scene, cmd, drawable.texture, &base,
            self.fxState, elapsed, (float)self.metalLayer.contentsScale)) {
            return;
        }
        self.baseTexture = base;
        [cmd presentDrawable:drawable];
        [cmd commit];
        if (self.oneShot) {
            self.rendered = YES;
            [timer invalidate];
            self.displayLink = nil;
        }
    }
}
- (void)requestRedraw {
    self.rendered = NO;
    [self.displayLink invalidate];
    self.displayLink = nil;
    if (self.displayPaused || self.globalPaused) return;
    self.displayLink = bp_scene_start_timer(self);
}
@end

void bp_mac_scene_set_fx(BpMediaRenderer *renderer, BpMacFxState *fx) {
    if (!renderer || renderer.kind != BP_MODE_SCENE) return;
    BOOL active = bp_mac_fx_is_active(fx);
    for (BpMediaTarget *base in renderer.targets) {
        if (![base isKindOfClass:[BpMacSceneTarget class]]) continue;
        BpMacSceneTarget *target = (BpMacSceneTarget *)base;
        target.fxState = fx;
        if (!active && target.baseTexture) {
            [target.baseTexture setPurgeableState:MTLPurgeableStateEmpty];
            target.baseTexture = nil;
        }
        target.oneShot = target.scene.staticFrame && !bp_mac_fx_is_animated(fx);
        [target requestRedraw];
    }
    if (!active) bp_mac_purge_volatile_memory();
}

BpMediaRenderer *bp_mac_scene_attach(NSArray<BpWallpaperWindow *> *windows,
    NSString *path, BpMacFxState *fx, BpErr *out_err) {
    BpMacScene *scene = nil;
    BpErr err = bp_mac_scene_load_file(path, &scene);
    if (err != BP_OK) { if (out_err) *out_err = err; return nil; }
    BpMediaRenderer *r = [[BpMediaRenderer alloc] init];
    r.kind = BP_MODE_SCENE;
    r.targets = [NSMutableArray array];
    for (BpWallpaperWindow *win in windows) {
        BpMacSceneTarget *t = [[BpMacSceneTarget alloc] init];
        t.window = win;
        t.displayId = win.bpDisplayId ?: @"cg-0";
        t.scene = scene;
        t.queue = scene.queue;
        t.fxState = fx;
        t.renderScale = 0.75f;
        t.startTime = CACurrentMediaTime();
        CAMetalLayer *layer = [CAMetalLayer layer];
        layer.device = scene.device;
        layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        layer.framebufferOnly = YES;
        layer.maximumDrawableCount = 2;
        layer.frame = win.contentView.bounds;
        layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        layer.contentsScale = win.screen ? win.screen.backingScaleFactor : 1.0;
        const CGFloat renderScale = 0.75;
        layer.drawableSize = CGSizeMake(
            fmax(1, round(layer.frame.size.width * layer.contentsScale * renderScale)),
            fmax(1, round(layer.frame.size.height * layer.contentsScale * renderScale)));
        t.metalLayer = layer;
        t.oneShot = scene.staticFrame && !bp_mac_fx_is_animated(fx);
        t.displayLink = bp_scene_start_timer(t);
        [win.contentView.layer addSublayer:layer];
        [r.targets addObject:t];
    }
    if (out_err) *out_err = BP_OK;
    return r;
}
