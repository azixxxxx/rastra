#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include "bp_ui.h"
#include "../bp_host.h"
#include "bp_ui_assets.h"
#include "bp_ui_metal_shaders.h"
#include "bp_ui_metal_preview.h"

@interface BpGlyphBox : NSObject @property MTLRegion region; @property float ax, ay, advance, inkL, inkR; @end
@implementation BpGlyphBox @end
 static CTFontRef bp_font(BpUiMetalPresenter *p, uint16_t fid, float fs, float sc) {
    NSString *key = [NSString stringWithFormat:@"%u-%g-%g", fid, (double)fs, (double)sc]; CTFontRef f = (__bridge CTFontRef)p->fonts[key];
    if (f) return f;
    NSArray *names = @[@".AppleSystemUIFont", @"HelveticaNeue-Medium", @"HelveticaNeue-Bold", @"HelveticaNeue-Bold", @"Menlo", @"Menlo-Bold"];
    f = CTFontCreateWithName((__bridge CFStringRef)names[fid < BP_FONT_COUNT ? fid : 0], fs * sc, NULL);
    if (f) p->fonts[key] = (__bridge_transfer id)f; return f;
}
static CTLineRef bp_text_line(CTFontRef f, uint32_t cp) {
    if (cp > 0x10FFFFu || (cp >= 0xD800u && cp <= 0xDFFFu)) cp = 0xFFFDu; uint32_t be = CFSwapInt32HostToBig(cp);
    NSString *s = [[NSString alloc] initWithBytes:&be length:4 encoding:NSUTF32BigEndianStringEncoding]; if (!s) return NULL;
    return CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc]
        initWithString:s attributes:@{(__bridge id)kCTFontAttributeName : (__bridge id)f}]);
}
static double bp_advance(CTFontRef f, uint32_t cp) {
    UniChar ch = (UniChar)cp; CGGlyph glyph = 0;
    if (cp <= 0xFFFFu && !(cp >= 0xD800u && cp <= 0xDFFFu) && CTFontGetGlyphsForCharacters(f, &ch, &glyph, 1)) {
        CGSize adv; CTFontGetAdvancesForGlyphs(f, kCTFontOrientationDefault, &glyph, &adv, 1); return adv.width;
    }
    CTLineRef line = bp_text_line(f, cp); if (!line) return 0;
    double w = 1000000.0 - CTLineGetPenOffsetForFlush(line, 1.0, 1000000.0); CFRelease(line); return w;
}
static void bp_flush(id<MTLRenderCommandEncoder> enc, id<MTLBuffer> db, uint32_t *batchStart, uint32_t end) {
    if (end > *batchStart) {
        [enc setVertexBuffer:db offset:(NSUInteger)*batchStart * sizeof(BpDraw) atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:end - *batchStart];
        *batchStart = end;
    }
}
static void bp_bind_ui(id<MTLRenderCommandEncoder> enc, BpUiMetalPresenter *p, float sc, MTLScissorRect clip,
                       id<MTLBuffer> db, uint32_t start) {
    [enc setRenderPipelineState:p->pso]; [enc setFragmentBytes:(float[]){(float)p->width, (float)p->height, sc, 0} length:16 atIndex:0];
    [enc setVertexBytes:(float[]){(float)p->width, (float)p->height, sc, 0} length:16 atIndex:1];
    [enc setFragmentTexture:p->blurB atIndex:0]; [enc setFragmentTexture:p->noise atIndex:1];
    [enc setFragmentTexture:p->atlas atIndex:3]; [enc setFragmentSamplerState:p->lin atIndex:0];
    [enc setFragmentSamplerState:p->near atIndex:1]; [enc setScissorRect:clip]; if (start) [enc setVertexBuffer:db offset:0 atIndex:0];
}
@implementation BpUiMetalPresenter
- (void)push:(uint32_t)type key:(uint32_t)key x:(float)x y:(float)y dx:(float)dx dy:(float)dy {
    if (events.count >= 256u) return; BpUiEvent e = {type, key, 0, 0, x, y, dx, dy};
    NSEvent *event = NSApp.currentEvent; NSUInteger m = event.modifierFlags;
    e.mods = ((m & NSEventModifierFlagShift) ? BP_MOD_SHIFT : 0) | ((m & NSEventModifierFlagControl) ? BP_MOD_CTRL : 0)
        | ((m & NSEventModifierFlagOption) ? BP_MOD_ALT : 0) | ((m & NSEventModifierFlagCommand) ? BP_MOD_SUPER : 0);
    [events addObject:[NSValue valueWithBytes:&e objCType:@encode(BpUiEvent)]];
}
- (BpUiErr)ensure:(uint32_t)w h:(uint32_t)h {
    if (!w || !h || w > 16384u || h > 16384u || (uint64_t)w * h > 67108864u) return BP_UI_ERR_INVALID_ARG; BOOL needTarget = headless;
    if ((!needTarget || target) && blurA && width == w && height == h) return BP_UI_OK; id<MTLTexture> t = nil, a = nil, b = nil;
    uint32_t bw = w / 4u > 16u ? w / 4u : 16u, bh = h / 4u > 16u ? h / 4u : 16u; if (needTarget) {
        MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
        d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead; d.storageMode = MTLStorageModeShared;
        t = [device newTextureWithDescriptor:d]; if (!t) { fprintf(stderr, "rastra UI: Metal target allocation failed\n"); return BP_UI_ERR_DEVICE; }
    }
    MTLTextureDescriptor *bd = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:bw height:bh mipmapped:NO];
    bd.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead; bd.storageMode = MTLStorageModePrivate;
    a = [device newTextureWithDescriptor:bd]; b = [device newTextureWithDescriptor:bd];
    if (!a || !b) { fprintf(stderr, "rastra UI: Metal blur allocation failed\n"); return BP_UI_ERR_DEVICE; }
    id<MTLCommandBuffer> clearCmd = [queue commandBuffer]; id<MTLRenderCommandEncoder> clearEnc = nil; if (needTarget) {
        MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor]; rp.colorAttachments[0].texture = t;
        rp.colorAttachments[0].loadAction = MTLLoadActionClear; rp.colorAttachments[0].storeAction = MTLStoreActionStore;
        rp.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1);
        clearEnc = [clearCmd renderCommandEncoderWithDescriptor:rp]; [clearEnc endEncoding];
    }
    for (id<MTLTexture> tex in @[a, b]) {
        MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor]; rp.colorAttachments[0].texture = tex;
        rp.colorAttachments[0].loadAction = MTLLoadActionClear; rp.colorAttachments[0].storeAction = MTLStoreActionStore;
        rp.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1);
        clearEnc = [clearCmd renderCommandEncoderWithDescriptor:rp]; [clearEnc endEncoding];
    }
    [clearCmd commit]; [clearCmd waitUntilCompleted]; target = t; blurA = a; blurB = b; width = w; height = h; [self recalcBytes]; return BP_UI_OK;
}
- (void)recalcBytes {
    bytes = (headless && target ? (uint64_t)width * height * 4u : 0u) + (uint64_t)blurA.width * blurA.height * 8u
        + (uint64_t)atlasDim * atlasDim + 4096u + bp_ui_metal_preview_bytes(preview);
    if (!headless && layer) { NSSize s = layer.drawableSize; bytes += (uint64_t)s.width * (uint64_t)s.height * 8u; }
    for (id key in images) { id<MTLTexture> t = images[key]; bytes += (uint64_t)t.width * t.height * 4u; }
}
- (void)prepareAtlas:(float)sc {
    uint32_t dim = sc >= 1.5f ? BP_UI_ATLAS_DIM_HIDPI : BP_UI_ATLAS_DIM;
    if (atlas && atlasDim == dim && !atlasResetPending) return;
    MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:dim height:dim mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead | MTLTextureUsageRenderTarget; td.storageMode = MTLStorageModePrivate;
    id<MTLTexture> fresh = [device newTextureWithDescriptor:td]; if (!fresh) return;
    id<MTLCommandBuffer> cmd = [queue commandBuffer]; MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor];
    rp.colorAttachments[0].texture = fresh; rp.colorAttachments[0].loadAction = MTLLoadActionClear;
    rp.colorAttachments[0].storeAction = MTLStoreActionStore; rp.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0);
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rp]; [enc endEncoding]; [cmd commit]; [cmd waitUntilCompleted];
    atlas = fresh; atlasDim = dim; atlasX = atlasY = atlasRowH = 0; atlasResetPending = NO; [glyphs removeAllObjects];
}
- (BpUiErr)renderTo:(id<MTLTexture>)rt cmds:(const BpUiCmd *)cmds count:(uint32_t)n
               text:(const char *)text len:(uint32_t)tl scale:(float)sc drawable:(id<CAMetalDrawable>)drawable {
    if (!rt || (!cmds && n) || (!text && tl) || !(sc > 0.0f)) return BP_UI_ERR_INVALID_ARG;
    if (n > BP_UI_MAX_CMDS || tl > BP_UI_MAX_TEXT_BYTES) return BP_UI_ERR_INVALID_ARG; [self prepareAtlas:sc]; size_t drawCap = (size_t)n * 8u + 32u;
    for (uint32_t ci = 0; ci < n; ci++) {
        const BpUiCmd *c = &cmds[ci]; if (c->kind > BP_UI_CMD_BLUR_CAPTURE || (c->kind == BP_UI_CMD_TEXT &&
            (c->text_off > tl || c->text_len > tl - c->text_off))) return BP_UI_ERR_INVALID_ARG;
        if (c->kind == BP_UI_CMD_TEXT) drawCap += c->text_len;
    }
    id<MTLBuffer> db = [device newBufferWithLength:drawCap * sizeof(BpDraw) options:MTLResourceStorageModeShared]; if (!db) return BP_UI_ERR_OOM;
    BpDraw *ds = db.contents; uint32_t dn = 0, batchStart = 0, depth = 0, rawDepth = 0; MTLScissorRect clips[16], cur = {0, 0, width, height};
    id<MTLCommandBuffer> cmd = [queue commandBuffer]; if (!cmd) { fprintf(stderr, "rastra UI: commandBuffer nil\n"); return BP_UI_ERR_DEVICE; }
    for (uint32_t ci = 0; ci < n; ci++) {
        const BpUiCmd *c = &cmds[ci]; if (c->kind != BP_UI_CMD_TEXT) continue;
        for (uint32_t j = c->text_off; j < c->text_off + c->text_len;) {
            uint32_t pos = j, cp = bp_ui_utf8_decode(text, c->text_off + c->text_len, &pos); j = pos;
            (void)[self glyph:cp font:c->font_id size:c->p0 sc:sc cmd:cmd];
        }
    }
    MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor]; rp.colorAttachments[0].texture = rt;
    rp.colorAttachments[0].loadAction = MTLLoadActionClear; rp.colorAttachments[0].storeAction = MTLStoreActionStore;
    rp.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1);
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rp]; if (!enc) return BP_UI_ERR_DEVICE;
    bp_bind_ui(enc, self, sc, cur, db, 0); for (uint32_t ci = 0; ci < n; ci++) {
        const BpUiCmd *c = &cmds[ci]; if (c->kind == BP_UI_CMD_NONE) continue; if (c->kind == BP_UI_CMD_CLIP_PUSH) {
            bp_flush(enc, db, &batchStart, dn); rawDepth++; if (depth >= 16u) continue;
            float x0 = fminf(c->x, c->x + c->w) * sc, x1 = fmaxf(c->x, c->x + c->w) * sc;
            float y0 = fminf(c->y, c->y + c->h) * sc, y1 = fmaxf(c->y, c->y + c->h) * sc;
            uint32_t l = (uint32_t)floorf(fminf((float)width, fmaxf(0, fmaxf(x0, cur.x))));
            uint32_t t = (uint32_t)floorf(fminf((float)height, fmaxf(0, fmaxf(y0, cur.y))));
            uint32_t r = (uint32_t)ceilf(fminf((float)width, fminf(x1, (float)(cur.x + cur.width))));
            uint32_t b = (uint32_t)ceilf(fminf((float)height, fminf(y1, (float)(cur.y + cur.height))));
            MTLScissorRect q = {l, t, r > l ? r - l : 0, b > t ? b - t : 0};
            if (!(c->flags & BP_UI_FLAG_CLIP_X)) { q.x = cur.x; q.width = cur.width; }
            if (!(c->flags & BP_UI_FLAG_CLIP_Y)) { q.y = cur.y; q.height = cur.height; }
            clips[depth++] = q; cur = q; [enc setScissorRect:cur]; continue;
        }
        if (c->kind == BP_UI_CMD_CLIP_POP) {
            bp_flush(enc, db, &batchStart, dn); if (rawDepth) { rawDepth--; if (rawDepth < depth) { depth = rawDepth;
                cur = depth ? clips[depth - 1] : (MTLScissorRect){0, 0, width, height}; [enc setScissorRect:cur]; } }
            continue;
        }
        if (c->kind == BP_UI_CMD_BLUR_CAPTURE) {
            bp_flush(enc, db, &batchStart, dn); [enc endEncoding]; [self blur:cmd from:rt];
            rp.colorAttachments[0].loadAction = MTLLoadActionLoad; enc = [cmd renderCommandEncoderWithDescriptor:rp];
            if (!enc) return BP_UI_ERR_DEVICE; bp_bind_ui(enc, self, sc, cur, db, 0); continue;
        }
        if (c->kind == BP_UI_CMD_TEXT) {
            float spacing = c->p1 * sc, total = 0, minInk = 1e9f, maxInk = -1e9f;
            CTFontRef tf = (c->flags & BP_UI_FLAG_TEXT_VCENTER) ? bp_font(self, c->font_id, c->p0, sc) : NULL;
            float cap = (tf && CTFontGetCapHeight(tf) > 0.0) ? (float)CTFontGetCapHeight(tf) : (c->p0 * sc * 0.70f);
            float base = c->y * sc + (c->h * sc + cap) * 0.5f;
            for (uint32_t j = c->text_off; j < c->text_off + c->text_len;) {
                uint32_t pos = j, cp = bp_ui_utf8_decode(text, c->text_off + c->text_len, &pos); j = pos;
                BpGlyphBox *g = [self glyph:cp font:c->font_id size:c->p0 sc:sc cmd:cmd];
                if (g && g.inkR > g.inkL) { minInk = fminf(minInk, total + g.inkL); maxInk = fmaxf(maxInk, total + g.inkR); }
                total += g.advance + spacing;
            }
            total = fmaxf(0, total - spacing);
            float pen = (c->flags & BP_UI_FLAG_TEXT_RIGHT) ? c->w * sc - total : ((c->flags & BP_UI_FLAG_TEXT_CENTER)
                ? (maxInk > minInk ? (c->w * sc - (minInk + maxInk)) * 0.5f : (c->w * sc - total) * 0.5f) : 0);
            float inv = 1.0f / (float)atlasDim;
            for (uint32_t j = c->text_off; j < c->text_off + c->text_len;) {
                uint32_t pos = j, cp = bp_ui_utf8_decode(text, c->text_off + c->text_len, &pos); j = pos;
                BpGlyphBox *g = [self glyph:cp font:c->font_id size:c->p0 sc:sc cmd:cmd]; if (!g || dn >= drawCap) continue;
                float gx = floorf(c->x * sc + pen + g.ax + 0.5f), gw = (float)g.region.size.width, gh = (float)g.region.size.height;
                float gy = floorf(((c->flags & BP_UI_FLAG_TEXT_VCENTER) ? (base - g.ay) : (c->y * sc)) + 0.5f);
                ds[dn++] = (BpDraw){{gx, gy, gw, gh}, {c->color.r, c->color.g, c->color.b, c->color.a}, {0},
                    {(float)g.region.origin.x * inv, (float)g.region.origin.y * inv, gw * inv, gh * inv}, BP_UI_CMD_TEXT, 0, 0, 0};
                pen += g.advance + spacing;
            }
            continue;
        }
        float x = c->x * sc, y = c->y * sc, w = c->w * sc, h = c->h * sc, sw = fmaxf(1, roundf(c->p0 * sc));
        if (c->kind == BP_UI_CMD_LINE) { x -= sw * 0.5f; y -= sw * 0.5f; w = fabsf(w) + sw; h = fabsf(h) + sw; }
        if (dn + 8 > drawCap) return BP_UI_ERR_OOM; if (c->kind == BP_UI_CMD_IMAGE) {
            id<MTLTexture> img = c->image_id == 1 ? (bp_ui_metal_preview_texture(preview) ?: images[@(c->image_id)]) : images[@(c->image_id)];
            if (!(c->flags & BP_UI_FLAG_IMAGE_BLUR) && !img) { fprintf(stderr, "rastra UI: missing image_id=%u\n", c->image_id); continue; }
            ds[dn] = (BpDraw){{x, y, w, h}, {c->color.r, c->color.g, c->color.b, c->color.a},
                {c->color2.r, c->color2.g, c->color2.b, c->color2.a}, {c->p0, c->p1, c->p2, c->p3}, c->kind, c->flags, 0, 0};
            [enc setFragmentTexture:img ?: blurB atIndex:2]; bp_flush(enc, db, &batchStart, ++dn); continue;
        }
        if (c->kind == BP_UI_CMD_GLASS && c->p3 > 0) {
            float pad = 10 * sc; ds[dn++] = (BpDraw){{x - pad, y - pad, w + pad * 2, h + pad * 2}, {0}, {0}, {0, 0, 0, c->p3}, 21, 0, 0, 0};
        }
        float border = (c->kind == BP_UI_CMD_RECT || c->kind == BP_UI_CMD_GLASS) ? c->p0 * sc : c->p0;
        ds[dn++] = (BpDraw){{x, y, w, h}, {c->color.r, c->color.g, c->color.b, c->color.a},
            {c->color2.r, c->color2.g, c->color2.b, c->color2.a}, {border, c->p1, c->p2, c->p3}, c->kind, c->flags, 0, 0};
    }
    bp_flush(enc, db, &batchStart, dn); [enc endEncoding]; if (drawable) {
        __block dispatch_semaphore_t sem = inflight; [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) {
            if (cb.status != MTLCommandBufferStatusCompleted) fprintf(stderr, "rastra UI: GPU frame: %s\n", cb.error.localizedDescription.UTF8String);
            dispatch_semaphore_signal(sem);
        }]; [cmd presentDrawable:(id<MTLDrawable>)drawable]; [cmd commit]; return BP_UI_OK;
    }
    [cmd commit]; [cmd waitUntilCompleted]; if (cmd.status != MTLCommandBufferStatusCompleted) {
        fprintf(stderr, "rastra UI: render failed: %s\n", cmd.error.localizedDescription.UTF8String); return BP_UI_ERR_DEVICE;
    }
    return BP_UI_OK;
}
- (BpGlyphBox *)glyph:(uint32_t)cp font:(uint16_t)fid size:(float)fs sc:(float)sc cmd:(id<MTLCommandBuffer>)cmd {
    CTFontRef f = bp_font(self, fid, fs, sc); if (!f) return nil;
    NSString *key = [NSString stringWithFormat:@"%u-%g-%g-%u", fid, (double)fs, (double)sc, cp]; BpGlyphBox *g = glyphs[key]; if (g) return g;
    CGFloat ascent = CTFontGetAscent(f), descent = CTFontGetDescent(f); double advance = bp_advance(f, cp);
    NSUInteger gw = ceilf(advance) + 4, gh = ceilf(ascent + descent) + 4; if (gw > atlasDim || gh > atlasDim) return nil;
    if (atlasX + gw > atlasDim) { atlasX = 0; atlasY += atlasRowH + 1; atlasRowH = 0; }
    if (atlasY + gh > atlasDim) {
        if (!atlasResetPending) fprintf(stderr, "rastra UI: glyph atlas full; reset scheduled for next frame\n");
        atlasResetPending = YES; return nil;
    }
    CGColorSpaceRef cs = CGColorSpaceCreateDeviceGray(); if (!cs) return nil;
    CGContextRef ctx = CGBitmapContextCreate(NULL, gw, gh, 8, gw, cs, (CGBitmapInfo)kCGImageAlphaNone); if (!ctx) { CGColorSpaceRelease(cs); return nil; }
    CGContextSetGrayFillColor(ctx, 1, 1); CGContextFillRect(ctx, CGRectMake(0, 0, gw, gh)); CGContextSetGrayFillColor(ctx, 0, 1);
    CTLineRef line = bp_text_line(f, cp); if (!line) { CGContextRelease(ctx); CGColorSpaceRelease(cs); return nil; }
    CGContextSaveGState(ctx); CGContextTranslateCTM(ctx, 2, 2 + descent); CTLineDraw(line, ctx); CGContextRestoreGState(ctx); CFRelease(line);
    uint8_t *row = CGBitmapContextGetData(ctx); CGColorSpaceRelease(cs); NSUInteger minX = gw, maxX = 0;
    for (NSUInteger i = 0; i < gw * gh; i++) {
        uint8_t cov = (uint8_t)(255u - row[i]); row[i] = cov;
        if (cov > 16u) { NSUInteger col = i % gw; if (col < minX) minX = col; if (col + 1u > maxX) maxX = col + 1u; }
    }
    MTLTextureDescriptor *sd = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:gw height:gh mipmapped:NO];
    sd.usage = MTLTextureUsageShaderRead; sd.storageMode = MTLStorageModeShared;
    id<MTLTexture> staging = [device newTextureWithDescriptor:sd]; if (!staging) { CGContextRelease(ctx); return nil; }
    [staging replaceRegion:MTLRegionMake2D(0, 0, gw, gh) mipmapLevel:0 withBytes:row bytesPerRow:gw];
    id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
    [blit copyFromTexture:staging sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
        sourceSize:MTLSizeMake(gw, gh, 1) toTexture:atlas destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(atlasX, atlasY, 0)];
    [blit endEncoding]; CGContextRelease(ctx);
    g = [BpGlyphBox new]; g.region = MTLRegionMake2D(atlasX, atlasY, gw, gh); g.ax = 0; g.ay = (float)gh - 2.0f - (float)descent;
    g.advance = (float)advance; g.inkL = maxX > minX ? (float)minX : 0.0f; g.inkR = maxX > minX ? (float)maxX : 0.0f;
    glyphs[key] = g; atlasX += gw + 1; atlasRowH = MAX(atlasRowH, gh); return g;
}
- (void)blur:(id<MTLCommandBuffer>)cmd from:(id<MTLTexture>)source {
    id<MTLTexture> src = source, dst = blurA; float dx = 1.0f / blurA.width, dy = 1.0f / blurA.height; for (uint32_t pass = 0; pass < 6; pass++) {
        MTLRenderPassDescriptor *rp = [MTLRenderPassDescriptor renderPassDescriptor]; rp.colorAttachments[0].texture = dst;
        rp.colorAttachments[0].loadAction = MTLLoadActionDontCare; rp.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> e = [cmd renderCommandEncoderWithDescriptor:rp]; if (!e) return;
        [e setRenderPipelineState:blurPso]; [e setFragmentTexture:src atIndex:0]; [e setFragmentSamplerState:lin atIndex:0];
        float ox = (pass % 3 == 0) ? (pass == 0 ? 1.0f / src.width : dx) : ((pass % 3 == 1) ? dx : 0);
        float oy = (pass % 3 == 0) ? (pass == 0 ? 1.0f / src.height : dy) : ((pass % 3 == 2) ? dy : 0);
        [e setFragmentBytes:(float[]){ox, oy, pass < 3 ? 0.0f : 1.0f, (float)dst.width, (float)dst.height} length:20 atIndex:0];
        [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3]; [e endEncoding];
        id<MTLTexture> next = dst == blurA ? blurB : blurA; src = dst; dst = next;
    }
}
@end
#define BP_UI_METAL_FAIL() do { bp_ui_metal_preview_destroy(p->preview); p->preview = NULL; return nil; } while (0)
 BpUiMetalPresenter *bp_ui_metal_create(uint32_t w, uint32_t h, float sc, BOOL headless) {
    BpUiMetalPresenter *p = [BpUiMetalPresenter new]; if (!p) return nil; p->preview = bp_ui_metal_preview_create(); if (!p->preview) BP_UI_METAL_FAIL();
    p->device = MTLCreateSystemDefaultDevice(); if (!p->device) BP_UI_METAL_FAIL();
    p->inflight = dispatch_semaphore_create(2); p->queue = [p->device newCommandQueue];
    MTLSamplerDescriptor *sd = [MTLSamplerDescriptor new]; sd.minFilter = MTLSamplerMinMagFilterLinear; sd.magFilter = sd.minFilter;
    p->lin = [p->device newSamplerStateWithDescriptor:sd];
    sd = [MTLSamplerDescriptor new]; sd.minFilter = MTLSamplerMinMagFilterNearest; sd.magFilter = sd.minFilter;
    sd.sAddressMode = MTLSamplerAddressModeRepeat; sd.tAddressMode = MTLSamplerAddressModeRepeat; p->near = [p->device newSamplerStateWithDescriptor:sd];
    NSError *error = nil; p->library = [p->device newLibraryWithSource:[NSString stringWithUTF8String:bp_ui_metal_msl] options:nil error:&error];
    if (!p->library) { fprintf(stderr, "rastra UI: MSL compile: %s\n", error.localizedDescription.UTF8String); BP_UI_METAL_FAIL(); }
    MTLRenderPipelineDescriptor *pd = [MTLRenderPipelineDescriptor new];
    pd.vertexFunction = [p->library newFunctionWithName:@"ui_vs"]; pd.fragmentFunction = [p->library newFunctionWithName:@"ui_fs"];
    pd.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm; pd.colorAttachments[0].blendingEnabled = YES;
    pd.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
    pd.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    pd.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorOne; pd.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    p->pso = [p->device newRenderPipelineStateWithDescriptor:pd error:&error];
    if (!p->pso) { fprintf(stderr, "rastra UI: pipeline: %s\n", error.localizedDescription.UTF8String); BP_UI_METAL_FAIL(); }
    pd = [MTLRenderPipelineDescriptor new]; pd.vertexFunction = [p->library newFunctionWithName:@"blur_vs"];
    pd.fragmentFunction = [p->library newFunctionWithName:@"blur_fs"]; pd.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA8Unorm;
    p->blurPso = [p->device newRenderPipelineStateWithDescriptor:pd error:&error];
    if (!p->blurPso) { fprintf(stderr, "rastra UI: blur pipeline: %s\n", error.localizedDescription.UTF8String); BP_UI_METAL_FAIL(); }
    MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:64 height:64 mipmapped:NO];
    td.usage = MTLTextureUsageShaderRead; td.storageMode = MTLStorageModeShared; p->noise = [p->device newTextureWithDescriptor:td];
    uint8_t n[4096]; bp_ui_generate_blue_noise_64(n); [p->noise replaceRegion:MTLRegionMake2D(0, 0, 64, 64) mipmapLevel:0 withBytes:n bytesPerRow:64];
    p->images = [NSMutableDictionary dictionary]; p->fonts = [NSMutableDictionary dictionary]; p->glyphs = [NSMutableDictionary dictionary];
    p->events = [NSMutableArray array]; p->drops = [NSMutableArray array]; p->width = w; p->height = h;
    p->scale = sc > 0 ? sc : 1; p->headless = headless; [p prepareAtlas:p->scale];
    if (!p->queue || !p->lin || !p->near || !p->noise || !p->atlas || [p ensure:w h:h] != BP_UI_OK) BP_UI_METAL_FAIL(); return p;
}
#undef BP_UI_METAL_FAIL
BpUiErr bp_ui_presenter_upload_image(BpUiPresenter *opaque, uint32_t image_id, const uint8_t *rgba, uint32_t w, uint32_t h) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (!p || !rgba || !image_id || image_id > BP_UI_MAX_IMAGES || !w || !h || w > 16384 || h > 16384 || (uint64_t)w * h > 16777216)
            return BP_UI_ERR_INVALID_ARG;
        MTLTextureDescriptor *d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO];
        d.usage = MTLTextureUsageShaderRead; d.storageMode = MTLStorageModePrivate; id<MTLTexture> tex = [p->device newTextureWithDescriptor:d];
        d.storageMode = MTLStorageModeShared; id<MTLTexture> staging = tex ? [p->device newTextureWithDescriptor:d] : nil;
        if (!tex || !staging) return BP_UI_ERR_OOM;
        [staging replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:rgba bytesPerRow:w * 4u];
        id<MTLCommandBuffer> cmd = [p->queue commandBuffer]; id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
        [blit copyFromTexture:staging sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0) sourceSize:MTLSizeMake(w, h, 1)
            toTexture:tex destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)]; [blit endEncoding]; [cmd commit];
        if (image_id == 1) bp_ui_metal_preview_clear(p->preview); p->images[@(image_id)] = tex; [p recalcBytes]; return BP_UI_OK;
    }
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
void bp_ui_presenter_measure_text(BpUiPresenter *opaque, const char *s, uint32_t len, uint16_t fid, float fs, float ls, float *ow, float *oh) {
    @autoreleasepool { BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque;
        if (!ow || !oh) return; *ow = *oh = 0; if (!p || !s || fid >= BP_FONT_COUNT || !(fs > 0)) return;
        float maxw = 0, w = 0; uint32_t lines = 1;
        for (uint32_t off = 0; off < len;) { uint32_t pos = off, cp = bp_ui_utf8_decode(s, len, &pos); off = pos;
            CTFontRef f = bp_font(p, fid, fs, p->scale);
            if (cp == '\n') { maxw = fmaxf(maxw, w); w = 0; lines++; } else if (f) w += (float)bp_advance(f, cp) / p->scale + ls; }
        *ow = fmaxf(0, fmaxf(maxw, w) - ls); *oh = fs * 1.25f * lines; }
}
BpUiErr bp_ui_presenter_present(BpUiPresenter *opaque, const BpUiCmd *c, uint32_t n, const char *t, uint32_t tl, float sc) {
    @autoreleasepool {
        BpUiMetalPresenter *p = (__bridge BpUiMetalPresenter *)opaque; if (!p || !p->layer) return BP_UI_ERR_UNSUPPORTED;
        if (p->window.isMiniaturized || (p->window.occlusionState & NSWindowOcclusionStateVisible) == 0) return BP_UI_OK;
        NSSize bounds = p->window.contentView.bounds.size; if (bounds.width <= 0 || bounds.height <= 0) return BP_UI_OK;
        p->scale = p->window.backingScaleFactor; p->layer.contentsScale = p->scale; sc = p->scale;
        p->layer.drawableSize = CGSizeMake(ceilf(bounds.width * p->scale), ceilf(bounds.height * p->scale));
        if (p->layer.drawableSize.width <= 0 || p->layer.drawableSize.height <= 0) return BP_UI_OK;
        BpUiErr err = [p ensure:(uint32_t)p->layer.drawableSize.width h:(uint32_t)p->layer.drawableSize.height]; if (err) return err;
        if (dispatch_semaphore_wait(p->inflight, dispatch_time(DISPATCH_TIME_NOW, 32 * NSEC_PER_MSEC)) != 0) return BP_UI_OK;
        id<CAMetalDrawable> d = [p->layer nextDrawable]; if (!d) { dispatch_semaphore_signal(p->inflight); return BP_UI_OK; }
        err = [p renderTo:d.texture cmds:c count:n text:t len:tl scale:sc drawable:d]; if (err != BP_UI_OK) dispatch_semaphore_signal(p->inflight);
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
        BpUiErr err = bp_ui_metal_preview_render_ex(p->preview, p->device, p->queue, shader_src, shader_len,
            params, params_len, srcTex, fx_src, fx_len, fx_params, fx_params_len, w, h, time, luma);
        if (err == BP_UI_OK) { if (source_image_id != 1u) [p->images removeObjectForKey:@(1)]; } else bp_ui_metal_preview_clear(p->preview);
        [p recalcBytes]; return err;
    }
}
