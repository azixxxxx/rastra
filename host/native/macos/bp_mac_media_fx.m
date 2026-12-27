#include "bp_mac_media_fx_private.h"
#include "bp_mac_util.h"
#import "bp_mac_av_private.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

@implementation BpMediaTarget
- (void)requestRedraw {}
@end
@implementation BpMediaRenderer
@end

static NSTimer *bp_media_fx_start_timer(BpMediaFxTarget *t) {
    NSTimeInterval dt = !t.videoMode && bp_mac_fx_is_animated(t.fxState)
        && !bp_mac_fx_is_spatial_animated(t.fxState) ? 1.0 / 24.0 : 1.0 / 60.0;
    NSTimer *tm = [NSTimer timerWithTimeInterval:dt target:t selector:@selector(step:) userInfo:nil repeats:YES];
    [[NSRunLoop mainRunLoop] addTimer:tm forMode:NSRunLoopCommonModes];
    return tm;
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
        CGSize targetSize = CGSizeMake(fmax(1, round(bounds.size.width * scale * self.renderScale)),
            fmax(1, round(bounds.size.height * scale * self.renderScale)));
        if (size.width != targetSize.width || size.height != targetSize.height) {
            self.metalLayer.drawableSize = targetSize;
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
            CVReturn cv = CVMetalTextureCacheCreateTextureFromImage(
                kCFAllocatorDefault, self.textureCache, pb, NULL, MTLPixelFormatBGRA8Unorm,
                CVPixelBufferGetWidth(pb), CVPixelBufferGetHeight(pb), 0, &cvTex);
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
        id<MTLTexture> fxInput = self.videoMode
            ? bp_mac_scale_video_tex(self, cmd, source, drawable.texture) : source;
        __attribute__((objc_precise_lifetime)) id<MTLTexture> sourceHold = source;
        __attribute__((objc_precise_lifetime)) id cvKeep = cvHold;
        [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) { (void)cb; (void)sourceHold; (void)cvKeep; }];
        float elapsed = (float)(CACurrentMediaTime() - self.startTime);
        bp_mac_fx_encode(self.fxState, cmd, fxInput, drawable.texture, elapsed, (float)scale, 0.5f, 0.5f);
        [cmd presentDrawable:drawable];
        [cmd commit];
        if (!self.videoMode && !bp_mac_fx_is_animated(self.fxState)) {
            [timer invalidate];
            self.displayLink = nil;
        }
        if (self.videoMode && self.textureCache) CVMetalTextureCacheFlush(self.textureCache, 0);
    }
}
- (void)requestRedraw {
    if (!bp_mac_fx_is_active(self.fxState)) return;
    [self.displayLink invalidate];
    self.displayLink = nil;
    if (self.displayPaused || self.globalPaused) return;
    self.displayLink = bp_media_fx_start_timer(self);
}
- (id<MTLTexture>)ensureImageTexture:(id<MTLTexture>)destination {
    NSUInteger w = destination.width, h = destination.height;
    if (w == 0 || h == 0 || self.imageSize.width <= 0.0 || self.imageSize.height <= 0.0) return nil;
    if (self.imageTexture && self.imageTexture.width == w && self.imageTexture.height == h) {
        return self.imageTexture;
    }
    MTLTextureDescriptor *td = [MTLTextureDescriptor
        texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead;
    id<MTLTexture> tex = [self.queue.device newTextureWithDescriptor:td];
    if (!tex) return nil;
    size_t row = w * 4u;
    uint8_t *pixels = calloc(row * h, 1);
    if (!pixels) return nil;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    if (!cs) { free(pixels); return nil; }
    CGContextRef ctx = CGBitmapContextCreate(pixels, w, h, 8, row, cs,
        kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
    if (!ctx) { CGColorSpaceRelease(cs); free(pixels); return nil; }
    CGContextSetFillColorWithColor(ctx, CGColorGetConstantColor(kCGColorBlack));
    CGContextFillRect(ctx, CGRectMake(0, 0, w, h));
    CGFloat iw = self.imageSize.width, ih = self.imageSize.height;
    CGFloat sx = (CGFloat)w / iw, sy = (CGFloat)h / ih;
    CGFloat s = self.scaleMode == BP_SCALE_FILL ? fmax(sx, sy)
        : (self.scaleMode == BP_SCALE_STRETCH ? 1.0 : fmin(sx, sy));
    CGFloat dw = iw * (self.scaleMode == BP_SCALE_STRETCH ? sx : s);
    CGFloat dh = ih * (self.scaleMode == BP_SCALE_STRETCH ? sy : s);
    CGRect draw = CGRectMake(((CGFloat)w - dw) * 0.5, ((CGFloat)h - dh) * 0.5, dw, dh);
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
    t.renderScale = 1.0f;
    t.startTime = CACurrentMediaTime();
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    CAMetalLayer *layer = [CAMetalLayer layer];
    layer.device = device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.framebufferOnly = YES;
    layer.maximumDrawableCount = 2;
    layer.frame = window.contentView.bounds;
    layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
    layer.contentsScale = window.screen ? window.screen.backingScaleFactor : 1.0;
    layer.drawableSize = CGSizeMake(
        fmax(1, round(layer.frame.size.width * layer.contentsScale * t.renderScale)),
        fmax(1, round(layer.frame.size.height * layer.contentsScale * t.renderScale)));
    t.metalLayer = layer;
    t.metalLayer.hidden = !bp_mac_fx_is_active(fx);
    t.queue = [device newCommandQueue];
    CVMetalTextureCacheRef cache = NULL;
    CVReturn cv = CVMetalTextureCacheCreate(kCFAllocatorDefault, NULL, device, NULL, &cache);
    t.textureCache = cache;
    if (cv != kCVReturnSuccess) return nil;
    if (bp_mac_fx_is_active(fx)) t.displayLink = bp_media_fx_start_timer(t);
    return t;
}

BpMediaRenderer *bp_mac_media_fx_attach_video(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    int32_t volume, bool muted, BpMacFxState *fx, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (!windows.count || !path.length || !fx) { if (out_err) *out_err = BP_ERR_INVALID_ARG; return nil; }
    if (!bp_mac_lazy_load_framework(@"AVFoundation")) { if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil; }
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return nil;
    }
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
        if (out_err) *out_err = BP_ERR_UNSUPPORTED;
        return nil;
    }
    AVURLAsset *asset = [assetClass URLAssetWithURL:[NSURL fileURLWithPath:path] options:nil];
    NSString *gravity = scale_mode == BP_SCALE_FIT ? @"AVLayerVideoGravityResizeAspect"
        : (scale_mode == BP_SCALE_STRETCH ? @"AVLayerVideoGravityResize" : @"AVLayerVideoGravityResizeAspectFill");
    float vol = fmaxf(0.0f, fminf(1.0f, (float)volume / 100.0f));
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
        player.volume = vol;
        AVPlayerLayer *pl = [layerClass playerLayerWithPlayer:player];
        [pl setVideoGravity:gravity];
        pl.frame = win.contentView.bounds;
        pl.contentsScale = win.screen ? win.screen.backingScaleFactor : 1.0;
        pl.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        pl.hidden = bp_mac_fx_is_active(fx);
        t.player = player; t.looper = looper; t.playerLayer = pl;
        t.videoOutput = output; t.item = activeItem;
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
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return nil;
    }
    CGImageSourceRef source = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:path], NULL);
    if (!bp_mac_image_source_dims_ok(source)) {
        if (source) CFRelease(source);
        if (out_err) *out_err = source ? BP_ERR_TOO_LARGE : BP_ERR_IO;
        return nil;
    }
    CGImageRef image = CGImageSourceCreateImageAtIndex(source, 0, NULL);
    CFRelease(source);
    if (!image) { if (out_err) *out_err = BP_ERR_IO; return nil; }
    CALayerContentsGravity gravity = scale_mode == BP_SCALE_FIT ? kCAGravityResizeAspect
        : (scale_mode == BP_SCALE_STRETCH ? kCAGravityResize : kCAGravityResizeAspectFill);
    BpMediaRenderer *r = [[BpMediaRenderer alloc] init];
    r.kind = BP_MODE_IMAGE;
    r.targets = [NSMutableArray array];
    for (BpWallpaperWindow *win in windows) {
        BpMediaFxTarget *t = bp_media_fx_target(win, fx, NO);
        if (!t) {
            CGImageRelease(image);
            if (out_err) *out_err = BP_ERR_DEVICE_LOST;
            bp_mac_media_teardown(r);
            return nil;
        }
        t.image = CGImageRetain(image);
        t.imageSize = CGSizeMake(CGImageGetWidth(image), CGImageGetHeight(image));
        t.scaleMode = scale_mode;
        CALayer *imageLayer = [CALayer layer];
        imageLayer.frame = win.contentView.bounds;
        imageLayer.contentsScale = win.screen ? win.screen.backingScaleFactor : 1.0;
        imageLayer.contents = (__bridge id)image;
        imageLayer.contentsGravity = gravity;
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
        if (!active) { t.imageTexture = nil; t.scaledTex = nil; }
        else if (!t.displayPaused && !t.globalPaused) t.displayLink = bp_media_fx_start_timer(t);
    }
}
