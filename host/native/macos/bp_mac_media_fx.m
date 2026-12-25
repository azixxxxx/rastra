#include "bp_mac_internal.h"
#import "bp_mac_av_private.h"
#include <CoreVideo/CoreVideo.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

@implementation BpMediaTarget
- (void)requestRedraw {}
@end
@implementation BpMediaRenderer
@end

@interface BpMediaFxTarget : BpMediaTarget
@property (nonatomic, strong) id videoOutput;
@property (nonatomic, strong) id item;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) id<MTLTexture> imageTexture;
@property (nonatomic, strong) id<MTLTexture> scaledTex;
@property (nonatomic, strong) id<MTLRenderPipelineState> scalePso;
@property (nonatomic, strong) id<MTLSamplerState> scaleSamp;
@property (nonatomic, strong) BpMacFxState *fxState;
@property (nonatomic, assign) CVMetalTextureCacheRef textureCache;
@property (nonatomic, assign) CGImageRef image;
@property (nonatomic, assign) CGSize imageSize;
@property (nonatomic, assign) int32_t scaleMode;
@property (nonatomic, assign) BOOL videoMode;
@end

static id<MTLTexture> bp_mac_scale_video_tex(BpMediaFxTarget *t, id<MTLCommandBuffer> cmd, id<MTLTexture> src, id<MTLTexture> dst) {
    NSUInteger w = dst.width, h = dst.height;
    if (w == 0 || h == 0 || src.width == 0 || src.height == 0) return src;
    if (t.scaleMode == BP_SCALE_STRETCH && src.width == w && src.height == h) return src;
    if (!t.scaledTex || t.scaledTex.width != w || t.scaledTex.height != h) {
        MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
        td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        td.storageMode = MTLStorageModePrivate;
        t.scaledTex = [t.queue.device newTextureWithDescriptor:td];
    }
    if (!t.scalePso) {
        static const char *kScaleMsl =
            "#include <metal_stdlib>\nusing namespace metal;\n"
            "vertex float4 v_vs(uint i[[vertex_id]]){float2 p=float2(float((i<<1u)&2u),float(i&2u));return float4(p*2.0-1.0,0,1);}\n"
            "fragment float4 v_fs(float4 pos[[position]],constant float4 &u[[buffer(0)]],constant float2 &r[[buffer(1)]],texture2d<float> tx[[texture(0)]],sampler sm[[sampler(0)]]){\n"
            "float2 uv=pos.xy/r; float2 s=(uv-u.xy)/u.zw;\n"
            "if(s.x<0.0||s.x>1.0||s.y<0.0||s.y>1.0)return float4(0,0,0,1);\n"
            "return tx.sample(sm,s);}\n";
        NSError *err = nil;
        id<MTLLibrary> lib = [t.queue.device newLibraryWithSource:[NSString stringWithUTF8String:kScaleMsl] options:bp_mac_mtl_compile_options() error:&err];
        MTLRenderPipelineDescriptor *d = [[MTLRenderPipelineDescriptor alloc] init];
        d.vertexFunction = [lib newFunctionWithName:@"v_vs"];
        d.fragmentFunction = [lib newFunctionWithName:@"v_fs"];
        d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
        if (d.vertexFunction && d.fragmentFunction) t.scalePso = [t.queue.device newRenderPipelineStateWithDescriptor:d error:&err];
        MTLSamplerDescriptor *sd = [[MTLSamplerDescriptor alloc] init];
        sd.minFilter = MTLSamplerMinMagFilterLinear; sd.magFilter = MTLSamplerMinMagFilterLinear;
        t.scaleSamp = [t.queue.device newSamplerStateWithDescriptor:sd];
    }
    if (!t.scaledTex || !t.scalePso || !t.scaleSamp) return src;
    float vr = (float)src.width / (float)src.height, tr = (float)w / (float)h;
    float rect[4] = { 0.0f, 0.0f, 1.0f, 1.0f };
    if (t.scaleMode == BP_SCALE_FILL) {
        if (vr > tr) { float sw = vr / tr; rect[0] = (1.0f - sw) * 0.5f; rect[2] = sw; }
        else { float sh = tr / vr; rect[1] = (1.0f - sh) * 0.5f; rect[3] = sh; }
    } else if (t.scaleMode == BP_SCALE_FIT) {
        if (vr > tr) { float sh = tr / vr; rect[1] = (1.0f - sh) * 0.5f; rect[3] = sh; }
        else { float sw = vr / tr; rect[0] = (1.0f - sw) * 0.5f; rect[2] = sw; }
    }
    float res[2] = { (float)w, (float)h };
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = t.scaledTex;
    rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    [enc setRenderPipelineState:t.scalePso];
    [enc setFragmentBytes:rect length:sizeof(rect) atIndex:0];
    [enc setFragmentBytes:res length:sizeof(res) atIndex:1];
    [enc setFragmentTexture:src atIndex:0];
    [enc setFragmentSamplerState:t.scaleSamp atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
    return t.scaledTex;
}
@implementation BpMediaFxTarget
- (void)dealloc {
    if (_textureCache) CFRelease(_textureCache);
    if (_image) CGImageRelease(_image);
}
- (void)step:(NSTimer *)timer {
    (void)timer;
    if (self.displayPaused || self.globalPaused || !bp_mac_fx_is_active(self.fxState)) return;
    @autoreleasepool {
        CGSize size = self.metalLayer.drawableSize;
        NSRect bounds = self.window.contentView.bounds;
        CGFloat scale = self.window.screen ? self.window.screen.backingScaleFactor : 1.0;
        if (size.width != bounds.size.width * scale * self.renderScale || size.height != bounds.size.height * scale * self.renderScale) {
            self.metalLayer.drawableSize = CGSizeMake(fmax(1, round(bounds.size.width * scale * self.renderScale)), fmax(1, round(bounds.size.height * scale * self.renderScale)));
        }
        id<MTLTexture> source = nil;
        id cvHold = nil;
        if (self.videoMode) {
            AVPlayerItem *cur = [self.player currentItem];
            if (!cur) return;
            if (cur != self.item) {
                if (self.item) [self.item removeOutput:self.videoOutput];
                [cur addOutput:self.videoOutput];
                self.item = cur;
            }
            CMTime itemTime = [cur currentTime];
            if (![self.videoOutput hasNewPixelBufferForItemTime:itemTime]) return;
            CVPixelBufferRef pb = [self.videoOutput copyPixelBufferForItemTime:itemTime itemTimeForDisplay:NULL];
            if (!pb) return;
            CVMetalTextureRef cvTex = NULL;
            CVReturn cv = CVMetalTextureCacheCreateTextureFromImage(kCFAllocatorDefault, self.textureCache, pb, NULL, MTLPixelFormatBGRA8Unorm, CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb), 0, &cvTex);
            CFRelease(pb);
            if (cv != kCVReturnSuccess || !cvTex) return;
            source = CVMetalTextureGetTexture(cvTex);
            cvHold = CFBridgingRelease(cvTex);
            if (!source) return;
        }
        id<CAMetalDrawable> drawable = self.metalLayer.nextDrawable;
        if (!drawable) return;
        if (!self.videoMode) {
            source = [self ensureImageTexture:drawable.texture];
            if (!source) return;
        }
        id<MTLCommandBuffer> cmd = [self.queue commandBuffer];
        if (!cmd) return;
        id<MTLTexture> fxInput = self.videoMode ? bp_mac_scale_video_tex(self, cmd, source, drawable.texture) : source;
        __attribute__((objc_precise_lifetime)) id<MTLTexture> sourceHold = source;
        __attribute__((objc_precise_lifetime)) id cvKeep = cvHold;
        [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) { (void)cb; (void)sourceHold; (void)cvKeep; }];
        bp_mac_fx_encode(self.fxState, cmd, fxInput, drawable.texture, (float)CACurrentMediaTime(), (float)scale, 0.5f, 0.5f);
        [cmd presentDrawable:drawable];
        [cmd commit];
        if (!self.videoMode && !bp_mac_fx_is_static_grain(self.fxState)) {
            [timer invalidate];
            self.displayLink = nil;
        }
        if (self.videoMode && self.textureCache) CVMetalTextureCacheFlush(self.textureCache, 0);
    }
}
- (void)requestRedraw {
    if (!bp_mac_fx_is_active(self.fxState)) return;
    [self.displayLink invalidate];
    self.displayLink = [NSTimer scheduledTimerWithTimeInterval:!self.videoMode && bp_mac_fx_is_static_grain(self.fxState) ? 1.0/24.0 : 1.0/60.0
        target:self selector:@selector(step:) userInfo:nil repeats:YES];
}
- (id<MTLTexture>)ensureImageTexture:(id<MTLTexture>)destination {
    NSUInteger w = destination.width, h = destination.height;
    if (w == 0 || h == 0 || self.imageSize.width <= 0.0 || self.imageSize.height <= 0.0) return nil;
    if (self.imageTexture && self.imageTexture.width == w && self.imageTexture.height == h) return self.imageTexture;
    MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead;
    id<MTLTexture> tex = [self.queue.device newTextureWithDescriptor:td];
    if (!tex) return nil;
    size_t row = w * 4u;
    uint8_t *pixels = calloc(row * h, 1);
    if (!pixels) return nil;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    if (!cs) { free(pixels); return nil; }
    CGContextRef ctx = CGBitmapContextCreate(pixels, w, h, 8, row, cs, kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
    if (!ctx) { CGColorSpaceRelease(cs); free(pixels); return nil; }
    CGContextSetFillColorWithColor(ctx, CGColorGetConstantColor(kCGColorBlack));
    CGContextFillRect(ctx, CGRectMake(0, 0, w, h));
    CGFloat iw = self.imageSize.width, ih = self.imageSize.height;
    CGFloat sx = (CGFloat)w / iw, sy = (CGFloat)h / ih;
    CGFloat s = self.scaleMode == BP_SCALE_FILL ? fmax(sx, sy) : (self.scaleMode == BP_SCALE_STRETCH ? 1.0 : fmin(sx, sy));
    CGRect draw = CGRectMake(((CGFloat)w - iw * (self.scaleMode == BP_SCALE_STRETCH ? sx : s)) * 0.5,
                             ((CGFloat)h - ih * (self.scaleMode == BP_SCALE_STRETCH ? sy : s)) * 0.5,
                             iw * (self.scaleMode == BP_SCALE_STRETCH ? sx : s),
                             ih * (self.scaleMode == BP_SCALE_STRETCH ? sy : s));
    CGContextDrawImage(ctx, draw, self.image);
    CGContextRelease(ctx);
    [tex replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:pixels bytesPerRow:row];
    CGColorSpaceRelease(cs);
    free(pixels);
    self.imageTexture = tex;
    return tex;
}
@end

static BpMediaFxTarget *bp_media_fx_target(BpWallpaperWindow *window, BpMacFxState *fx, BOOL video) {
    BpMediaFxTarget *t = [[BpMediaFxTarget alloc] init];
    t.displayId = window.bpDisplayId ?: @"cg-0";
    t.window = window;
    t.fxState = fx;
    t.videoMode = video;
    t.renderScale = 0.75f;
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    CAMetalLayer *layer = [CAMetalLayer layer];
    layer.device = device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.framebufferOnly = YES;
    layer.maximumDrawableCount = 2;
    layer.frame = window.contentView.bounds;
    layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
    layer.contentsScale = window.screen ? window.screen.backingScaleFactor : 1.0;
    layer.drawableSize = CGSizeMake(fmax(1, round(layer.frame.size.width * layer.contentsScale * 0.75)), fmax(1, round(layer.frame.size.height * layer.contentsScale * 0.75)));
    t.metalLayer = layer;
    t.metalLayer.hidden = !bp_mac_fx_is_active(fx);
    t.queue = [device newCommandQueue];
    CVMetalTextureCacheRef cache = NULL;
    CVReturn cv = CVMetalTextureCacheCreate(kCFAllocatorDefault, NULL, device, NULL, &cache);
    t.textureCache = cache;
    if (cv != kCVReturnSuccess) return nil;
    if (bp_mac_fx_is_active(fx)) {
        t.displayLink = [NSTimer scheduledTimerWithTimeInterval:!video && bp_mac_fx_is_static_grain(fx) ? 1.0/24.0 : 1.0/60.0
            target:t selector:@selector(step:) userInfo:nil repeats:YES];
    }
    return t;
}

BpMediaRenderer *bp_mac_media_fx_attach_video(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    int32_t volume, bool muted, BpMacFxState *fx, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (!windows.count || !path.length || !fx) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    if (!bp_mac_lazy_load_framework(@"AVFoundation")) { if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil; }
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) { if (out_err) *out_err = BP_ERR_NOT_FOUND; return nil; }
    BpMediaRenderer *r = [[BpMediaRenderer alloc] init];
    r.kind = BP_MODE_VIDEO;
    r.targets = [NSMutableArray array];
    Class assetClass = NSClassFromString(@"AVURLAsset");
    Class itemClass = NSClassFromString(@"AVPlayerItem");
    Class outputClass = NSClassFromString(@"AVPlayerItemVideoOutput");
    Class playerClass = NSClassFromString(@"AVQueuePlayer");
    Class looperClass = NSClassFromString(@"AVPlayerLooper");
    Class layerClass = NSClassFromString(@"AVPlayerLayer");
    if (!assetClass || !itemClass || !outputClass || !playerClass || !looperClass || !layerClass) {
        if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil;
    }
    AVURLAsset *asset = [assetClass URLAssetWithURL:[NSURL fileURLWithPath:path] options:nil];
    float vol = (float)volume / 100.0f;
    for (NSUInteger i = 0; i < windows.count; i++) {
        BpWallpaperWindow *win = windows[i];
        BpMediaFxTarget *t = bp_media_fx_target(win, fx, YES);
        if (!t) { if (out_err) *out_err = BP_ERR_DEVICE_LOST; bp_mac_media_teardown(r); return nil; }
        t.scaleMode = scale_mode;
        AVPlayerItem *tmplItem = [itemClass playerItemWithAsset:asset];
        AVPlayerItemVideoOutput *output = [[outputClass alloc] initWithPixelBufferAttributes:@{
            (id)kCVPixelBufferPixelFormatTypeKey : @(kCVPixelFormatType_32BGRA),
            (id)kCVPixelBufferMetalCompatibilityKey : @YES,
        }];
        AVQueuePlayer *player = [[playerClass alloc] init];
        AVPlayerLooper *looper = [looperClass playerLooperWithPlayer:player templateItem:tmplItem];
        AVPlayerItem *activeItem = player.currentItem ?: looper.loopingPlayerItems.firstObject;
        if (activeItem) [activeItem addOutput:output];
        player.muted = muted || i > 0;
        player.volume = fmax(0.0f, fmin(1.0f, vol));
        AVPlayerLayer *pl = [layerClass playerLayerWithPlayer:player];
        [pl setVideoGravity:scale_mode == BP_SCALE_FIT ? @"AVLayerVideoGravityResizeAspect" : (scale_mode == BP_SCALE_STRETCH ? @"AVLayerVideoGravityResize" : @"AVLayerVideoGravityResizeAspectFill")];
        pl.frame = win.contentView.bounds;
        pl.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        pl.hidden = bp_mac_fx_is_active(fx);
        t.player = player;
        t.looper = looper;
        t.playerLayer = pl;
        t.videoOutput = output;
        t.item = activeItem;
        [CATransaction begin];
        [CATransaction setDisableActions:YES];
        [win.contentView.layer addSublayer:pl];
        [win.contentView.layer addSublayer:t.metalLayer];
        [CATransaction commit];
        [player play];
        [r.targets addObject:t];
    }
    return r;
}

BpMediaRenderer *bp_mac_media_fx_attach_image_file(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    BpMacFxState *fx, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (!windows.count || !path.length || !fx) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) { if (out_err) *out_err = BP_ERR_NOT_FOUND; return nil; }
    CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    CGImageRef image = source ? CGImageSourceCreateImageAtIndex(source, 0, NULL) : NULL;
    if (source) CFRelease(source);
    if (!image) { if (out_err) *out_err = BP_ERR_IO; return nil; }
    BpMediaRenderer *r = [[BpMediaRenderer alloc] init];
    r.kind = BP_MODE_IMAGE;
    r.targets = [NSMutableArray array];
    for (BpWallpaperWindow *win in windows) {
        BpMediaFxTarget *t = bp_media_fx_target(win, fx, NO);
        if (!t) { CGImageRelease(image); if (out_err) *out_err = BP_ERR_DEVICE_LOST; bp_mac_media_teardown(r); return nil; }
        t.image = CGImageRetain(image);
        t.imageSize = CGSizeMake(CGImageGetWidth(image), CGImageGetHeight(image));
        t.scaleMode = scale_mode;
        CALayer *imageLayer = [CALayer layer];
        imageLayer.frame = win.contentView.bounds;
        imageLayer.contents = (__bridge id)image;
        imageLayer.contentsGravity = scale_mode == BP_SCALE_FIT ? kCAGravityResizeAspect : (scale_mode == BP_SCALE_STRETCH ? kCAGravityResize : kCAGravityResizeAspectFill);
        imageLayer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        imageLayer.hidden = bp_mac_fx_is_active(fx);
        t.imageLayer = imageLayer;
        [win.contentView.layer addSublayer:imageLayer];
        [win.contentView.layer addSublayer:t.metalLayer];
        [r.targets addObject:t];
    }
    CGImageRelease(image);
    return r;
}

void bp_mac_media_set_fx(BpMediaRenderer *renderer, BpMacFxState *fx) {
    if (!renderer) return;
    BOOL active = bp_mac_fx_is_active(fx);
    for (BpMediaTarget *base in renderer.targets) {
        if (![base isKindOfClass:[BpMediaFxTarget class]]) continue;
        BpMediaFxTarget *t = (BpMediaFxTarget *)base;
        t.fxState = fx;
        t.metalLayer.hidden = !active;
        t.playerLayer.hidden = active;
        t.imageLayer.hidden = active;
        [t.displayLink invalidate];
        t.displayLink = nil;
        if (active) t.displayLink = [NSTimer scheduledTimerWithTimeInterval:!t.videoMode && bp_mac_fx_is_static_grain(fx) ? 1.0/24.0 : 1.0/60.0
            target:t selector:@selector(step:) userInfo:nil repeats:YES];
    }
}
