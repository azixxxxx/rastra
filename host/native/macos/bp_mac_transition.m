#include "bp_mac_internal.h"
#import <ScreenCaptureKit/ScreenCaptureKit.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define BP_TRANSITION_MAX_TARGETS 8u

typedef struct BpTransitionUniform {
    float progress;
    uint32_t kind;
    float width;
    float height;
} BpTransitionUniform;

@interface BpTransitionTarget : NSObject
@property (nonatomic, weak) BpWallpaperWindow *window;
@property (nonatomic, strong) CAMetalLayer *layer;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) id<MTLTexture> oldTexture;
@property (nonatomic, assign) CGSize imageSize;
@end
@implementation BpTransitionTarget
@end

@interface BpTransitionRunner : NSObject
@property (nonatomic, strong) NSMutableArray<BpTransitionTarget *> *targets;
@property (nonatomic, strong) id<MTLDevice> device;
@property (nonatomic, strong) id<MTLRenderPipelineState> pso;
@property (nonatomic, strong) id<MTLSamplerState> sampler;
@property (nonatomic, strong) NSTimer *link;
@property (nonatomic, assign) uint64_t startNs;
@property (nonatomic, assign) uint32_t durationMs;
@property (nonatomic, assign) uint32_t flywheelMs;
@property (nonatomic, assign) uint32_t kind;
@property (nonatomic, assign) BOOL running;
- (void)beginForWindows:(NSArray<BpWallpaperWindow *> *)windows;
- (void)finish;
- (void)step:(NSTimer *)timer;
- (void)captureWindow:(BpWallpaperWindow *)window into:(BpTransitionTarget *)target;
- (void)clearCapture:(BpTransitionTarget *)target;
@end

@implementation BpTransitionRunner
- (instancetype)init {
    if ((self = [super init])) {
        _targets = [NSMutableArray arrayWithCapacity:BP_TRANSITION_MAX_TARGETS];
        _device = MTLCreateSystemDefaultDevice();
        MTLSamplerDescriptor *sampler = [[MTLSamplerDescriptor alloc] init];
        sampler.minFilter = MTLSamplerMinMagFilterLinear;
        sampler.magFilter = MTLSamplerMinMagFilterLinear;
        sampler.sAddressMode = MTLSamplerAddressModeClampToEdge;
        sampler.tAddressMode = MTLSamplerAddressModeClampToEdge;
        _sampler = [_device newSamplerStateWithDescriptor:sampler];
    }
    return self;
}
- (BpTransitionTarget *)targetForWindow:(BpWallpaperWindow *)window {
    for (BpTransitionTarget *target in self.targets) if (target.window == window) return target;
    if (self.targets.count >= BP_TRANSITION_MAX_TARGETS || !self.device) return nil;
    BpTransitionTarget *target = [[BpTransitionTarget alloc] init];
    target.window = window;
    CAMetalLayer *layer = [CAMetalLayer layer];
    layer.device = self.device;
    layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
    layer.framebufferOnly = YES;
    layer.maximumDrawableCount = 2;
    layer.opacity = 0.0f;
    layer.hidden = YES;
    layer.frame = window.contentView.bounds;
    layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
    layer.contentsScale = window.screen ? window.screen.backingScaleFactor : 1.0;
    layer.drawableSize = CGSizeMake(fmax(1.0, round(layer.frame.size.width * layer.contentsScale)),
        fmax(1.0, round(layer.frame.size.height * layer.contentsScale)));
    target.layer = layer;
    target.queue = [self.device newCommandQueue];
    [window.contentView.layer addSublayer:layer];
    [self.targets addObject:target];
    return target;
}
- (void)beginForWindows:(NSArray<BpWallpaperWindow *> *)windows {
    if (self.running || windows.count == 0 || self.kind == BP_TRANSITION_NONE || self.durationMs == 0
        || bp_host_prefers_reduced_motion()) return;
    if (!self.device) return;
    if (!self.pso) {
        const char *source =
            "#include <metal_stdlib>\nusing namespace metal;\n"
            "struct U { float progress; uint kind; float width; float height; };\n"
            "vertex float4 tr_vs(uint i[[vertex_id]]){float2 p=float2(float((i<<1u)&2u),float(i&2u));return float4(p*2.0-1.0,0,1);}\n"
            "fragment float4 tr_fs(float4 pos[[position]],constant U &u[[buffer(0)]],texture2d<float> old[[texture(0)]],sampler sm[[sampler(0)]]){\n"
            "float2 uv=float2(pos.x/u.width,pos.y/u.height); float p=clamp(u.progress,0.0,1.0); float d=0.0;\n"
            "if(u.kind==2u){d=1.0-smoothstep(p-0.08,p,uv.x);}\n"
            "else if(u.kind==3u){uint x=uint(pos.x)%8u; uint y=uint(pos.y)%8u; uint b=(x*3u+y*5u+((x^y)*2u))%64u; d=step(float(b)/64.0,p);}\n"
            "else {float n=fract(sin(dot(floor(pos.xy/3.0),float2(12.9898,78.233)))*43758.5453); d=1.0-smoothstep(p-0.18,p+0.05,n+p*0.35);}\n"
            "return float4(old.sample(sm,uv).rgb,d);}\n";
        NSError *error = nil;
        id<MTLLibrary> library = [self.device newLibraryWithSource:[NSString stringWithUTF8String:source] options:bp_mac_mtl_compile_options() error:&error];
        id<MTLFunction> vs = library ? [library newFunctionWithName:@"tr_vs"] : nil;
        id<MTLFunction> fs = library ? [library newFunctionWithName:@"tr_fs"] : nil;
        MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
        desc.vertexFunction = vs; desc.fragmentFunction = fs;
        desc.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
        desc.colorAttachments[0].blendingEnabled = YES;
        desc.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
        desc.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
        if (vs && fs) self.pso = [self.device newRenderPipelineStateWithDescriptor:desc error:&error];
        if (!self.pso) { fprintf(stderr, "bloodpaper: transition pipeline error: %s\n", error.localizedDescription.UTF8String ?: "unknown"); return; }
    }
    NSMutableArray *live = [NSMutableArray arrayWithCapacity:self.targets.count];
    for (BpWallpaperWindow *window in windows) {
        BpTransitionTarget *target = [self targetForWindow:window];
        if (!target) continue;
        [self captureWindow:window into:target];
        [live addObject:target];
    }
    for (BpTransitionTarget *target in self.targets) {
        target.layer.hidden = ![live containsObject:target];
    }
    if (live.count == 0) return;
    self.running = YES;
    self.startNs = 0;
    for (BpTransitionTarget *target in live) target.layer.opacity = 1.0f;
    if (self.flywheelMs > 0) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (uint64_t)self.flywheelMs * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
            if (!self.running) return;
            self.startNs = bp_mac_monotonic_ns();
            if (!self.link) {
                self.link = [NSTimer scheduledTimerWithTimeInterval:1.0/60.0 target:self selector:@selector(step:) userInfo:nil repeats:YES];
            }
        });
    } else {
        self.startNs = bp_mac_monotonic_ns();
        if (!self.link) {
            self.link = [NSTimer scheduledTimerWithTimeInterval:1.0/60.0 target:self selector:@selector(step:) userInfo:nil repeats:YES];
        }
    }
}
- (void)clearCapture:(BpTransitionTarget *)target {
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:1 height:1 mipmapped:NO];
    desc.usage = MTLTextureUsageShaderRead; desc.storageMode = MTLStorageModeShared;
    target.oldTexture = [self.device newTextureWithDescriptor:desc];
    uint32_t black = 0xff000000u;
    if (target.oldTexture) {
        [target.oldTexture replaceRegion:MTLRegionMake2D(0,0,1,1) mipmapLevel:0 withBytes:&black bytesPerRow:4];
        [target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile];
    }
    target.imageSize = CGSizeMake(1,1);
}
- (void)captureWindow:(BpWallpaperWindow *)window into:(BpTransitionTarget *)target {
    if (!window) { [self clearCapture:target]; return; }
    __block CGImageRef image = NULL;
    __block BOOL abandoned = NO;
    __block SCWindow *captureWindow = nil;
    dispatch_group_t group = dispatch_group_create();
    dispatch_group_enter(group);
    [SCShareableContent getShareableContentWithCompletionHandler:^(SCShareableContent *content, NSError *error) {
        if (content && !error) {
            for (SCWindow *candidate in content.windows) {
                if (candidate.windowID == (CGWindowID)window.windowNumber) { captureWindow = candidate; break; }
            }
        }
        if (!captureWindow) fprintf(stderr, "bloodpaper: transition window lookup failed: %s\n", error.localizedDescription.UTF8String ?: "not found");
        dispatch_group_leave(group);
    }];
    if (dispatch_group_wait(group, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC)) != 0 || !captureWindow) {
        abandoned = YES;
        [self clearCapture:target];
        return;
    }
    SCContentFilter *filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:captureWindow];
    SCStreamConfiguration *config = [[SCStreamConfiguration alloc] init];
    config.width = (int)MIN((CGFloat)1920.0, window.frame.size.width);
    config.height = (int)MIN((CGFloat)1080.0, window.frame.size.height);
    config.showsCursor = NO;
    dispatch_group_enter(group);
    [SCScreenshotManager captureImageWithFilter:filter configuration:config completionHandler:^(CGImageRef captured, NSError *error) {
        if (captured && !error && !abandoned) image = CGImageRetain(captured);
        else if (captured && !error) CGImageRelease(captured);
        else fprintf(stderr, "bloodpaper: transition capture unavailable: %s\n", error.localizedDescription.UTF8String ?: "permission denied");
        dispatch_group_leave(group);
    }];
    if (dispatch_group_wait(group, dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC)) != 0) {
        fprintf(stderr, "bloodpaper: transition capture timed out\n");
        abandoned = YES;
        if (image) { CGImageRelease(image); image = NULL; }
        [self clearCapture:target];
        return;
    }
    if (!image) { [self clearCapture:target]; return; }
    size_t width = MIN((size_t)1920u, CGImageGetWidth(image));
    size_t height = MIN((size_t)1080u, CGImageGetHeight(image));
    if (width == 0 || height == 0) { CGImageRelease(image); [self clearCapture:target]; return; }
    if (!target.oldTexture || target.imageSize.width != (CGFloat)width || target.imageSize.height != (CGFloat)height) {
        MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:width height:height mipmapped:NO];
        desc.usage = MTLTextureUsageShaderRead;
        desc.storageMode = MTLStorageModeShared;
        target.oldTexture = [self.device newTextureWithDescriptor:desc];
        target.imageSize = CGSizeMake((CGFloat)width, (CGFloat)height);
    }
    if (target.oldTexture) {
        size_t row = width * 4u;
        uint8_t *pixels = calloc(row * height, 1u);
        CGColorSpaceRef cs = CGColorSpaceCreateDeviceRGB();
        CGContextRef ctx = pixels && cs ? CGBitmapContextCreate(pixels, width, height, 8, row, cs,
            kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little) : NULL;
        if (ctx) {
            CGContextDrawImage(ctx, CGRectMake(0,0,width,height), image);
            CGContextRelease(ctx);
            [target.oldTexture replaceRegion:MTLRegionMake2D(0,0,width,height) mipmapLevel:0 withBytes:pixels bytesPerRow:row];
            [target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile];
        } else { target.oldTexture = nil; }
        if (cs) CGColorSpaceRelease(cs);
        free(pixels);
    }
    CGImageRelease(image);
}
- (void)step:(NSTimer *)timer {
    (void)timer;
    if (!self.running || self.startNs == 0) return;
    uint64_t elapsedNs = bp_mac_monotonic_ns() - self.startNs;
    uint64_t durationNs = (uint64_t)self.durationMs * 1000000ULL;
    float progress = (float)((double)elapsedNs / (double)durationNs);
    for (BpTransitionTarget *target in self.targets) {
        if (target.layer.hidden || !target.window || !target.oldTexture) continue;
        id<CAMetalDrawable> drawable = [target.layer nextDrawable];
        if (!drawable) continue;
        MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
        rpd.colorAttachments[0].texture = drawable.texture;
        rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
        rpd.colorAttachments[0].clearColor = MTLClearColorMake(0,0,0,0);
        rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLCommandBuffer> cmd = [target.queue commandBuffer];
        id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
        BpTransitionUniform uniform = { progress, self.kind, (float)drawable.texture.width, (float)drawable.texture.height };
        [enc setRenderPipelineState:self.pso];
        [enc setFragmentBytes:&uniform length:sizeof(uniform) atIndex:0];
        [enc setFragmentTexture:target.oldTexture atIndex:0];
        [enc setFragmentSamplerState:self.sampler atIndex:0];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [enc endEncoding];
        [cmd presentDrawable:drawable]; [cmd commit];
    }
    if (elapsedNs >= durationNs) [self finish];
}
- (void)finish {
    self.running = NO;
    if (self.link) { [self.link invalidate]; self.link = nil; }
    for (BpTransitionTarget *target in self.targets) {
        target.layer.hidden = YES;
        if (target.oldTexture) [target.oldTexture setPurgeableState:MTLPurgeableStateVolatile];
    }
}
@end

static BpTransitionRunner *g_transition;
static os_unfair_lock g_transition_lock = OS_UNFAIR_LOCK_INIT;
static uint32_t g_policy_kind = BP_TRANSITION_DEW;
static uint32_t g_policy_duration_ms = 350u;
static uint32_t g_policy_flywheel_ms = 200u;

void bp_mac_transition_get_policy(uint32_t *kind, uint32_t *duration_ms, uint32_t *flywheel_ms) {
    if (kind) *kind = g_policy_kind;
    if (duration_ms) *duration_ms = g_policy_duration_ms;
    if (flywheel_ms) *flywheel_ms = g_policy_flywheel_ms;
}

void bp_mac_transition_configure(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms) {
    os_unfair_lock_lock(&g_transition_lock);
    g_policy_kind = kind <= BP_TRANSITION_BAYER ? kind : BP_TRANSITION_NONE;
    g_policy_duration_ms = duration_ms > 350u ? 350u : duration_ms;
    g_policy_flywheel_ms = pause_flywheel_ms > 200u ? 200u : pause_flywheel_ms;
    if (g_transition) {
        g_transition.kind = g_policy_kind;
        g_transition.durationMs = g_policy_duration_ms;
        g_transition.flywheelMs = g_policy_flywheel_ms;
    }
    os_unfair_lock_unlock(&g_transition_lock);
}

void bp_mac_transition_begin(NSArray<BpWallpaperWindow *> *windows) {
    if (![NSThread isMainThread]) { dispatch_sync(dispatch_get_main_queue(), ^{ bp_mac_transition_begin(windows); }); return; }
    os_unfair_lock_lock(&g_transition_lock);
    if (!g_transition) g_transition = [[BpTransitionRunner alloc] init];
    g_transition.kind = g_policy_kind;
    g_transition.durationMs = g_policy_duration_ms;
    g_transition.flywheelMs = g_policy_flywheel_ms;
    [g_transition beginForWindows:windows];
    os_unfair_lock_unlock(&g_transition_lock);
}

void bp_mac_transition_end(void) {
    if (![NSThread isMainThread]) { dispatch_sync(dispatch_get_main_queue(), ^{ bp_mac_transition_end(); }); return; }
    os_unfair_lock_lock(&g_transition_lock);
    [g_transition finish];
    os_unfair_lock_unlock(&g_transition_lock);
}

BpErr bp_host_daemon_set_transition(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms) {
    if (kind > BP_TRANSITION_BAYER) return BP_ERR_INVALID_ARG;
    uint32_t duration = duration_ms > 350u ? 350u : duration_ms;
    uint32_t flywheel = pause_flywheel_ms > 200u ? 200u : pause_flywheel_ms;
    if (bp_host_prefers_reduced_motion()) kind = BP_TRANSITION_NONE;
    bp_mac_transition_configure(kind, duration, flywheel);
    return BP_OK;
}
