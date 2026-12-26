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
#define BpUiPresenter BpUiMetalPresenter

typedef struct { float rect[4],ink[4],ink2[4],params[4],kind,flags,pad0,pad1; } BpDraw;
static uint32_t bp_mods(void){NSEvent *e=NSApp.currentEvent;if(!e)return 0;NSUInteger m=e.modifierFlags;return ((m&NSEventModifierFlagShift)?BP_MOD_SHIFT:0)|((m&NSEventModifierFlagControl)?BP_MOD_CTRL:0)|((m&NSEventModifierFlagOption)?BP_MOD_ALT:0)|((m&NSEventModifierFlagCommand)?BP_MOD_SUPER:0);}
static void bp_flush(id<MTLRenderCommandEncoder> enc,id<MTLBuffer> db,uint32_t *batchStart,uint32_t end) {
    uint32_t start = *batchStart;
    if (end > start) {
        [enc setVertexBuffer:db offset:(NSUInteger)start * sizeof(BpDraw) atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:6 instanceCount:end - start];
        *batchStart = end;
    }
}
@class BpUiMetalPresenter;
@interface BpGlyphBox : NSObject
@property MTLRegion region; @property float ax,ay,advance;
@end
@implementation BpGlyphBox
@end
@interface BpUiWindow : NSWindow
@property (nonatomic, weak) BpUiPresenter *presenter;
@end

@interface BpUiPresenter : NSObject <NSWindowDelegate, NSDraggingDestination> {
@public
    id<MTLDevice> device; id<MTLCommandQueue> queue; id<MTLLibrary> library;
    id<MTLRenderPipelineState> pso,blurPso; id<MTLSamplerState> lin,near;
    id<MTLTexture> target,blurA,blurB,noise,atlas;
    dispatch_semaphore_t inflight;
    NSMutableDictionary *images,*fonts,*glyphs; NSMutableArray *events,*drops;
    NSWindow *window; CAMetalLayer *layer; uint32_t width,height,atlasX,atlasY,atlasRowH;
    float scale; uint64_t bytes; BOOL headless; void *preview;
}
- (BpUiErr)ensure:(uint32_t)w h:(uint32_t)h;
- (BpUiErr)renderTo:(id<MTLTexture>)rt cmds:(const BpUiCmd *)cmds count:(uint32_t)n text:(const char *)text len:(uint32_t)tl scale:(float)sc drawable:(id<CAMetalDrawable>)drawable;
- (void)push:(uint32_t)type key:(uint32_t)key x:(float)x y:(float)y dx:(float)dx dy:(float)dy;
@end
static CTFontRef bp_font(BpUiMetalPresenter *p,uint16_t fid,float fs,float sc) {
    NSString *key=[NSString stringWithFormat:@"%u-%g-%g",fid,(double)fs,(double)sc]; CTFontRef f=(__bridge CTFontRef)p->fonts[key]; if(f)return f;
    NSArray *names=@[@".AppleSystemUIFont",@"HelveticaNeue-Medium",@"HelveticaNeue-Bold",@"HelveticaNeue-Bold",@"Menlo",@"Menlo-Bold"];
    f=CTFontCreateWithName((__bridge CFStringRef)names[fid<BP_FONT_COUNT?fid:0],fs*sc,NULL); if(f)p->fonts[key]=(__bridge_transfer id)f; return f;
}
static CTLineRef bp_text_line(CTFontRef f,uint32_t cp) {
    if(cp>0x10FFFFu||(cp>=0xD800u&&cp<=0xDFFFu))cp=0xFFFDu;
    uint32_t be=CFSwapInt32HostToBig(cp); NSString *s=[[NSString alloc] initWithBytes:&be length:4 encoding:NSUTF32BigEndianStringEncoding]; if(!s)return NULL;
    NSDictionary *attrs=@{(__bridge id)kCTFontAttributeName:(__bridge id)f}; return CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:s attributes:attrs]);
}
static double bp_advance(CTFontRef f,uint32_t cp) {
    UniChar ch=(UniChar)cp; CGGlyph glyph=0; if(cp<=0xFFFFu&&!(cp>=0xD800u&&cp<=0xDFFFu)&&CTFontGetGlyphsForCharacters(f,&ch,&glyph,1)){CGSize adv; CTFontGetAdvancesForGlyphs(f,kCTFontOrientationDefault,&glyph,&adv,1); return adv.width;}
    CTLineRef line=bp_text_line(f,cp); if(!line)return 0; double w=1000000.0-CTLineGetPenOffsetForFlush(line,1.0,1000000.0); CFRelease(line); return w;
}
@implementation BpUiPresenter
- (void)push:(uint32_t)type key:(uint32_t)key x:(float)x y:(float)y dx:(float)dx dy:(float)dy {
    if (events.count >= 256u) return;
    BpUiEvent e = {type,key,bp_mods(),0,x,y,dx,dy};
    [events addObject:[NSValue valueWithBytes:&e objCType:@encode(BpUiEvent)]];
}
- (BpUiErr)ensure:(uint32_t)w h:(uint32_t)h {
    if (!w || !h || w > 16384u || h > 16384u || (uint64_t)w*h > 67108864u) return BP_UI_ERR_INVALID_ARG;
    BOOL needTarget = headless;
    if ((!needTarget || target) && blurA && width == w && height == h) return BP_UI_OK;
    id<MTLTexture> t=nil; __strong id<MTLTexture> a=nil,b=nil; uint32_t bw=w/4u>16u?w/4u:16u,bh=h/4u>16u?h/4u:16u;
    if (needTarget) {
        MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:NO];
        d.usage=MTLTextureUsageRenderTarget|MTLTextureUsageShaderRead; d.storageMode=MTLStorageModeShared; t=[device newTextureWithDescriptor:d];
        if (!t) { fprintf(stderr,"rastra UI: Metal target allocation failed\n"); return BP_UI_ERR_DEVICE; }
    }
    MTLTextureDescriptor *bd=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:bw height:bh mipmapped:NO];
    bd.usage=MTLTextureUsageRenderTarget|MTLTextureUsageShaderRead; bd.storageMode=MTLStorageModeShared;
    a=[device newTextureWithDescriptor:bd]; b=[device newTextureWithDescriptor:bd];
    if (!a || !b) { fprintf(stderr,"rastra UI: Metal blur allocation failed\n"); return BP_UI_ERR_DEVICE; }
    target=t; blurA=a; blurB=b; width=w; height=h; [self recalcBytes]; return BP_UI_OK;
}
- (void)recalcBytes {
    bytes=(headless && target ? (uint64_t)width*height*4u : 0u)+(uint64_t)blurA.width*blurA.height*4u*2u+4096u+1048576u;
    if (!headless && layer) { NSSize s=layer.drawableSize; bytes+=(uint64_t)s.width*(uint64_t)s.height*4u*2u; }
    for (id key in images) { id<MTLTexture> t=images[key]; bytes+=(uint64_t)t.width*t.height*4u; }
}
- (BpUiErr)renderTo:(id<MTLTexture>)rt cmds:(const BpUiCmd *)cmds count:(uint32_t)n text:(const char *)text len:(uint32_t)tl scale:(float)sc drawable:(id<CAMetalDrawable>)drawable {
    if (!rt || (!cmds && n) || (!text && tl) || !(sc>0.0f)) return BP_UI_ERR_INVALID_ARG;
    if (n>BP_UI_MAX_CMDS || tl>BP_UI_MAX_TEXT_BYTES) return BP_UI_ERR_INVALID_ARG;
    size_t drawCap = (size_t)n * 8u + 32u;
    for (uint32_t ci=0;ci<n;ci++) if (cmds[ci].kind==BP_UI_CMD_TEXT) drawCap += cmds[ci].text_len;
    id<MTLBuffer> db=[device newBufferWithLength:drawCap*sizeof(BpDraw) options:MTLResourceStorageModeShared]; if(!db)return BP_UI_ERR_OOM; BpDraw *ds=db.contents;
    uint32_t dn=0,batchStart=0,depth=0,rawDepth=0; MTLScissorRect clips[16],cur={0,0,width,height};
    id<MTLCommandBuffer> cmd=[queue commandBuffer]; if (!cmd) { fprintf(stderr,"rastra UI: commandBuffer nil\n"); return BP_UI_ERR_DEVICE; }
    BpUiErr err=BP_UI_OK;
    MTLRenderPassDescriptor *rp=[MTLRenderPassDescriptor renderPassDescriptor]; rp.colorAttachments[0].texture=rt;
    rp.colorAttachments[0].loadAction=MTLLoadActionClear; rp.colorAttachments[0].storeAction=MTLStoreActionStore;
    rp.colorAttachments[0].clearColor=MTLClearColorMake(0,0,0,1);
    id<MTLRenderCommandEncoder> enc=[cmd renderCommandEncoderWithDescriptor:rp];
    if (!enc) { fprintf(stderr,"rastra UI: encoder nil\n"); return BP_UI_ERR_DEVICE; }
    [enc setRenderPipelineState:pso];
    [enc setFragmentBytes:(float[]){ (float)width,(float)height,sc,0 } length:16 atIndex:0]; [enc setVertexBytes:(float[]){ (float)width,(float)height,sc,0 } length:16 atIndex:1];
    [enc setFragmentTexture:blurA atIndex:0]; [enc setFragmentTexture:noise atIndex:1]; [enc setFragmentTexture:atlas atIndex:3];
    [enc setFragmentSamplerState:lin atIndex:0]; [enc setFragmentSamplerState:near atIndex:1];
    for (uint32_t ci=0;ci<n;ci++) {
        const BpUiCmd *c=&cmds[ci]; if(c->kind==BP_UI_CMD_NONE)continue;
        if (c->kind==BP_UI_CMD_CLIP_PUSH) {
            bp_flush(enc,db,&batchStart,dn); rawDepth++;
            if (depth<16u) {
                float x0=fminf(c->x,c->x+c->w)*sc,x1=fmaxf(c->x,c->x+c->w)*sc,y0=fminf(c->y,c->y+c->h)*sc,y1=fmaxf(c->y,c->y+c->h)*sc;
                uint32_t l=(uint32_t)floorf(fminf((float)width,fmaxf(0,fmaxf(x0,cur.x)))),t=(uint32_t)floorf(fminf((float)height,fmaxf(0,fmaxf(y0,cur.y))));
                uint32_t r=(uint32_t)ceilf(fminf((float)width,fminf(x1,(float)(cur.x+cur.width)))),b=(uint32_t)ceilf(fminf((float)height,fminf(y1,(float)(cur.y+cur.height))));
                clips[depth++]=(MTLScissorRect){l,t,r>l?r-l:0,b>t?b-t:0}; cur=clips[depth-1]; [enc setScissorRect:cur]; }
            continue;
        }
        if (c->kind==BP_UI_CMD_CLIP_POP) { bp_flush(enc,db,&batchStart,dn); if(rawDepth){rawDepth--; if(rawDepth<depth){depth=rawDepth; cur=depth?clips[depth-1]:(MTLScissorRect){0,0,width,height}; [enc setScissorRect:cur];}} continue; }
        if (c->kind==BP_UI_CMD_BLUR_CAPTURE) { bp_flush(enc,db,&batchStart,dn); [enc endEncoding]; [self blur:cmd from:rt]; rp.colorAttachments[0].loadAction=MTLLoadActionLoad; enc=[cmd renderCommandEncoderWithDescriptor:rp]; if(!enc){fprintf(stderr,"rastra UI: post-blur encoder nil\n");return BP_UI_ERR_DEVICE;} [enc setRenderPipelineState:pso]; [enc setFragmentBytes:(float[]){ (float)width,(float)height,sc,0 } length:16 atIndex:0]; [enc setVertexBytes:(float[]){ (float)width,(float)height,sc,0 } length:16 atIndex:1]; [enc setFragmentTexture:blurA atIndex:0]; [enc setFragmentTexture:noise atIndex:1]; [enc setFragmentTexture:atlas atIndex:3]; [enc setFragmentSamplerState:lin atIndex:0]; [enc setFragmentSamplerState:near atIndex:1]; [enc setScissorRect:cur]; continue; }
        if (c->kind==BP_UI_CMD_TEXT) {
            if (!text || c->text_off>tl || c->text_len>tl-c->text_off) { err=BP_UI_ERR_INVALID_ARG; goto done; }
            float spacing=c->p1*sc,pen=0,total=0;
            for (uint32_t j=0;j<c->text_len;) { uint32_t pos=c->text_off+j; uint32_t cp=bp_ui_utf8_decode(text,tl,&pos); j=pos-c->text_off; BpGlyphBox *g=[self glyph:cp font:c->font_id size:c->p0 sc:sc]; total+=g.advance+spacing; }
            total=fmaxf(0,total-spacing);
            if (c->flags&BP_UI_FLAG_TEXT_RIGHT) pen=c->w*sc-total;
            else if (c->flags&BP_UI_FLAG_TEXT_CENTER) pen=(c->w*sc-total)*0.5f;
            for (uint32_t j=0;j<c->text_len;) { uint32_t pos=c->text_off+j; uint32_t cp=bp_ui_utf8_decode(text,tl,&pos); j=pos-c->text_off;
                BpGlyphBox *g=[self glyph:cp font:c->font_id size:c->p0 sc:sc]; if (!g) continue;
                if (dn>=drawCap) { err=BP_UI_ERR_OOM; goto done; }
                float gx=floorf((c->x*sc+pen+g.ax)+0.5f),gy=floorf(c->y*sc+0.5f);
                ds[dn]=(BpDraw){{gx,gy,(float)g.region.size.width,(float)g.region.size.height},{c->color.r,c->color.g,c->color.b,c->color.a},{0},{0},4,0,0,0};
                ds[dn].params[0]=(float)g.region.origin.x/1024.0f; ds[dn].params[1]=(float)g.region.origin.y/1024.0f;
                ds[dn].params[2]=(float)g.region.size.width/1024.0f; ds[dn].params[3]=(float)g.region.size.height/1024.0f;
                dn++; pen+=g.advance+spacing;
            }
            continue;
        }
        float x=c->x*sc,y=c->y*sc,w=c->w*sc,h=c->h*sc,sw=fmaxf(1,roundf(c->p0*sc));
        if (c->kind==BP_UI_CMD_LINE) {
            float x0=c->x*sc,y0=c->y*sc,x1=x0+c->w*sc,y1=y0+c->h*sc;
            x=fminf(x0,x1)-sw*0.5f; y=fminf(y0,y1)-sw*0.5f; w=fabsf(x1-x0)+sw; h=fabsf(y1-y0)+sw;
        }
        if (c->kind==BP_UI_CMD_TICKS) {
            if (dn+8>drawCap) { err=BP_UI_ERR_OOM; goto done; }
            float arm=fmaxf(1,c->p0*sc),tw=fmaxf(1,roundf(c->p1*sc)),inset=(c->flags&BP_UI_FLAG_TICKS_INNER)?9*sc:0;
            float xx=c->x*sc+inset,yy=c->y*sc+inset,ww=c->w*sc-2*inset,hh=c->h*sc-2*inset;
            float cx[4]={xx,xx+ww,xx,xx+ww},cy[4]={yy,yy,yy+hh,yy+hh};
            for(uint32_t k=0;k<4;k++) { float rx=cx[k]-arm*0.5f,ry=cy[k]-tw*0.5f;
                ds[dn++]=(BpDraw){{rx,ry,arm,tw},{c->color.r,c->color.g,c->color.b,c->color.a},{0},{0},1,0,0,0};
                ds[dn++]=(BpDraw){{cx[k]-tw*0.5f,cy[k]-arm*0.5f,tw,arm},{c->color.r,c->color.g,c->color.b,c->color.a},{0},{0},1,0,0,0}; }
            continue;
        }
        if (dn+2>drawCap) { err=BP_UI_ERR_OOM; goto done; }
        if (c->kind==BP_UI_CMD_IMAGE) {
            bp_flush(enc,db,&batchStart,dn);
            ds[dn]=(BpDraw){{x,y,w,h},{c->color.r,c->color.g,c->color.b,c->color.a},{c->color2.r,c->color2.g,c->color2.b,c->color2.a},{c->p0,c->p1,c->p2,c->p3},c->kind,c->flags,0,0};
            uint32_t imgIdx=dn++; id<MTLTexture> img=c->image_id==1?(bp_ui_metal_preview_texture(self->preview)?:images[@(c->image_id)]):images[@(c->image_id)];
            if (!(c->flags&BP_UI_FLAG_IMAGE_BLUR) && !img) fprintf(stderr,"rastra UI: missing image_id=%u\n",c->image_id);
            [enc setFragmentTexture:img?:blurA atIndex:2]; bp_flush(enc,db,&batchStart,imgIdx+1); continue;
        }
        if(c->kind==BP_UI_CMD_GLASS && c->p3>0.0f){float pad=10.0f*sc;ds[dn++]=(BpDraw){{x-pad,y-pad+3*sc,w+pad*2,h+pad*2},{0},{0},{0,0,0,c->p3},21,0,0,0};}
        ds[dn++]=(BpDraw){{x,y,w,h},{c->color.r,c->color.g,c->color.b,c->color.a},{c->color2.r,c->color2.g,c->color2.b,c->color2.a},{c->p0,c->p1,c->p2,c->p3},c->kind,c->flags,0,0};
        if(c->kind==BP_UI_CMD_LINE){ds[dn-1].params[0]=sw;ds[dn-1].params[1]=c->p2*sc;}
    }
    bp_flush(enc,db,&batchStart,dn);
done:
    if (enc) { [enc endEncoding]; enc=nil; }
    if (err!=BP_UI_OK) return err;
    if (drawable) {
        __block dispatch_semaphore_t sem = inflight;
        [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) { (void)cb; dispatch_semaphore_signal(sem); }];
        [cmd presentDrawable:(id<MTLDrawable>)drawable]; [cmd commit]; return BP_UI_OK;
    }
    [cmd commit]; [cmd waitUntilCompleted];
    if (cmd.status!=MTLCommandBufferStatusCompleted) { fprintf(stderr,"rastra UI: render failed: %s\n",cmd.error.localizedDescription.UTF8String); return BP_UI_ERR_DEVICE; }
    return BP_UI_OK;
}
- (BpGlyphBox *)glyph:(uint32_t)cp font:(uint16_t)fid size:(float)fs sc:(float)sc {
    CTFontRef f=bp_font(self,fid,fs,sc); if(!f)return nil;
    NSString *key=[NSString stringWithFormat:@"%u-%g-%g-%u",fid,(double)fs,(double)sc,cp]; BpGlyphBox *g=glyphs[key]; if (g) return g;
    CGFloat ascent=CTFontGetAscent(f),descent=CTFontGetDescent(f); double advance=bp_advance(f,cp);
    NSUInteger gw=ceilf(advance)+4,gh=ceilf(ascent+descent)+4;
    if (gw>1024||gh>1024) return nil;
    if (atlasX+gw>1024u) { atlasX=0; atlasY+=atlasRowH; atlasRowH=0; }
    if (atlasY+gh>1024u) { fprintf(stderr,"rastra UI: glyph atlas full, resetting\n"); [glyphs removeAllObjects]; atlasX=atlasY=atlasRowH=0; }
    CGColorSpaceRef cs=CGColorSpaceCreateDeviceGray(); if(!cs)return nil; CGContextRef ctx=CGBitmapContextCreate(NULL,gw,gh,8,gw,cs,(CGBitmapInfo)kCGImageAlphaNone); if(!ctx){CGColorSpaceRelease(cs);fprintf(stderr,"rastra UI: glyph bitmap allocation failed\n");return nil;}
    CGContextSetGrayFillColor(ctx,1,1); CGContextSetGrayStrokeColor(ctx,0,1); CGContextFillRect(ctx,CGRectMake(0,0,gw,gh)); CGContextSetGrayFillColor(ctx,0,1);
    CTLineRef drawLine=bp_text_line(f,cp); if(!drawLine){CGContextRelease(ctx);CGColorSpaceRelease(cs);fprintf(stderr,"rastra UI: CoreText line allocation failed\n");return nil;} CGContextSaveGState(ctx);CGContextTranslateCTM(ctx,2,2+descent);CTLineDraw(drawLine,ctx);CGContextRestoreGState(ctx);CFRelease(drawLine);
    uint8_t *row=CGBitmapContextGetData(ctx); CGColorSpaceRelease(cs); for(uint32_t i=0;i<gw*gh;i++)row[i]=(uint8_t)(255u-row[i]);
    [atlas replaceRegion:MTLRegionMake2D(atlasX,atlasY,gw,gh) mipmapLevel:0 withBytes:row bytesPerRow:gw];
    g=[BpGlyphBox new]; g.region=MTLRegionMake2D(atlasX,atlasY,gw,gh); g.ax=0; g.ay=ascent+2; g.advance=(float)advance; glyphs[key]=g;
    CGContextRelease(ctx); atlasX+=gw+1; atlasRowH=MAX(atlasRowH,gh); return g;
}
- (void)blur:(id<MTLCommandBuffer>)cmd from:(id<MTLTexture>)source {
    id<MTLTexture> src=source,dst=blurA; float dx=1.0f/blurA.width,dy=1.0f/blurA.height;
    for (uint32_t pass=0;pass<5;pass++) { MTLRenderPassDescriptor *rp=[MTLRenderPassDescriptor renderPassDescriptor]; rp.colorAttachments[0].texture=dst; rp.colorAttachments[0].loadAction=MTLLoadActionDontCare; rp.colorAttachments[0].storeAction=MTLStoreActionStore;
        id<MTLRenderCommandEncoder> e=[cmd renderCommandEncoderWithDescriptor:rp]; if(!e){fprintf(stderr,"rastra UI: blur encoder nil\n");return;} [e setRenderPipelineState:blurPso]; [e setFragmentTexture:src atIndex:0]; [e setFragmentSamplerState:lin atIndex:0];
        float spread = (pass < 3) ? 1.0f : 2.0f;
        [e setFragmentBytes:(float[]){pass%2==0?dx*spread:0,pass%2==1?dy*spread:0,(float)dst.width,(float)dst.height} length:16 atIndex:0]; [e drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3]; [e endEncoding];
        src=dst; dst=dst==blurA?blurB:blurA;
    }
}
- (void)windowDidResize:(NSNotification *)n { (void)n; [self push:BP_EV_RESIZE key:0 x:0 y:0 dx:0 dy:0]; }
- (BOOL)windowShouldClose:(NSWindow *)w { (void)w; [self push:BP_EV_CLOSE key:0 x:0 y:0 dx:0 dy:0]; return NO; }
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)s { (void)s; [self push:BP_EV_DROP_ENTER key:0 x:0 y:0 dx:0 dy:0]; return NSDragOperationCopy; }
- (void)draggingExited:(id<NSDraggingInfo>)s { (void)s; [self push:BP_EV_DROP_LEAVE key:0 x:0 y:0 dx:0 dy:0]; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)s {
    NSArray<NSPasteboardItem *> *items=s.draggingPasteboard.pasteboardItems; uint32_t added=0;
    for (NSPasteboardItem *item in items) { NSString *path=[item stringForType:NSPasteboardTypeFileURL]; if (!path) continue; NSURL *u=[NSURL URLWithString:path]; if (!u.isFileURL||!u.path) continue; if (drops.count<BP_UI_MAX_DROP_PATHS) { [drops addObject:u.path]; added++; } }
    if(added)[self push:BP_EV_DROP_FILES key:0 x:0 y:0 dx:0 dy:0]; return added>0;
}
- (void)keyDown:(NSEvent *)e { uint32_t k=BP_KEY_NONE; switch(e.keyCode) { case 53:k=BP_KEY_ESCAPE;break;case 36:case 76:k=BP_KEY_ENTER;break;case 48:k=BP_KEY_TAB;break;case 51:k=BP_KEY_BACKSP;break;case 126:k=BP_KEY_UP;break;case 125:k=BP_KEY_DOWN;break;case 123:k=BP_KEY_LEFT;break;case 124:k=BP_KEY_RIGHT;break;case 49:k=BP_KEY_SPACE;break; } [self push:BP_EV_KEY_DOWN key:k x:0 y:0 dx:0 dy:0]; NSString *s=e.characters; for (NSUInteger i=0;i<s.length&&events.count<256u;i++) { BpUiEvent v={BP_EV_TEXT_INPUT,BP_KEY_CHAR,bp_mods(),[s characterAtIndex:i],0,0,0,0}; [events addObject:[NSValue valueWithBytes:&v objCType:@encode(BpUiEvent)]]; } }
- (void)mouseMoved:(NSEvent *)e { float y=(float)(window.contentView.bounds.size.height-e.locationInWindow.y)*scale; [self push:BP_EV_MOUSE_MOVE key:0 x:e.locationInWindow.x*scale y:y dx:e.deltaX dy:e.deltaY]; }
- (void)mouseDragged:(NSEvent *)e { [self mouseMoved:e]; }
- (void)mouseDown:(NSEvent *)e { float y=(float)(window.contentView.bounds.size.height-e.locationInWindow.y)*scale; [self push:BP_EV_MOUSE_DOWN key:0 x:e.locationInWindow.x*scale y:y dx:0 dy:0]; }
- (void)mouseUp:(NSEvent *)e { float y=(float)(window.contentView.bounds.size.height-e.locationInWindow.y)*scale; [self push:BP_EV_MOUSE_UP key:0 x:e.locationInWindow.x*scale y:y dx:0 dy:0]; }
- (void)scrollWheel:(NSEvent *)e { float y=(float)(window.contentView.bounds.size.height-e.locationInWindow.y)*scale; [self push:BP_EV_SCROLL key:0 x:e.locationInWindow.x*scale y:y dx:e.scrollingDeltaX dy:e.scrollingDeltaY]; }
@end

@implementation BpUiWindow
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

static BpUiPresenter *bp_create(uint32_t w,uint32_t h,float sc,BOOL headless) {
    BpUiPresenter *p=[BpUiPresenter new]; if (!p) return nil; MTLTextureDescriptor *td=nil; NSError *error=nil; MTLRenderPipelineDescriptor *pd=nil; MTLSamplerDescriptor *sd=nil;
    p->preview=bp_ui_metal_preview_create(); if(!p->preview)return nil;
    p->device=MTLCreateSystemDefaultDevice(); if (!p->device) { fprintf(stderr,"rastra UI: MTLCreateSystemDefaultDevice returned nil\n"); goto fail; }
    p->inflight = dispatch_semaphore_create(2);
    p->queue=[p->device newCommandQueue];
    sd=[MTLSamplerDescriptor new]; sd.minFilter=MTLSamplerMinMagFilterLinear; sd.magFilter=sd.minFilter; p->lin=[p->device newSamplerStateWithDescriptor:sd];
    sd=[MTLSamplerDescriptor new]; sd.minFilter=MTLSamplerMinMagFilterNearest; sd.magFilter=sd.minFilter; sd.sAddressMode=MTLSamplerAddressModeRepeat; sd.tAddressMode=MTLSamplerAddressModeRepeat; p->near=[p->device newSamplerStateWithDescriptor:sd];
    p->library=[p->device newLibraryWithSource:[NSString stringWithUTF8String:bp_ui_metal_msl] options:nil error:&error];
    if (!p->library) { fprintf(stderr,"rastra UI: MSL compile: %s\n",error.localizedDescription.UTF8String); goto fail; }
    pd=[MTLRenderPipelineDescriptor new]; pd.vertexFunction=[p->library newFunctionWithName:@"ui_vs"]; pd.fragmentFunction=[p->library newFunctionWithName:@"ui_fs"];
    pd.colorAttachments[0].pixelFormat=MTLPixelFormatBGRA8Unorm; pd.colorAttachments[0].blendingEnabled=YES; pd.colorAttachments[0].sourceRGBBlendFactor=MTLBlendFactorSourceAlpha; pd.colorAttachments[0].destinationRGBBlendFactor=MTLBlendFactorOneMinusSourceAlpha; pd.colorAttachments[0].sourceAlphaBlendFactor=MTLBlendFactorOne; pd.colorAttachments[0].destinationAlphaBlendFactor=MTLBlendFactorOneMinusSourceAlpha;
    p->pso=[p->device newRenderPipelineStateWithDescriptor:pd error:&error]; if (!p->pso) { fprintf(stderr,"rastra UI: pipeline: %s\n",error.localizedDescription.UTF8String); goto fail; }
    pd=[MTLRenderPipelineDescriptor new]; pd.vertexFunction=[p->library newFunctionWithName:@"blur_vs"]; pd.fragmentFunction=[p->library newFunctionWithName:@"blur_fs"]; pd.colorAttachments[0].pixelFormat=MTLPixelFormatRGBA8Unorm;
    p->blurPso=[p->device newRenderPipelineStateWithDescriptor:pd error:&error]; if (!p->blurPso) { fprintf(stderr,"rastra UI: blur pipeline: %s\n",error.localizedDescription.UTF8String); goto fail; }
    td=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:64 height:64 mipmapped:NO]; td.usage=MTLTextureUsageShaderRead; td.storageMode=MTLStorageModeShared; p->noise=[p->device newTextureWithDescriptor:td];
    uint8_t n[4096]; bp_ui_generate_blue_noise_64(n); [p->noise replaceRegion:MTLRegionMake2D(0,0,64,64) mipmapLevel:0 withBytes:n bytesPerRow:64];
    td=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm width:1024 height:1024 mipmapped:NO]; td.usage=MTLTextureUsageShaderRead; td.storageMode=MTLStorageModeShared; p->atlas=[p->device newTextureWithDescriptor:td];
    if(!p->queue||!p->lin||!p->near||!p->noise||!p->atlas){fprintf(stderr,"rastra UI: Metal resource allocation failed\n");goto fail;}
    p->images=[NSMutableDictionary dictionary]; p->fonts=[NSMutableDictionary dictionary]; p->glyphs=[NSMutableDictionary dictionary]; p->events=[NSMutableArray array]; p->drops=[NSMutableArray array];
    p->width=w; p->height=h; p->scale=sc>0?sc:1; p->headless=headless;
    if ([p ensure:w h:h]!=BP_UI_OK) goto fail; return p;
fail: bp_ui_metal_preview_destroy(p->preview); p->preview=NULL; return nil;
}
#undef BpUiPresenter
BpUiPresenter *bp_ui_presenter_create_headless(uint32_t w,uint32_t h,float sc) { @autoreleasepool { return (__bridge_retained BpUiPresenter *)bp_create(w,h,sc,YES); } }
BpUiPresenter *bp_ui_presenter_create_window(uint32_t w,uint32_t h,const char *title) {
    @autoreleasepool { if (!NSThread.isMainThread) { fprintf(stderr,"rastra UI: window requires main thread\n"); return nil; }
        BpUiMetalPresenter *p=bp_create((uint32_t)(w*2),(uint32_t)(h*2),2,NO); if (!p) return nil;
        [NSApplication sharedApplication]; [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        [NSApp finishLaunching];
        p->window=[[BpUiWindow alloc] initWithContentRect:NSMakeRect(0,0,w,h) styleMask:NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable|NSWindowStyleMaskFullSizeContentView backing:NSBackingStoreBuffered defer:NO];
        ((BpUiWindow *)p->window).presenter=p; p->scale=p->window.backingScaleFactor;
        p->window.titleVisibility=NSWindowTitleHidden; p->window.titlebarAppearsTransparent=YES; p->window.movableByWindowBackground=NO;
        p->window.delegate=p; p->window.acceptsMouseMovedEvents=YES; p->window.title=[NSString stringWithUTF8String:title?:""]?:@"Rastra";
        NSView *v=[[NSView alloc] initWithFrame:NSMakeRect(0,0,w,h)]; v.wantsLayer=YES; p->window.contentView=v;
        p->layer=[CAMetalLayer layer]; p->layer.device=p->device; p->layer.pixelFormat=MTLPixelFormatBGRA8Unorm;
        p->layer.framebufferOnly=NO; p->layer.maximumDrawableCount=2; p->layer.drawableSize=CGSizeMake(w*p->scale,h*p->scale); v.layer=p->layer;
        [p->window registerForDraggedTypes:@[NSPasteboardTypeFileURL]]; [p->window makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES]; [p recalcBytes]; return (__bridge_retained BpUiPresenter *)p; }
}
void bp_ui_presenter_destroy(BpUiPresenter *opaque) { BpUiMetalPresenter *p=(__bridge_transfer BpUiMetalPresenter *)opaque; if(!p)return; bp_ui_metal_preview_destroy(p->preview); p->preview=NULL; if (p->window) { p->window.delegate=nil; [p->window unregisterDraggedTypes]; [p->window orderOut:nil]; } p->window=nil; p->layer=nil; p->images=nil; p->fonts=nil; p->glyphs=nil; p->events=nil; p->drops=nil; p->target=nil; p->blurA=nil; p->blurB=nil; p->noise=nil; p->atlas=nil; p->pso=nil; p->blurPso=nil; p->library=nil; p->queue=nil; p->device=nil; }
BpUiErr bp_ui_presenter_upload_image(BpUiPresenter *opaque,uint32_t image_id,const uint8_t *rgba,uint32_t w,uint32_t h) {
    BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if (!p||!rgba||!image_id||image_id>BP_UI_MAX_IMAGES||!w||!h||w>16384||h>16384||(uint64_t)w*h>16777216) return BP_UI_ERR_INVALID_ARG;
    if(image_id==1)bp_ui_metal_preview_clear(p->preview);
    id<MTLTexture> t=p->images[@(image_id)];
    if (!t || t.width!=w || t.height!=h) {
        MTLTextureDescriptor *d=[MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm width:w height:h mipmapped:NO]; d.usage=MTLTextureUsageShaderRead; d.storageMode=MTLStorageModeShared; t=[p->device newTextureWithDescriptor:d]; if (!t) return BP_UI_ERR_OOM;
        p->images[@(image_id)]=t; [p recalcBytes];
    }
    [t replaceRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0 withBytes:rgba bytesPerRow:w*4u]; return BP_UI_OK;
}
void bp_ui_presenter_free_image(BpUiPresenter *opaque,uint32_t image_id) { BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if (!p) return; if(image_id==1)bp_ui_metal_preview_clear(p->preview); [p->images removeObjectForKey:@(image_id)]; [p recalcBytes]; }
void bp_ui_presenter_measure_text(BpUiPresenter *opaque,const char *s,uint32_t len,uint16_t fid,float fs,float ls,float *ow,float *oh) {
    BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if (!ow||!oh) return; float total=0,ht=fs*1.25f; if (!p||!s) { *ow=*oh=0; return; }
    for (uint32_t off=0;off<len;) { uint32_t pos=off; uint32_t cp=bp_ui_utf8_decode(s,len,&pos); off=pos; CTFontRef f=bp_font(p,fid,fs,p->scale); if(f)total+=(float)bp_advance(f,cp)/p->scale+ls; }
    *ow=fmaxf(0,total-ls); *oh=ht;
}
BpUiErr bp_ui_presenter_render_headless_png(BpUiPresenter *opaque,const BpUiCmd *c,uint32_t n,const char *t,uint32_t tl,uint32_t w,uint32_t h,float sc,const char *path) {
    BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if (!p||!path||!*path) return BP_UI_ERR_INVALID_ARG; if (p->window) return BP_UI_ERR_UNSUPPORTED;
    BpUiErr err=[p ensure:w h:h]; if (err) return err; err=[p renderTo:p->target cmds:c count:n text:t len:tl scale:sc drawable:nil]; if (err) return err;
    size_t row=(size_t)w*4u; uint8_t *rgba=malloc(row*h); if (!rgba) return BP_UI_ERR_OOM;
    [p->target getBytes:rgba bytesPerRow:row fromRegion:MTLRegionMake2D(0,0,w,h) mipmapLevel:0];
    for(size_t i=0;i<row*h;i+=4){uint8_t t=rgba[i];rgba[i]=rgba[i+2];rgba[i+2]=t;}
    CGColorSpaceRef cs=CGColorSpaceCreateDeviceRGB(); CGDataProviderRef prov=CGDataProviderCreateWithData(NULL,rgba,row*h,NULL);
    CGImageRef img=CGImageCreate(w,h,8,32,row,cs,kCGImageAlphaLast|kCGBitmapByteOrderDefault,prov,NULL,false,kCGRenderingIntentDefault);
    CFMutableDataRef data=img?CFDataCreateMutable(kCFAllocatorDefault,0):NULL; CGImageDestinationRef dst=data?CGImageDestinationCreateWithData(data,(__bridge CFStringRef)UTTypePNG.identifier,1,NULL):NULL; BOOL ok=NO; if (dst) { CGImageDestinationAddImage(dst,img,NULL); ok=CGImageDestinationFinalize(dst); }
    char *tmp=malloc(strlen(path)+8); int fd=-1; if (ok && tmp && data) { snprintf(tmp,strlen(path)+8,"%s.XXXXXX",path); fd=mkstemp(tmp); if(fd>=0){ size_t off=0,rem=CFDataGetLength(data); const uint8_t *bp=CFDataGetBytePtr(data); while(off<rem) { ssize_t wr=write(fd,bp+off,rem-off); if(wr<=0){ok=NO;break;} off+=wr; } if(close(fd)!=0)ok=NO; if(!ok||rename(tmp,path)!=0)ok=NO; if(!ok)unlink(tmp); } else { ok=NO; fprintf(stderr,"rastra UI: PNG open: %s\n",strerror(errno)); } }
    if(tmp)free(tmp); if(dst)CFRelease(dst); if(data)CFRelease(data); if(img)CFRelease(img); if(prov)CGDataProviderRelease(prov); CGColorSpaceRelease(cs); free(rgba); return ok?BP_UI_OK:BP_UI_ERR_IO;
}
BpUiErr bp_ui_presenter_present(BpUiPresenter *opaque,const BpUiCmd *c,uint32_t n,const char *t,uint32_t tl,float sc) {
    BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if (!p||!p->layer) return BP_UI_ERR_UNSUPPORTED;
    p->layer.drawableSize=CGSizeMake(ceilf(p->window.contentView.bounds.size.width*p->window.backingScaleFactor),ceilf(p->window.contentView.bounds.size.height*p->window.backingScaleFactor)); p->scale=p->window.backingScaleFactor;
    BpUiErr err=[p ensure:(uint32_t)p->layer.drawableSize.width h:(uint32_t)p->layer.drawableSize.height]; if(err)return err;
    dispatch_semaphore_wait(p->inflight, DISPATCH_TIME_FOREVER);
    id<CAMetalDrawable> d=[p->layer nextDrawable]; if(!d){dispatch_semaphore_signal(p->inflight);return BP_UI_ERR_DEVICE;}
    err=[p renderTo:d.texture cmds:c count:n text:t len:tl scale:sc drawable:d];
    if(err!=BP_UI_OK) dispatch_semaphore_signal(p->inflight);
    [p recalcBytes]; return err;
}
uint32_t bp_ui_presenter_poll_events(BpUiPresenter *opaque,BpUiEvent *out,uint32_t cap) {
    BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if(!p||!out||!cap)return 0;
    @autoreleasepool {
        if (p->window) {
            NSEvent *ev = nil;
            while ((ev = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:[NSDate distantPast] inMode:NSDefaultRunLoopMode dequeue:YES]) != nil) {
                [NSApp sendEvent:ev];
            }
            [NSApp updateWindows];
        }
    }
    uint32_t n=MIN(cap,p->events.count); for(uint32_t i=0;i<n;i++){BpUiEvent e; [p->events[i] getValue:&e]; out[i]=e;} [p->events removeObjectsInRange:NSMakeRange(0,n)]; return n;
}
uint32_t bp_ui_presenter_take_dropped_path(BpUiPresenter *opaque,char *out,uint32_t cap) { BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if(!p||!out||!cap)return 0; NSString *s=p->drops.firstObject; if(!s)return 0; size_t n=MIN(cap-1,strlen(s.UTF8String)); memcpy(out,s.UTF8String,n); out[n]=0; [p->drops removeObjectAtIndex:0]; return (uint32_t)n; }
void bp_ui_presenter_window_size(BpUiPresenter *opaque,uint32_t *w,uint32_t *h,float *s) { BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if(!p||!p->window)return; NSSize z=p->window.contentView.bounds.size; if(w)*w=(uint32_t)z.width; if(h)*h=(uint32_t)z.height; if(s)*s=p->window.backingScaleFactor; }
uint64_t bp_ui_presenter_gpu_bytes(BpUiPresenter *opaque) { BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; return p?p->bytes+bp_ui_metal_preview_bytes(p->preview):0; }
BpUiErr bp_ui_presenter_render_preview(BpUiPresenter *opaque,const char *src,size_t sl,const uint8_t *params,size_t pl,uint32_t w,uint32_t h,float time,float *luma) {
    BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque;
    if(!p||!src||!sl||sl>BP_HOST_MAX_SHADER_BYTES||(pl&&!params)||pl>BP_HOST_MAX_PARAMS_BYTES||!w||!h||w>BP_HOST_MAX_PREVIEW_DIM||h>BP_HOST_MAX_PREVIEW_DIM||(uint64_t)w*h*4u>BP_HOST_MAX_ALLOC_BYTES||!isfinite(time))return BP_UI_ERR_INVALID_ARG;
    if(!p->device||!p->queue||!p->preview)return BP_UI_ERR_UNSUPPORTED;
    BpUiErr err=bp_ui_metal_preview_render(p->preview,p->device,p->queue,src,sl,params,pl,w,h,time,luma);
    if(err==BP_UI_OK)[p->images removeObjectForKey:@(1)];else bp_ui_metal_preview_clear(p->preview);
    [p recalcBytes];return err;
}
bool bp_ui_presenter_prefers_reduced_motion(void) { return NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion; }
void bp_ui_presenter_set_title(BpUiPresenter *opaque,const char *title) { BpUiMetalPresenter *p=(__bridge BpUiMetalPresenter *)opaque; if(p&&p->window)p->window.title=[NSString stringWithUTF8String:title?:""]?:@"Rastra"; }
