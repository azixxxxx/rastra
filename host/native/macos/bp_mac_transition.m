#include "bp_mac_internal.h"
#include "bp_mac_util.h"
#include <math.h>
#include <stdio.h>
#include <stdlib.h>

#define BP_TRANSITION_MAX_TARGETS 8u

typedef struct BpTransitionUniform { float progress; uint32_t kind; float width; float height; } BpTransitionUniform;

@interface BpTransitionTarget : NSObject {
@public
    os_unfair_lock _textureLock;
}
@property (nonatomic, weak) BpWallpaperWindow *window;
@property (nonatomic, strong) CAMetalLayer *layer;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) id<MTLTexture> oldTexture;
@property (nonatomic, assign) NSUInteger width;
@property (nonatomic, assign) NSUInteger height;
@property (nonatomic, assign) uint32_t textureUsers;
@property (nonatomic, assign) BOOL displayed;
@property (nonatomic, assign) BOOL active;
- (void)makeTextureVolatileIfIdle;
- (void)releaseTextureUser;
@end
@implementation BpTransitionTarget
- (instancetype)init { if ((self = [super init])) _textureLock = OS_UNFAIR_LOCK_INIT; return self; }
- (void)makeTextureVolatileIfIdle {
    os_unfair_lock_lock(&_textureLock);
    if (_textureUsers == 0 && !_active && _oldTexture) { [_oldTexture setPurgeableState:MTLPurgeableStateVolatile]; _oldTexture = nil; }
    os_unfair_lock_unlock(&_textureLock);
}
- (void)releaseTextureUser {
    os_unfair_lock_lock(&_textureLock);
    if (_textureUsers > 0) _textureUsers -= 1;
    if (_textureUsers == 0 && !_active && _oldTexture) { [_oldTexture setPurgeableState:MTLPurgeableStateVolatile]; _oldTexture = nil; }
    os_unfair_lock_unlock(&_textureLock);
}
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
@property (nonatomic, assign) uint64_t generation;
@property (nonatomic, assign) BOOL running;
- (void)beginWithState:(BpDaemonState *)state windows:(NSArray<BpWallpaperWindow *> *)windows;
- (void)raiseWindows:(NSArray<BpWallpaperWindow *> *)windows;
- (void)finish;
- (BOOL)renderTarget:(BpTransitionTarget *)target progress:(float)progress wait:(BOOL)wait retry:(BOOL *)out_retry;
- (void)step:(NSTimer *)timer;
@end

@implementation BpTransitionRunner
- (instancetype)init {
    if ((self = [super init])) {
        _targets = [NSMutableArray arrayWithCapacity:BP_TRANSITION_MAX_TARGETS];
        _device = MTLCreateSystemDefaultDevice();
        MTLSamplerDescriptor *sampler = [[MTLSamplerDescriptor alloc] init];
        sampler.minFilter = MTLSamplerMinMagFilterLinear; sampler.magFilter = MTLSamplerMinMagFilterLinear;
        sampler.sAddressMode = MTLSamplerAddressModeClampToEdge; sampler.tAddressMode = MTLSamplerAddressModeClampToEdge;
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
    layer.device = self.device; layer.pixelFormat = MTLPixelFormatBGRA8Unorm; layer.framebufferOnly = YES; layer.opaque = NO;
    layer.maximumDrawableCount = 2; layer.zPosition = 1000.0; layer.hidden = YES;
    layer.frame = window.contentView.bounds; layer.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
    layer.contentsScale = window.screen ? window.screen.backingScaleFactor : 1.0;
    layer.drawableSize = CGSizeMake(fmax(1.0, round(layer.frame.size.width * layer.contentsScale)),
        fmax(1.0, round(layer.frame.size.height * layer.contentsScale)));
    target.layer = layer; target.queue = [self.device newCommandQueue];
    [window.contentView.layer addSublayer:layer];
    [self.targets addObject:target];
    return target;
}
- (BOOL)preparePipeline {
    if (self.pso) return YES;
    const char *source =
        "#include <metal_stdlib>\nusing namespace metal;\n"
        "struct U { float progress; uint kind; float width; float height; };\n"
        "vertex float4 tr_vs(uint i[[vertex_id]]){float2 p=float2(float((i<<1u)&2u),float(i&2u));return float4(p*2.0-1.0,0,1);}\n"
        "constant uint BP_BAYER8[64] = {\n"
        "  0,48,12,60,3,51,15,63,32,16,44,28,35,19,47,31,8,56,4,52,11,59,7,55,40,24,36,20,43,27,39,23,\n"
        "  2,50,14,62,1,49,13,61,34,18,46,30,33,17,45,29,10,58,6,54,9,57,5,53,42,26,38,22,41,25,37,21};\n"
        "fragment float4 tr_fs(float4 pos[[position]],constant U &u[[buffer(0)]],texture2d<float> old[[texture(0)]],sampler sm[[sampler(0)]]){\n"
        "float2 uv=float2(pos.x/u.width,pos.y/u.height); float p=clamp(u.progress,0.0,1.0); float d=0.0;\n"
        "if(p>=1.0){return float4(0.0);} if(p<=0.0){return float4(old.sample(sm,uv).rgb,1.0);}\n"
        "if(u.kind==2u){d=step(p,uv.x);}\n"
        "else if(u.kind==3u){uint x=uint(pos.x)%8u; uint y=uint(pos.y)%8u; d=step(p,(float(BP_BAYER8[y*8u+x])+0.5)/64.0);}\n"
        "else {float n=fract(sin(dot(floor(pos.xy/3.0),float2(12.9898,78.233)))*43758.5453); d=step(p,n);}\n"
        "return float4(old.sample(sm,uv).rgb,d);}\n";
    NSError *error = nil;
    id<MTLLibrary> library = [self.device newLibraryWithSource:[NSString stringWithUTF8String:source] options:bp_mac_mtl_compile_options() error:&error];
    id<MTLFunction> vs = library ? [library newFunctionWithName:@"tr_vs"] : nil;
    id<MTLFunction> fs = library ? [library newFunctionWithName:@"tr_fs"] : nil;
    MTLRenderPipelineDescriptor *desc = [[MTLRenderPipelineDescriptor alloc] init];
    desc.vertexFunction = vs; desc.fragmentFunction = fs; desc.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
    desc.colorAttachments[0].blendingEnabled = YES;
    desc.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorSourceAlpha;
    desc.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    if (vs && fs) self.pso = [self.device newRenderPipelineStateWithDescriptor:desc error:&error];
    if (!self.pso) fprintf(stderr, "rastra: transition pipeline error: %s\n", error.localizedDescription.UTF8String ?: "unknown");
    return self.pso != nil;
}
- (BOOL)captureMetal:(BpDaemonState *)state window:(BpWallpaperWindow *)window target:(BpTransitionTarget *)target {
    if (!state.metalRenderer) return NO;
    NSUInteger width = target.width, height = target.height;
    if (!target.oldTexture || target.oldTexture.width != width || target.oldTexture.height != height
        || [target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile] == MTLPurgeableStateEmpty) {
        MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:width height:height mipmapped:NO];
        desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead; desc.storageMode = MTLStorageModeShared;
        target.oldTexture = [self.device newTextureWithDescriptor:desc];
        if (!target.oldTexture || [target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile] == MTLPurgeableStateEmpty) return NO;
    }
    return bp_mac_metal_snapshot(state.metalRenderer, window.bpDisplayId, target.oldTexture) == BP_OK;
}
- (BOOL)captureImage:(BpDaemonState *)state window:(BpWallpaperWindow *)window target:(BpTransitionTarget *)target {
    if (!state.mediaRenderer || state.mediaRenderer.kind != BP_MODE_IMAGE || bp_mac_fx_is_active(state.fxState)) {
        return NO;
    }
    for (BpMediaTarget *media in state.mediaRenderer.targets) {
        if (![media.displayId isEqualToString:window.bpDisplayId] || !media.imageLayer.contents) continue;
        CGImageRef image = (__bridge CGImageRef)media.imageLayer.contents;
        NSUInteger width = target.width, height = target.height;
        CGFloat iw = (CGFloat)CGImageGetWidth(image), ih = (CGFloat)CGImageGetHeight(image);
        if (iw <= 0 || ih <= 0) return NO;
        CGFloat sx = (CGFloat)width / iw, sy = (CGFloat)height / ih;
        BOOL stretch = [media.imageLayer.contentsGravity isEqualToString:kCAGravityResize];
        BOOL fit = [media.imageLayer.contentsGravity isEqualToString:kCAGravityResizeAspect];
        CGFloat scale = fit ? fmin(sx, sy) : fmax(sx, sy);
        CGRect draw = stretch ? CGRectMake(0, 0, width, height)
            : CGRectMake(((CGFloat)width - iw * scale) * 0.5, ((CGFloat)height - ih * scale) * 0.5, iw * scale, ih * scale);
        if (!target.oldTexture || target.oldTexture.width != width || target.oldTexture.height != height
            || [target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile] == MTLPurgeableStateEmpty) {
            MTLTextureDescriptor *desc = [MTLTextureDescriptor
                texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm
                width:width height:height mipmapped:NO];
            desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            desc.storageMode = MTLStorageModeShared;
            target.oldTexture = [self.device newTextureWithDescriptor:desc];
            if (!target.oldTexture) return NO;
        }
        uint32_t siw = 0, sih = 0;
        uint8_t *srcRgba = bp_mac_cgimage_to_rgba_bytes(image, &siw, &sih);
        if (!srcRgba || !siw || !sih) { bp_mac_vm_free(srcRgba, (size_t)siw * sih * 4u); return NO; }
        size_t row = width * 4u, pbytes = row * height;
        uint8_t *pixels = bp_mac_vm_alloc(pbytes);
        if (!pixels) { bp_mac_vm_free(srcRgba, (size_t)siw * sih * 4u); return NO; }
        bp_mac_blit_rgba_to_bgra_rect(srcRgba, siw, sih, pixels, width, height, draw);
        bp_mac_vm_free(srcRgba, (size_t)siw * sih * 4u);
        [target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile];
        [target.oldTexture replaceRegion:MTLRegionMake2D(0,0,width,height) mipmapLevel:0 withBytes:pixels bytesPerRow:row];
        bp_mac_vm_free(pixels, pbytes);
        return YES;
    }
    return NO;
}
- (void)beginWithState:(BpDaemonState *)state windows:(NSArray<BpWallpaperWindow *> *)windows {
    if (self.running || windows.count == 0 || self.kind == BP_TRANSITION_NONE || self.durationMs == 0
        || bp_host_prefers_reduced_motion() || ![self preparePipeline]) return;
    NSMutableArray *live = [NSMutableArray arrayWithCapacity:windows.count];
    NSMutableArray *closed = [NSMutableArray array];
    for (BpTransitionTarget *target in self.targets) if (!target.window || ![windows containsObject:target.window]) [closed addObject:target];
    [self.targets removeObjectsInArray:closed];
    for (BpTransitionTarget *target in closed) [target.layer removeFromSuperlayer];
    for (BpWallpaperWindow *window in windows) {
        BpTransitionTarget *target = [self targetForWindow:window];
        if (!target) continue;
        os_unfair_lock_lock(&target->_textureLock);
        BOOL busy = target.textureUsers != 0;
        os_unfair_lock_unlock(&target->_textureLock);
        if (busy) continue;
        CGFloat scale = window.screen ? window.screen.backingScaleFactor : 1.0;
        CGFloat pw = fmax(1.0, window.frame.size.width * scale);
        CGFloat ph = fmax(1.0, window.frame.size.height * scale);
        CGFloat clampScale = fmin(1.0, fmin(1920.0 / pw, 1080.0 / ph));
        target.width = (NSUInteger)fmin(1920.0, fmax(1.0, round(pw * clampScale)));
        target.height = (NSUInteger)fmin(1080.0, fmax(1.0, round(ph * clampScale)));
        target.layer.contentsScale = scale;
        target.layer.frame = window.contentView.bounds;
        target.layer.drawableSize = CGSizeMake(target.width, target.height);
        target.layer.hidden = YES; target.displayed = NO;
        os_unfair_lock_lock(&target->_textureLock); target.active = YES; os_unfair_lock_unlock(&target->_textureLock);
        BOOL captured = [self captureMetal:state window:window target:target] || [self captureImage:state window:window target:target];
        if (!captured) {
            os_unfair_lock_lock(&target->_textureLock); target.active = NO; os_unfair_lock_unlock(&target->_textureLock);
            target.oldTexture = nil; target.layer.hidden = YES; continue;
        }
        [live addObject:target];
    }
    if (!live.count) return;
    self.running = YES; self.startNs = 0; self.generation += 1;
    for (BpTransitionTarget *target in [live copy]) {
        if (![self renderTarget:target progress:0.0f wait:YES retry:NULL]) {
            os_unfair_lock_lock(&target->_textureLock); target.active = NO; os_unfair_lock_unlock(&target->_textureLock);
            target.layer.hidden = YES;
            [target makeTextureVolatileIfIdle];
            [live removeObject:target];
        }
    }
    if (!live.count) { [self finish]; return; }
    uint64_t generation = self.generation;
    void (^armTimer)(void) = ^{
        self.startNs = bp_mac_monotonic_ns();
        if (!self.link) {
            NSTimer *tm = [NSTimer timerWithTimeInterval:1.0 / 60.0 target:self selector:@selector(step:) userInfo:nil repeats:YES];
            [[NSRunLoop mainRunLoop] addTimer:tm forMode:NSRunLoopCommonModes];
            self.link = tm;
        }
    };
    if (self.flywheelMs) {
        dispatch_time_t when = dispatch_time(DISPATCH_TIME_NOW, (uint64_t)self.flywheelMs * NSEC_PER_MSEC);
        dispatch_after(when, dispatch_get_main_queue(), ^{
            if (self.running && self.generation == generation) armTimer();
        });
    } else {
        armTimer();
    }
}
- (void)raiseWindows:(NSArray<BpWallpaperWindow *> *)windows {
    for (BpTransitionTarget *target in self.targets) if ([windows containsObject:target.window]) target.layer.zPosition = 1000.0;
}
- (BOOL)renderTarget:(BpTransitionTarget *)target progress:(float)progress wait:(BOOL)wait retry:(BOOL *)out_retry {
    if (out_retry) *out_retry = NO;
    if (!target.active || !target.window || !target.oldTexture) return NO;
    os_unfair_lock_lock(&target->_textureLock);
    if ([target.oldTexture setPurgeableState:MTLPurgeableStateNonVolatile] == MTLPurgeableStateEmpty) {
        os_unfair_lock_unlock(&target->_textureLock);
        return NO;
    }
    target.textureUsers += 1;
    os_unfair_lock_unlock(&target->_textureLock);
    id<CAMetalDrawable> drawable = [target.layer nextDrawable];
    id<MTLCommandBuffer> cmd = drawable ? [target.queue commandBuffer] : nil;
    if (!drawable || !cmd) { if (out_retry) *out_retry = YES; [target releaseTextureUser]; return NO; }
    MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
    rpd.colorAttachments[0].texture = drawable.texture;
    rpd.colorAttachments[0].loadAction = MTLLoadActionClear;
    rpd.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0);
    rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
    if (!enc) { [target releaseTextureUser]; return NO; }
    BpTransitionUniform uniform = { progress, self.kind, (float)drawable.texture.width, (float)drawable.texture.height };
    [enc setRenderPipelineState:self.pso];
    [enc setFragmentBytes:&uniform length:sizeof(uniform) atIndex:0];
    [enc setFragmentTexture:target.oldTexture atIndex:0];
    [enc setFragmentSamplerState:self.sampler atIndex:0];
    [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
    [enc endEncoding];
    [cmd addCompletedHandler:^(__unused id<MTLCommandBuffer> cb) { [target releaseTextureUser]; }];
    [cmd presentDrawable:drawable];
    [cmd commit];
    if (wait) { [cmd waitUntilCompleted]; if (cmd.status != MTLCommandBufferStatusCompleted) return NO; }
    if (!target.displayed) { target.displayed = YES; target.layer.hidden = NO; }
    return YES;
}
- (void)step:(NSTimer *)timer {
    (void)timer;
    if (!self.running || !self.startNs) return;
    uint64_t elapsed = bp_mac_monotonic_ns() - self.startNs;
    uint64_t duration = (uint64_t)self.durationMs * 1000000ULL;
    float progress = (float)((double)elapsed / (double)duration);
    BOOL anyActive = NO;
    for (BpTransitionTarget *target in self.targets) {
        if (!target.active) continue;
        BOOL retry = NO;
        if (![self renderTarget:target progress:progress wait:NO retry:&retry]) {
            if (retry) { anyActive = YES; continue; }
            os_unfair_lock_lock(&target->_textureLock); target.active = NO; os_unfair_lock_unlock(&target->_textureLock);
            target.layer.hidden = YES;
            [target makeTextureVolatileIfIdle];
            continue;
        }
        anyActive = YES;
    }
    if (!anyActive || elapsed >= duration) [self finish];
}
- (void)finish {
    self.generation += 1; self.running = NO;
    if (self.link) { [self.link invalidate]; self.link = nil; }
    for (BpTransitionTarget *target in self.targets) {
        os_unfair_lock_lock(&target->_textureLock); target.active = NO; os_unfair_lock_unlock(&target->_textureLock);
        target.layer.hidden = YES; target.layer.drawableSize = CGSizeMake(1.0, 1.0);
        [target makeTextureVolatileIfIdle];
    }
    bp_mac_purge_volatile_memory();
}
@end

static BpTransitionRunner *g_transition;
static os_unfair_lock g_policy_lock = OS_UNFAIR_LOCK_INIT;
static uint32_t g_policy_kind = BP_TRANSITION_DEW;
static uint32_t g_policy_duration_ms = 350u;
static uint32_t g_policy_flywheel_ms = 200u;

void bp_mac_transition_get_policy(uint32_t *kind, uint32_t *duration_ms, uint32_t *flywheel_ms) {
    os_unfair_lock_lock(&g_policy_lock);
    if (kind) *kind = g_policy_kind;
    if (duration_ms) *duration_ms = g_policy_duration_ms;
    if (flywheel_ms) *flywheel_ms = g_policy_flywheel_ms;
    os_unfair_lock_unlock(&g_policy_lock);
}
void bp_mac_transition_configure(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms) {
    uint32_t newKind = kind <= BP_TRANSITION_BAYER ? kind : BP_TRANSITION_NONE;
    uint32_t newDuration = duration_ms > 350u ? 350u : duration_ms;
    uint32_t newFlywheel = pause_flywheel_ms > 200u ? 200u : pause_flywheel_ms;
    os_unfair_lock_lock(&g_policy_lock);
    g_policy_kind = newKind;
    g_policy_duration_ms = newDuration;
    g_policy_flywheel_ms = newFlywheel;
    os_unfair_lock_unlock(&g_policy_lock);
    if (newKind == BP_TRANSITION_NONE || newDuration == 0 || bp_host_prefers_reduced_motion()) {
        if ([NSThread isMainThread]) { if (g_transition) [g_transition finish]; }
        else dispatch_async(dispatch_get_main_queue(), ^{ if (g_transition) [g_transition finish]; });
    }
}
void bp_mac_transition_begin(BpDaemonState *state, NSArray<BpWallpaperWindow *> *windows) {
    if (![NSThread isMainThread]) return;
    if (!g_transition) g_transition = [[BpTransitionRunner alloc] init];
    uint32_t kind = 0, duration = 0, flywheel = 0;
    bp_mac_transition_get_policy(&kind, &duration, &flywheel);
    if (g_transition.running) [g_transition finish];
    if (kind == BP_TRANSITION_NONE || duration == 0 || bp_host_prefers_reduced_motion()) {
        [g_transition finish];
        return;
    }
    g_transition.kind = kind; g_transition.durationMs = duration; g_transition.flywheelMs = flywheel;
    [g_transition beginWithState:state windows:windows];
}
void bp_mac_transition_raise(NSArray<BpWallpaperWindow *> *windows) { if (g_transition) [g_transition raiseWindows:windows]; }
void bp_mac_transition_end(void) { if ([NSThread isMainThread] && g_transition) [g_transition finish]; }
BpErr bp_host_daemon_set_transition(uint32_t kind, uint32_t duration_ms, uint32_t pause_flywheel_ms) {
    if (kind > BP_TRANSITION_BAYER) return BP_ERR_INVALID_ARG;
    bp_mac_transition_configure(kind, duration_ms > 350u ? 350u : duration_ms, pause_flywheel_ms > 200u ? 200u : pause_flywheel_ms);
    return BP_OK;
}
