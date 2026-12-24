#include "bp_mac_internal.h"

#include <stdio.h>
#include <stdlib.h>

@interface BpMediaTarget : NSObject
@property (nonatomic, copy) NSString *displayId;
@property (nonatomic, weak) BpWallpaperWindow *window;
@property (nonatomic, strong) AVQueuePlayer *player;
@property (nonatomic, strong) AVPlayerLooper *looper;
@property (nonatomic, strong) AVPlayerLayer *playerLayer;
@property (nonatomic, strong) WKWebView *webView;
@property (nonatomic, strong) CALayer *imageLayer;
@property (nonatomic, assign) BOOL displayPaused;
@property (nonatomic, assign) BOOL globalPaused;
@property (nonatomic, assign) BOOL effectivePaused;
@end

@implementation BpMediaTarget
@end

@interface BpMediaRenderer : NSObject
@property (nonatomic, assign) int32_t kind;
@property (nonatomic, strong) NSMutableArray<BpMediaTarget *> *targets;
@end

@implementation BpMediaRenderer
@end

static NSString *bp_mac_escape_json_for_js(NSString *props_json) {
    NSData *propsData = [(props_json.length > 0 ? props_json : @"{}") dataUsingEncoding:NSUTF8StringEncoding];
    id propsObj = propsData ? [NSJSONSerialization JSONObjectWithData:propsData options:0 error:NULL] : nil;
    if (!propsObj || (![propsObj isKindOfClass:[NSDictionary class]] && ![propsObj isKindOfClass:[NSArray class]])) {
        propsObj = @{};
    }
    NSData *safeData = [NSJSONSerialization dataWithJSONObject:propsObj options:0 error:NULL];
    NSString *safe = safeData ? [[NSString alloc] initWithData:safeData encoding:NSUTF8StringEncoding] : @"{}";
    if (!safe) safe = @"{}";
    NSString *esc = [safe stringByReplacingOccurrencesOfString:@"\\" withString:@"\\\\"];
    esc = [esc stringByReplacingOccurrencesOfString:@"'" withString:@"\\'"];
    esc = [esc stringByReplacingOccurrencesOfString:@"\n" withString:@"\\n"];
    esc = [esc stringByReplacingOccurrencesOfString:@"\r" withString:@"\\r"];
    esc = [esc stringByReplacingOccurrencesOfString:[NSString stringWithFormat:@"%C", (unichar)0x2028] withString:@"\\u2028"];
    esc = [esc stringByReplacingOccurrencesOfString:[NSString stringWithFormat:@"%C", (unichar)0x2029] withString:@"\\u2029"];
    esc = [esc stringByReplacingOccurrencesOfString:@"</" withString:@"<\\/"];
    return esc;
}

static void bp_mac_media_apply_pause_state(BpMediaRenderer *renderer, BpMediaTarget *t) {
    BOOL wantPaused = t.displayPaused || t.globalPaused;
    if (renderer.kind == BP_MODE_VIDEO && t.player) {
        if (wantPaused && t.player.rate > 0.0f) [t.player pause];
        else if (!wantPaused && t.player.rate == 0.0f) [t.player play];
        t.effectivePaused = wantPaused;
        return;
    }
    if (renderer.kind == BP_MODE_WEB && t.webView) {
        if (wantPaused == t.effectivePaused) return;
        t.effectivePaused = wantPaused;
        NSString *js = wantPaused
            ? @"window.wallpaperPropertyListener && window.wallpaperPropertyListener.setPaused && window.wallpaperPropertyListener.setPaused(true);"
            : @"window.wallpaperPropertyListener && window.wallpaperPropertyListener.setPaused && window.wallpaperPropertyListener.setPaused(false);";
        [t.webView evaluateJavaScript:js completionHandler:nil];
        if (wantPaused) [t.window orderOut:nil];
        else [t.window orderFrontRegardless];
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
    if (![[NSFileManager defaultManager] fileExistsAtPath:path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return nil;
    }
    NSURL *url = [NSURL fileURLWithPath:path];
    if (!url) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    AVLayerVideoGravity gravity = AVLayerVideoGravityResizeAspectFill;
    if (scale_mode == BP_SCALE_FIT) gravity = AVLayerVideoGravityResizeAspect;
    else if (scale_mode == BP_SCALE_STRETCH) gravity = AVLayerVideoGravityResize;

    float vol = (float)volume / 100.0f;
    if (vol < 0.0f) vol = 0.0f;
    if (vol > 1.0f) vol = 1.0f;

    // Share AVURLAsset across monitors; keep 1 AVQueuePlayer + 1 AVPlayerLooper per monitor (M5).
    AVURLAsset *sharedAsset = [AVURLAsset URLAssetWithURL:url options:nil];
    BpMediaRenderer *renderer = [[BpMediaRenderer alloc] init];
    renderer.kind = BP_MODE_VIDEO;
    renderer.targets = [NSMutableArray arrayWithCapacity:windows.count];

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (NSUInteger i = 0; i < windows.count; i++) {
        BpWallpaperWindow *win = windows[i];
        AVPlayerItem *item = [AVPlayerItem playerItemWithAsset:sharedAsset];
        AVQueuePlayer *player = [[AVQueuePlayer alloc] init];
        AVPlayerLooper *looper = [AVPlayerLooper playerLooperWithPlayer:player templateItem:item];
        player.muted = muted || (i > 0);
        player.volume = vol;

        AVPlayerLayer *layer = [AVPlayerLayer playerLayerWithPlayer:player];
        layer.videoGravity = gravity;
        layer.frame = win.contentView.bounds;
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
    if (out_err) *out_err = BP_OK;
    if (windows.count == 0 || url_or_path.length == 0) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    bool is_http = [url_or_path hasPrefix:@"http://"] || [url_or_path hasPrefix:@"https://"];
    if (!is_http && ![[NSFileManager defaultManager] fileExistsAtPath:url_or_path]) {
        if (out_err) *out_err = BP_ERR_NOT_FOUND;
        return nil;
    }
    NSURL *url = is_http ? [NSURL URLWithString:url_or_path] : [NSURL fileURLWithPath:url_or_path];
    if (!url) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    NSString *escProps = bp_mac_escape_json_for_js(props_json);
    NSString *bridgeJs = [NSString stringWithFormat:
        @"window.__bpProps = JSON.parse('%@');"
        @"window.wallpaperPropertyListener = window.wallpaperPropertyListener || {};"
        @"window.addEventListener('DOMContentLoaded', function() {"
        @"  if (typeof window.wallpaperPropertyListener.applyUserProperties === 'function') {"
        @"    window.wallpaperPropertyListener.applyUserProperties(window.__bpProps);"
        @"  }"
        @"});", escProps];

    BpMediaRenderer *renderer = [[BpMediaRenderer alloc] init];
    renderer.kind = BP_MODE_WEB;
    renderer.targets = [NSMutableArray arrayWithCapacity:windows.count];

    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (BpWallpaperWindow *win in windows) {
        WKWebViewConfiguration *cfg = [[WKWebViewConfiguration alloc] init];
        WKUserScript *script = [[WKUserScript alloc] initWithSource:bridgeJs
                                                      injectionTime:WKUserScriptInjectionTimeAtDocumentStart
                                                   forMainFrameOnly:YES];
        [cfg.userContentController addUserScript:script];
        @try {
            [cfg.preferences setValue:@YES forKey:@"allowFileAccessFromFileURLs"];
        } @catch (NSException *ex) {
            fprintf(stderr, "bloodpaper: WKWebView file access warning: %s\n", ex.reason.UTF8String ?: "unknown");
        }
        WKWebView *web = [[WKWebView alloc] initWithFrame:win.contentView.bounds configuration:cfg];
        web.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
        if (is_http) [web loadRequest:[NSURLRequest requestWithURL:url]];
        else [web loadFileURL:url allowingReadAccessToURL:[url URLByDeletingLastPathComponent]];
        [win.contentView addSubview:web];

        BpMediaTarget *t = [[BpMediaTarget alloc] init];
        t.displayId = win.bpDisplayId ?: @"cg-0";
        t.window = win;
        t.webView = web;
        [renderer.targets addObject:t];
    }
    [CATransaction commit];
    [CATransaction flush];
    return renderer;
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
    CGImageRef img = src ? CGImageSourceCreateImageAtIndex(src, 0, NULL) : NULL;
    if (src) CFRelease(src);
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
    if (!renderer || renderer.kind != BP_MODE_WEB) return;
    NSString *esc = bp_mac_escape_json_for_js(props_json);
    NSString *js = [NSString stringWithFormat:
        @"window.__bpProps = JSON.parse('%@');"
        @"if (window.wallpaperPropertyListener && typeof window.wallpaperPropertyListener.applyUserProperties === 'function') {"
        @"  window.wallpaperPropertyListener.applyUserProperties(window.__bpProps);"
        @"}", esc];
    for (BpMediaTarget *t in renderer.targets) {
        if (t.webView) [t.webView evaluateJavaScript:js completionHandler:nil];
    }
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

void bp_mac_media_teardown(BpMediaRenderer *renderer) {
    if (!renderer) return;
    for (BpMediaTarget *t in renderer.targets) {
        if (t.player) [t.player pause];
        if (t.playerLayer) [t.playerLayer removeFromSuperlayer];
        if (t.webView) {
            [t.webView stopLoading];
            [t.webView removeFromSuperview];
        }
        if (t.imageLayer) [t.imageLayer removeFromSuperlayer];
        if (t.effectivePaused && t.window) [t.window orderFrontRegardless];
    }
    [renderer.targets removeAllObjects];
}
