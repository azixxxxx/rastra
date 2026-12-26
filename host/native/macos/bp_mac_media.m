#include "bp_mac_internal.h"
#include "bp_mac_util.h"
#import "bp_mac_av_private.h"

#include <stdio.h>
#include <stdlib.h>
#include <math.h>

static void bp_mac_media_apply_pause_state(BpMediaRenderer *renderer, BpMediaTarget *t) {
    BOOL wantPaused = t.displayPaused || t.globalPaused;
    BOOL wasPaused = t.effectivePaused;
    if (renderer.kind == BP_MODE_VIDEO && t.player) {
        if (wantPaused) [t.player pause];
        else if ([t.player rate] == 0.0f) [t.player play];
    }
    if (renderer.kind == BP_MODE_WEB && t.webView) {
        if (wantPaused != wasPaused) {
            bp_mac_web_set_paused(t.webView, wantPaused);
        }
    }
    t.effectivePaused = wantPaused;
    if (t.displayLink) {
        if (wantPaused) t.displayLink.fireDate = [NSDate distantFuture];
        else if (wasPaused) [t requestRedraw];
        else t.displayLink.fireDate = [NSDate date];
    }
}

BpMediaRenderer *bp_mac_media_attach_video(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode,
    int32_t volume, bool muted, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (windows.count == 0 || path.length == 0) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    if (!bp_mac_lazy_load_framework(@"AVFoundation")) { if (out_err) *out_err = BP_ERR_UNSUPPORTED; return nil; }
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return nil;
    }
    NSURL *url = [NSURL fileURLWithPath:path];
    if (!url) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    Class assetClass = NSClassFromString(@"AVURLAsset");
    Class itemClass = NSClassFromString(@"AVPlayerItem");
    Class playerClass = NSClassFromString(@"AVQueuePlayer");
    Class looperClass = NSClassFromString(@"AVPlayerLooper");
    Class layerClass = NSClassFromString(@"AVPlayerLayer");
    if (!assetClass || !itemClass || !playerClass || !looperClass || !layerClass) {
        if (out_err) *out_err = BP_ERR_UNSUPPORTED;
        return nil;
    }
    NSString *gravity = scale_mode == BP_SCALE_FIT ? @"AVLayerVideoGravityResizeAspect"
        : (scale_mode == BP_SCALE_STRETCH ? @"AVLayerVideoGravityResize" : @"AVLayerVideoGravityResizeAspectFill");

    float vol = (float)volume / 100.0f;
    if (vol < 0.0f) vol = 0.0f;
    if (vol > 1.0f) vol = 1.0f;

    // Share AVURLAsset across monitors; keep 1 AVQueuePlayer + 1 AVPlayerLooper per monitor (M5).
    AVURLAsset *sharedAsset = [assetClass URLAssetWithURL:url options:nil];
    BpMediaRenderer *renderer = [[BpMediaRenderer alloc] init];
    renderer.kind = BP_MODE_VIDEO;
    renderer.targets = [NSMutableArray arrayWithCapacity:windows.count];

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (NSUInteger i = 0; i < windows.count; i++) {
        BpWallpaperWindow *win = windows[i];
        AVPlayerItem *item = [itemClass playerItemWithAsset:sharedAsset];
        AVQueuePlayer *player = [[playerClass alloc] init];
        AVPlayerLooper *looper = [looperClass playerLooperWithPlayer:player templateItem:item];
        player.muted = muted || (i > 0);
        player.volume = vol;

        AVPlayerLayer *layer = [layerClass playerLayerWithPlayer:player];
        [layer setVideoGravity:gravity];
        layer.frame = win.contentView.bounds;
        layer.contentsScale = win.screen ? win.screen.backingScaleFactor : 1.0;
        layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        [win.contentView.layer addSublayer:layer];
        [player play];

        BpMediaTarget *t = [[BpMediaTarget alloc] init];
        t.displayId = win.bpDisplayId ?: @"cg-0";
        t.window = win;
        t.player = player;
        t.looper = looper;
        t.playerLayer = layer;
        [renderer.targets addObject:t];
    }
    [CATransaction commit];
    [CATransaction flush];
    return renderer;
}

BpMediaRenderer *bp_mac_media_attach_web(
    NSArray<BpWallpaperWindow *> *windows, NSString *url_or_path, NSString *props_json, BpErr *out_err
) {
    return bp_mac_web_attach(windows, url_or_path, props_json, out_err);
}

static BpMediaRenderer *bp_mac_media_attach_cgimage(
    NSArray<BpWallpaperWindow *> *windows, CGImageRef img, int32_t scale_mode
) {
    CALayerContentsGravity gravity = kCAGravityResizeAspectFill;
    if (scale_mode == BP_SCALE_FIT) gravity = kCAGravityResizeAspect;
    else if (scale_mode == BP_SCALE_STRETCH) gravity = kCAGravityResize;

    BpMediaRenderer *renderer = [[BpMediaRenderer alloc] init];
    renderer.kind = BP_MODE_IMAGE;
    renderer.targets = [NSMutableArray arrayWithCapacity:windows.count];

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (BpWallpaperWindow *win in windows) {
        CALayer *layer = [CALayer layer];
        layer.frame = win.contentView.bounds;
        layer.contentsScale = win.screen ? win.screen.backingScaleFactor : 1.0;
        layer.contents = (__bridge id)img;
        layer.contentsGravity = gravity;
        layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        [win.contentView.layer addSublayer:layer];

        BpMediaTarget *t = [[BpMediaTarget alloc] init];
        t.displayId = win.bpDisplayId ?: @"cg-0";
        t.window = win;
        t.imageLayer = layer;
        [renderer.targets addObject:t];
    }
    [CATransaction commit];
    [CATransaction flush];
    return renderer;
}

BpMediaRenderer *bp_mac_media_attach_rgba(
    NSArray<BpWallpaperWindow *> *windows, const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height, int32_t scale_mode, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (windows.count == 0 || !rgba || width <= 0 || height <= 0 || rgba_len < (size_t)width * (size_t)height * 4u) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    size_t rowBytes = (size_t)width * 4u;
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
    CGDataProviderRef provider = cs ? CGDataProviderCreateWithData(NULL, rgba, rowBytes * (size_t)height, NULL) : NULL;
    CGImageRef img = provider ? CGImageCreate(
        (size_t)width, (size_t)height, 8, 32, rowBytes, cs,
        (CGBitmapInfo)kCGImageAlphaLast | kCGBitmapByteOrderDefault,
        provider, NULL, false, kCGRenderingIntentDefault
    ) : NULL;
    if (provider) CGDataProviderRelease(provider);
    if (cs) CGColorSpaceRelease(cs);
    if (!img) {
        if (out_err) *out_err = BP_ERR_IO;
        return nil;
    }
    BpMediaRenderer *renderer = bp_mac_media_attach_cgimage(windows, img, scale_mode);
    CGImageRelease(img);
    return renderer;
}

BpMediaRenderer *bp_mac_media_attach_image_file(
    NSArray<BpWallpaperWindow *> *windows, NSString *path, int32_t scale_mode, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (windows.count == 0 || path.length == 0) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return nil;
    }
    NSURL *url = [NSURL fileURLWithPath:path];
    CGImageSourceRef src = url ? CGImageSourceCreateWithURL((__bridge CFURLRef)url, NULL) : NULL;
    if (!bp_mac_image_source_dims_ok(src)) {
        if (src) CFRelease(src);
        if (out_err) *out_err = src ? BP_ERR_TOO_LARGE : BP_ERR_IO;
        return nil;
    }
    CGImageRef img = CGImageSourceCreateImageAtIndex(src, 0, NULL);
    CFRelease(src);
    if (!img) {
        if (out_err) *out_err = BP_ERR_IO;
        return nil;
    }
    BpMediaRenderer *renderer = bp_mac_media_attach_cgimage(windows, img, scale_mode);
    CGImageRelease(img);
    return renderer;
}

void bp_mac_media_set_audio(BpMediaRenderer *renderer, int32_t volume, bool muted) {
    if (!renderer || renderer.kind != BP_MODE_VIDEO) return;
    float vol = (float)volume / 100.0f;
    if (vol < 0.0f) vol = 0.0f;
    if (vol > 1.0f) vol = 1.0f;
    for (NSUInteger i = 0; i < renderer.targets.count; i++) {
        AVQueuePlayer *p = renderer.targets[i].player;
        if (!p) continue;
        p.muted = muted || (i > 0);
        p.volume = vol;
    }
}

void bp_mac_media_set_web_props(BpMediaRenderer *renderer, NSString *props_json) {
    bp_mac_web_set_props(renderer, props_json);
}

void bp_mac_media_set_display_paused(BpMediaRenderer *renderer, NSString *display_id, bool paused) {
    if (!renderer || !display_id) return;
    for (BpMediaTarget *t in renderer.targets) {
        if ([t.displayId isEqualToString:display_id]) {
            t.displayPaused = paused ? YES : NO;
            bp_mac_media_apply_pause_state(renderer, t);
        }
    }
}

void bp_mac_media_set_global_paused(BpMediaRenderer *renderer, bool paused) {
    if (!renderer) return;
    for (BpMediaTarget *t in renderer.targets) {
        t.globalPaused = paused ? YES : NO;
        bp_mac_media_apply_pause_state(renderer, t);
    }
}

void bp_mac_media_set_render_scale(BpMediaRenderer *renderer, float render_scale) {
    if (!renderer || !isfinite(render_scale)) return;
    float scale = fmaxf(0.5f, fminf(1.0f, render_scale));
    for (BpMediaTarget *target in renderer.targets) {
        target.renderScale = scale;
        if (!target.window) continue;
        CGFloat backing = target.window.screen ? target.window.screen.backingScaleFactor : 1.0;
        if (target.imageLayer) target.imageLayer.contentsScale = backing;
        if (target.playerLayer) target.playerLayer.contentsScale = backing;
        if (!target.metalLayer) continue;
        target.metalLayer.contentsScale = backing;
        NSRect bounds = target.window.contentView.bounds;
        target.metalLayer.drawableSize = CGSizeMake(fmax(1.0, round(bounds.size.width * backing * scale)),
            fmax(1.0, round(bounds.size.height * backing * scale)));
        if (!target.displayPaused && !target.globalPaused) [target requestRedraw];
    }
}

void bp_mac_media_teardown(BpMediaRenderer *renderer) {
    if (!renderer) return;
    for (BpMediaTarget *t in renderer.targets) {
        if (t.player) [t.player pause];
        if (t.displayLink) [t.displayLink invalidate];
        if (t.playerLayer) [t.playerLayer removeFromSuperlayer];
        if (t.metalLayer) [t.metalLayer removeFromSuperlayer];
        bp_mac_web_teardown_target(t);
        t.webDelegate = nil;
        if (t.imageLayer) [t.imageLayer removeFromSuperlayer];
    }
    [renderer.targets removeAllObjects];
}
