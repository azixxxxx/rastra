#import <AppKit/AppKit.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "bp_ui.h"
#include "../bp_host.h"
#include "bp_ui_metal_preview.h"

@interface BpUiWindow : NSWindow
@property (nonatomic, weak) BpUiMetalPresenter *presenter;
@end
@implementation BpUiWindow
- (BOOL)performKeyEquivalent:(NSEvent *)e {
    NSUInteger m = e.modifierFlags;
    if ((m & NSEventModifierFlagCommand) != 0) {
        NSString *ch = e.charactersIgnoringModifiers.lowercaseString;
        unsigned short kc = e.keyCode;
        if ([ch isEqualToString:@"q"] || [ch isEqualToString:@"w"] || kc == 12 || kc == 13) {
            [self.presenter push:BP_EV_CLOSE key:0 x:0 y:0 dx:0 dy:0]; return YES;
        }
        if (([ch isEqualToString:@"f"] || kc == 3) && (m & NSEventModifierFlagControl) != 0) {
            [self toggleFullScreen:nil]; return YES;
        }
        if (([ch isEqualToString:@"v"] || kc == 9) && (m & (NSEventModifierFlagControl | NSEventModifierFlagOption)) == 0) {
            NSString *clip = [NSPasteboard.generalPasteboard stringForType:NSPasteboardTypeString];
            BpUiMetalPresenter *p = self.presenter;
            if (p && clip.length) {
                uint32_t emitted = 0;
                for (NSUInteger i = 0; i < clip.length && emitted < 256u;) {
                    unichar c1 = [clip characterAtIndex:i++]; uint32_t cp = c1;
                    if (c1 >= 0xD800u && c1 <= 0xDBFFu && i < clip.length) {
                        unichar c2 = [clip characterAtIndex:i];
                        if (c2 >= 0xDC00u && c2 <= 0xDFFFu) { cp = 0x10000u + ((c1 - 0xD800u) << 10) + (c2 - 0xDC00u); ++i; }
                        else cp = 0xFFFDu;
                    } else if (c1 >= 0xD800u && c1 <= 0xDFFFu) cp = 0xFFFDu;
                    if (cp < 0x20u || cp == 0x7Fu) continue;
                    if (p->events.count >= 256u) [p->events removeObjectAtIndex:0];
                    BpUiEvent v = {BP_EV_TEXT_INPUT, BP_KEY_CHAR, 0, cp, 0, 0, 0, 0};
                    [p->events addObject:[NSValue valueWithBytes:&v objCType:@encode(BpUiEvent)]];
                    ++emitted;
                }
            }
            return YES;
        }
    }
    return [super performKeyEquivalent:e];
}
- (void)keyDown:(NSEvent *)e { [self.presenter keyDown:e]; }
- (void)mouseMoved:(NSEvent *)e { [self.presenter mouseMoved:e]; }
- (void)mouseDragged:(NSEvent *)e { [self.presenter mouseDragged:e]; }
- (void)mouseDown:(NSEvent *)e { [self.presenter mouseDown:e]; }
- (void)mouseUp:(NSEvent *)e { [self.presenter mouseUp:e]; }
- (void)scrollWheel:(NSEvent *)e { [self.presenter scrollWheel:e]; }
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)s { return [self.presenter draggingEntered:s]; }
- (void)draggingExited:(id<NSDraggingInfo>)s { [self.presenter draggingExited:s]; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)s { return [self.presenter performDragOperation:s]; }
@end

@implementation BpUiMetalPresenter (WindowEvents)
- (void)windowDidResize:(NSNotification *)n {
    (void)n; self->scale = self->window.backingScaleFactor; self->layer.contentsScale = self->scale;
    [self push:BP_EV_RESIZE key:0 x:0 y:0 dx:0 dy:0];
}
- (void)windowDidChangeBackingProperties:(NSNotification *)n {
    (void)n; self->scale = self->window.backingScaleFactor; self->layer.contentsScale = self->scale;
    [self push:BP_EV_RESIZE key:0 x:0 y:0 dx:0 dy:0];
}
- (void)windowDidMiniaturize:(NSNotification *)n { (void)n; [self push:BP_EV_RESIZE key:0 x:0 y:0 dx:0 dy:0]; }
- (void)windowDidDeminiaturize:(NSNotification *)n {
    (void)n; self->scale = self->window.backingScaleFactor; self->layer.contentsScale = self->scale;
    [self push:BP_EV_RESIZE key:0 x:0 y:0 dx:0 dy:0];
}
- (BOOL)windowShouldClose:(NSWindow *)w { (void)w; [self push:BP_EV_CLOSE key:0 x:0 y:0 dx:0 dy:0]; return NO; }
- (void)keyDown:(NSEvent *)e {
    uint32_t k = BP_KEY_NONE;
    switch (e.keyCode) {
    case 53:k=BP_KEY_ESCAPE;break; case 36:case 76:k=BP_KEY_ENTER;break; case 48:k=BP_KEY_TAB;break;
    case 51:k=BP_KEY_BACKSP;break; case 126:k=BP_KEY_UP;break; case 125:k=BP_KEY_DOWN;break;
    case 123:k=BP_KEY_LEFT;break; case 124:k=BP_KEY_RIGHT;break; case 49:k=BP_KEY_SPACE;break;
    case 103: [self->window toggleFullScreen:nil]; return;
    }
    [self push:BP_EV_KEY_DOWN key:k x:0 y:0 dx:0 dy:0];
    NSUInteger m = e.modifierFlags;
    if ((m & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0) return;
    NSString *s = e.characters;
    uint32_t mods = ((m & NSEventModifierFlagShift) ? BP_MOD_SHIFT : 0) | ((m & NSEventModifierFlagOption) ? BP_MOD_ALT : 0);
    for (NSUInteger i = 0; i < s.length;) {
        unichar c1 = [s characterAtIndex:i++]; uint32_t cp = c1;
        if (c1 >= 0xD800u && c1 <= 0xDBFFu && i < s.length) {
            unichar c2 = [s characterAtIndex:i];
            if (c2 >= 0xDC00u && c2 <= 0xDFFFu) { cp = 0x10000u + ((c1 - 0xD800u) << 10) + (c2 - 0xDC00u); ++i; }
            else cp = 0xFFFDu;
        } else if (c1 >= 0xD800u && c1 <= 0xDFFFu) cp = 0xFFFDu;
        if (events.count >= 256u) [events removeObjectAtIndex:0];
        BpUiEvent v = {BP_EV_TEXT_INPUT, BP_KEY_CHAR, mods, cp, 0, 0, 0, 0};
        [events addObject:[NSValue valueWithBytes:&v objCType:@encode(BpUiEvent)]];
    }
}
- (void)mouseMoved:(NSEvent *)e {
    float y = (float)(window.contentView.bounds.size.height - e.locationInWindow.y) * scale;
    [self push:BP_EV_MOUSE_MOVE key:0 x:e.locationInWindow.x * scale y:y dx:e.deltaX dy:e.deltaY];
}
- (void)mouseDragged:(NSEvent *)e { [self mouseMoved:e]; }
- (void)mouseDown:(NSEvent *)e {
    float y = (float)(window.contentView.bounds.size.height - e.locationInWindow.y) * scale;
    [self push:BP_EV_MOUSE_DOWN key:0 x:e.locationInWindow.x * scale y:y dx:0 dy:0];
}
- (void)mouseUp:(NSEvent *)e {
    float y = (float)(window.contentView.bounds.size.height - e.locationInWindow.y) * scale;
    [self push:BP_EV_MOUSE_UP key:0 x:e.locationInWindow.x * scale y:y dx:0 dy:0];
}
- (void)scrollWheel:(NSEvent *)e {
    float y = (float)(window.contentView.bounds.size.height - e.locationInWindow.y) * scale;
    float dx = (float)e.scrollingDeltaX, dy = (float)e.scrollingDeltaY;
    if (e.hasPreciseScrollingDeltas) { dx /= 24.0f; dy /= 24.0f; }
    [self push:BP_EV_SCROLL key:0 x:e.locationInWindow.x * scale y:y dx:dx dy:dy];
}
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)s {
    (void)s; [self push:BP_EV_DROP_ENTER key:0 x:0 y:0 dx:0 dy:0]; return NSDragOperationCopy;
}
- (void)draggingExited:(id<NSDraggingInfo>)s { (void)s; [self push:BP_EV_DROP_LEAVE key:0 x:0 y:0 dx:0 dy:0]; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)s {
    NSArray<NSPasteboardItem *> *items = s.draggingPasteboard.pasteboardItems; uint32_t added = 0;
    for (NSPasteboardItem *item in items) {
        NSString *path = [item stringForType:NSPasteboardTypeFileURL]; if (!path) continue;
        NSURL *u = [NSURL URLWithString:path]; NSURL *fu = u.filePathURL ?: u; if (!fu.isFileURL || !fu.path) continue;
        if (drops.count < BP_UI_MAX_DROP_PATHS && [fu.path lengthOfBytesUsingEncoding:NSUTF8StringEncoding] + 1 <= BP_UI_DROP_PATH_CAP) {
            [drops addObject:fu.path]; ++added;
        }
    }
    [self push:(added ? BP_EV_DROP_FILES : BP_EV_DROP_LEAVE) key:0 x:0 y:0 dx:0 dy:0];
    return added > 0;
}
- (BpUiErr)cacheFrameCmds:(const BpUiCmd *)cmds count:(uint32_t)n text:(const char *)text len:(uint32_t)tl {
    // Self-alias guard for cached-frame re-present; external callers pass Clay's buffer and always copy.
    if (cmds == cacheCmds && text == cacheText && n == cacheCount && tl == cacheTextLen) return BP_UI_OK;
    BpUiCmd *nc = n ? (BpUiCmd *)malloc((size_t)n * sizeof(*nc)) : NULL;
    if (n && !nc) return BP_UI_ERR_OOM;
    if (n) memcpy(nc, cmds, (size_t)n * sizeof(*nc));
    char *nt = tl ? (char *)malloc(tl) : NULL;
    if (tl && !nt) { free(nc); return BP_UI_ERR_OOM; }
    if (tl) memcpy(nt, text, tl);
    free(cacheCmds); free(cacheText); cacheCmds = nc; cacheCount = n; cacheText = nt; cacheTextLen = tl;
    return BP_UI_OK;
}
- (void)presentCachedIfPending {
    if (destroyed || !framePending || !window || !layer) return;
    framePending = NO;
    (void)bp_ui_presenter_present((__bridge BpUiPresenter *)self, cacheCmds, cacheCount, cacheText, cacheTextLen, scale);
}
@end

BpUiPresenter *bp_ui_presenter_create_headless(uint32_t w, uint32_t h, float sc) {
    @autoreleasepool { return (__bridge_retained BpUiPresenter *)bp_ui_metal_create(w, h, sc, YES); }
}
BpUiPresenter *bp_ui_presenter_create_window(uint32_t w, uint32_t h, const char *title) {
    static BOOL launched = NO;
    @autoreleasepool {
        if (!NSThread.isMainThread) { fprintf(stderr, "rastra UI: window requires main thread\n"); return nil; }
        [NSApplication sharedApplication]; [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        if (!launched) { [NSApp finishLaunching]; launched = YES; }
        BpUiWindow *win = [[BpUiWindow alloc] initWithContentRect:NSMakeRect(0, 0, w, h)
            styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable
                | NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView
            backing:NSBackingStoreBuffered defer:NO];
        if (!win) return nil;
        float initScale = (float)(win.backingScaleFactor > 0.0 ? win.backingScaleFactor : 1.0);
        BpUiMetalPresenter *p = bp_ui_metal_create(1, 1, initScale, NO);
        if (!p) { [win close]; return nil; }
        p->window = win; win.presenter = p; p->scale = initScale;
        p->window.titleVisibility = NSWindowTitleHidden; p->window.titlebarAppearsTransparent = YES;
        p->window.movableByWindowBackground = NO; p->window.delegate = p; p->window.acceptsMouseMovedEvents = YES;
        p->window.title = [NSString stringWithUTF8String:title ?: ""] ?: @"Rastra";
        NSView *v = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, w, h)]; v.wantsLayer = YES; p->window.contentView = v;
        p->layer = [CAMetalLayer layer]; p->layer.device = p->device; p->layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        p->layer.framebufferOnly = NO; p->layer.maximumDrawableCount = 3; p->layer.contentsScale = p->scale;
        p->layer.drawableSize = CGSizeMake(w * p->scale, h * p->scale); v.layer = p->layer;
        [p->window registerForDraggedTypes:@[NSPasteboardTypeFileURL]]; [p->window makeKeyAndOrderFront:nil];
        [NSApp activate]; [p recalcBytes]; return (__bridge_retained BpUiPresenter *)p;
    }
}
void bp_ui_presenter_destroy(BpUiPresenter *opaque) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge_transfer BpUiMetalPresenter *)opaque; if (!p) return;
        p->destroyed = YES; p->framePending = NO;
        if (p->window) {
            p->window.delegate = nil; [p->window unregisterDraggedTypes]; [p->window close]; p->window = nil;
        }
        if (p->inflight) {
            uint32_t cnt = p->inflightCount ? p->inflightCount : 2u;
            for (uint32_t i = 0; i < cnt; ++i) dispatch_semaphore_wait(p->inflight, DISPATCH_TIME_FOREVER);
            for (uint32_t i = 0; i < cnt; ++i) dispatch_semaphore_signal(p->inflight);
        }
        free(p->cacheCmds); free(p->cacheText); p->cacheCmds = NULL; p->cacheText = NULL; p->cacheCount = p->cacheTextLen = 0;
        bp_ui_metal_preview_destroy(p->preview); p->preview = NULL;
        p->layer = nil; p->images = nil; p->fonts = nil; p->glyphs = nil; p->events = nil; p->drops = nil;
        p->target = nil; p->blurA = nil; p->blurB = nil; p->noise = nil; p->atlas = nil;
        p->pso = nil; p->blurPso = nil; p->library = nil; p->queue = nil; p->device = nil;
    }
}
uint32_t bp_ui_presenter_poll_events(BpUiPresenter *opaque, BpUiEvent *out, uint32_t cap) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; if (!p || !out || !cap) return 0;
        if (p->window) {
            uint32_t dequeued = 0;
            for (uint32_t i = 0; i < 128; ++i) {
                NSEvent *ev = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate distantPast]
                    inMode:NSDefaultRunLoopMode dequeue:YES];
                if (!ev) break; [NSApp sendEvent:ev]; ++dequeued;
            }
            if (dequeued > 0) [NSApp updateWindows];
            if (p->framePending) [p presentCachedIfPending];
        }
        uint32_t n = MIN(cap, p->events.count);
        for (uint32_t i = 0; i < n; ++i) { BpUiEvent e; [p->events[i] getValue:&e]; out[i] = e; }
        [p->events removeObjectsInRange:NSMakeRange(0, n)]; return n;
    }
}
uint32_t bp_ui_presenter_take_dropped_path(BpUiPresenter *opaque, char *out, uint32_t cap) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; if (!p || !out || !cap) return 0;
        while (p->drops.count) {
            NSString *s = p->drops.firstObject; [p->drops removeObjectAtIndex:0];
            const char *value = s.UTF8String; size_t len = strlen(value);
            if (len < cap) { memcpy(out, value, len + 1); return (uint32_t)len; }
            fprintf(stderr, "rastra UI: dropped path exceeds %u bytes; discarding\n", cap);
        }
        return 0;
    }
}
void bp_ui_presenter_window_size(BpUiPresenter *opaque, uint32_t *w, uint32_t *h, float *s) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; if (!p) return;
        if (p->window) {
            if (p->window.isMiniaturized) { if (w) *w = 0; if (h) *h = 0; if (s) *s = p->window.backingScaleFactor; return; }
            NSSize z = p->window.contentView.bounds.size;
            if (w) *w = (uint32_t)z.width; if (h) *h = (uint32_t)z.height; if (s) *s = p->window.backingScaleFactor;
        } else { if (w) *w = p->width; if (h) *h = p->height; if (s) *s = p->scale; }
    }
}
BpUiErr bp_ui_presenter_render_headless_png(BpUiPresenter *opaque, const BpUiCmd *c, uint32_t n, const char *t, uint32_t tl,
        uint32_t w, uint32_t h, float sc, const char *path) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (!p || !path || !*path) return BP_UI_ERR_INVALID_ARG; if (p->window) return BP_UI_ERR_UNSUPPORTED;
        BpUiErr err = [p ensure:w h:h]; if (err) return err;
        err = [p renderTo:p->target cmds:c count:n text:t len:tl scale:sc drawable:nil]; if (err) return err;
        size_t row = (size_t)w * 4u; uint8_t *rgba = malloc(row * h); if (!rgba) return BP_UI_ERR_OOM;
        [p->target getBytes:rgba bytesPerRow:row fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
        for (size_t i = 0; i < row * h; i += 4) { uint8_t v = rgba[i]; rgba[i] = rgba[i + 2]; rgba[i + 2] = v; }
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGDataProviderRef prov = CGDataProviderCreateWithData(NULL, rgba, row * h, NULL);
        CGImageRef img = CGImageCreate(w, h, 8, 32, row, cs, kCGImageAlphaLast | kCGBitmapByteOrderDefault, prov, NULL, false, kCGRenderingIntentDefault);
        CFMutableDataRef data = img ? CFDataCreateMutable(kCFAllocatorDefault, 0) : NULL;
        CGImageDestinationRef dst = data ? CGImageDestinationCreateWithData(data, (__bridge CFStringRef)UTTypePNG.identifier, 1, NULL) : NULL;
        BOOL ok = NO;
        if (dst) { CGImageDestinationAddImage(dst, img, NULL); ok = CGImageDestinationFinalize(dst); }
        size_t tmpLen = strlen(path) + 8; char *tmp = malloc(tmpLen); int fd = -1;
        if (!tmp) ok = NO;
        else if (ok && data) {
            snprintf(tmp, tmpLen, "%s.XXXXXX", path); fd = mkstemp(tmp);
            if (fd >= 0) {
                size_t off = 0, rem = CFDataGetLength(data); const uint8_t *bytes = CFDataGetBytePtr(data);
                while (off < rem) { ssize_t wr = write(fd, bytes + off, rem - off);
                    if (wr < 0 && errno == EINTR) continue; if (wr <= 0) { ok = NO; break; } off += (size_t)wr; }
                if (close(fd) != 0) ok = NO;
                if (!ok || rename(tmp, path) != 0) ok = NO; if (!ok) unlink(tmp);
            } else { ok = NO; fprintf(stderr, "rastra UI: PNG open: %s\n", strerror(errno)); }
        }
        if (tmp) free(tmp);
        if (dst) CFRelease(dst); if (data) CFRelease(data); if (img) CFRelease(img);
        if (prov) CGDataProviderRelease(prov); CGColorSpaceRelease(cs); free(rgba);
        return ok ? BP_UI_OK : BP_UI_ERR_IO;
    }
}
uint64_t bp_ui_presenter_gpu_bytes(BpUiPresenter *opaque) {
    @autoreleasepool { BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; return p ? p->bytes : 0; }
}
void bp_ui_presenter_free_image(BpUiPresenter *opaque, uint32_t image_id) {
    @autoreleasepool { BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; if (!p) return;
        if (image_id == 1) bp_ui_metal_preview_clear(p->preview); [p->images removeObjectForKey:@(image_id)]; [p recalcBytes]; }
}
BpUiErr bp_ui_presenter_upload_depth_r8(BpUiPresenter *opaque, const uint8_t *r8, uint32_t w, uint32_t h) {
    @autoreleasepool { BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (!p || !p->device || !p->preview) return BP_UI_ERR_INVALID_ARG;
        BpUiErr e = bp_ui_metal_preview_upload_depth_r8(p->preview, p->device, r8, w, h); [p recalcBytes]; return e; }
}
BpUiErr bp_ui_presenter_render_preview(BpUiPresenter *opaque, const char *src, size_t sl, const uint8_t *params, size_t pl,
        uint32_t w, uint32_t h, float time, float *luma) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (!p || !src || !sl || sl > BP_HOST_MAX_SHADER_BYTES || (pl && !params) || pl > BP_HOST_MAX_PARAMS_BYTES
            || !w || !h || w > BP_HOST_MAX_PREVIEW_DIM || h > BP_HOST_MAX_PREVIEW_DIM
            || (uint64_t)w * h * 4u > BP_HOST_MAX_ALLOC_BYTES || !isfinite(time)) return BP_UI_ERR_INVALID_ARG;
        if (!p->device || !p->queue || !p->preview) return BP_UI_ERR_UNSUPPORTED;
        BpUiErr err = bp_ui_metal_preview_render(p->preview, p->device, p->queue, src, sl, params, pl, w, h, time, p->headless != NO, luma);
        if (err == BP_UI_OK) { if (bp_ui_metal_preview_texture(p->preview)) [p->images removeObjectForKey:@(1)]; }
        else bp_ui_metal_preview_clear(p->preview);
        [p recalcBytes]; return err;
    }
}
BpUiErr bp_ui_presenter_render_preview_ex(BpUiPresenter *opaque, const char *shader_src, size_t shader_len,
    const uint8_t *params, size_t params_len, uint32_t source_image_id, const char *fx_src, size_t fx_len,
    const uint8_t *fx_params, size_t fx_params_len, uint32_t w, uint32_t h, float time, float *luma) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (!p || !p->device || !p->queue || !p->preview) return BP_UI_ERR_UNSUPPORTED;
        if (source_image_id > BP_UI_MAX_IMAGES) return BP_UI_ERR_INVALID_ARG;
        id<MTLTexture> srcTex = source_image_id ? p->images[@(source_image_id)] : nil;
        if (source_image_id && !srcTex) return BP_UI_ERR_INVALID_ARG;
        float dpr = p->scale > 0.0f ? p->scale : 1.0f;
        BpUiErr err = bp_ui_metal_preview_render_ex(p->preview, p->device, p->queue, shader_src, shader_len,
            params, params_len, srcTex, fx_src, fx_len, fx_params, fx_params_len, w, h, time, dpr, p->headless != NO, luma);
        if (err == BP_UI_OK) { if (source_image_id != 1u && bp_ui_metal_preview_texture(p->preview)) [p->images removeObjectForKey:@(1)]; }
        else bp_ui_metal_preview_clear(p->preview);
        [p recalcBytes]; return err;
    }
}
bool bp_ui_presenter_preview_pending(const BpUiPresenter *opaque) {
    @autoreleasepool { BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; return p && bp_ui_metal_preview_pending(p->preview); }
}
bool bp_ui_presenter_prefers_reduced_motion(void) { @autoreleasepool { return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion; } }
void bp_ui_presenter_set_title(BpUiPresenter *opaque, const char *title) {
    @autoreleasepool { BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (p && p->window) p->window.title = [NSString stringWithUTF8String:title ?: ""] ?: @"Rastra"; }
}
