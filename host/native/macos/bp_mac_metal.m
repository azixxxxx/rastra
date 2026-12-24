#include "bp_mac_internal.h"
#define BP_MAX_SHADER_PARAMS 4096u
#include <math.h>
#include <os/lock.h>
#include <stdatomic.h>
#include <string.h>
#include <unistd.h>
@interface BpMetalTarget : NSObject <CAMetalDisplayLinkDelegate> {
@public
    os_unfair_lock _lock;
    uint8_t _params[BP_MAX_SHADER_PARAMS];
    size_t _paramsLen;
    float _dpr;
    BOOL _displayPaused, _globalPaused;
    uint64_t _startTimeNs;
    _Atomic uint64_t _frameCount;
    _Atomic uint32_t _lastGpuUs;
}
@property (nonatomic, copy) NSString *displayId;
@property (nonatomic, weak) BpWallpaperWindow *window;
@property (nonatomic, strong) CAMetalLayer *layer;
@property (nonatomic, strong) id<MTLRenderPipelineState> pipeline;
@property (nonatomic, strong) id<MTLTexture> sourceTexture;
@property (nonatomic, strong) BpMacFxState *fxState;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) CAMetalDisplayLink *displayLink API_AVAILABLE(macos(14.0));@end
@implementation BpMetalTarget
- (instancetype)init {
    if ((self = [super init])) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _paramsLen = 16;
        memset(_params, 0, sizeof(_params));
        _dpr = 1.0f;
        _startTimeNs = bp_mac_monotonic_ns();
        atomic_init(&_frameCount, 0);
        atomic_init(&_lastGpuUs, 0);
    }
    return self;
}
- (void)syncLinkPauseLocked {
    BOOL paused = _displayPaused || _globalPaused;
    if (@available(macOS 15.0, *)) {
        if (self.displayLink) self.displayLink.paused = paused;
    }
}
- (void)metalDisplayLink:(CAMetalDisplayLink *)link needsUpdate:(CAMetalDisplayLinkUpdate *)update API_AVAILABLE(macos(14.0)) {
    @autoreleasepool {
        uint8_t localParams[BP_MAX_SHADER_PARAMS];
        size_t localLen = 16;
        float dpr = 1.0f;
        uint64_t startNs = 0;
        os_unfair_lock_lock(&_lock);
        BOOL paused = _displayPaused || _globalPaused;
        if (!paused) {
            localLen = _paramsLen > 0 ? _paramsLen : 16;
            memcpy(localParams, _params, localLen);
            dpr = _dpr;
            startNs = _startTimeNs;
        }
        os_unfair_lock_unlock(&_lock);
        if (paused) return;
        id<CAMetalDrawable> drawable = update.drawable;
        if (!drawable || !drawable.texture) return;
        float elapsed = (float)((double)(bp_mac_monotonic_ns() - startNs) / 1e9);
        BpShaderFrame fr = { (float)drawable.texture.width, (float)drawable.texture.height, elapsed, dpr, 0.5f, 0.5f, 0.0f, 0.0f };
        id<MTLCommandBuffer> cmd = [self.queue commandBuffer];
        if (!cmd) return;
        BOOL fxActive = bp_mac_fx_is_active(self.fxState);
        id<MTLTexture> destination = drawable.texture;
        if (fxActive) {
            NSUInteger w = destination.width, h = destination.height;
            if (!self.sourceTexture || self.sourceTexture.width != w || self.sourceTexture.height != h) {
                MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:destination.pixelFormat width:w height:h mipmapped:NO];
                td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
                td.storageMode = MTLStorageModePrivate;
                self.sourceTexture = [self.queue.device newTextureWithDescriptor:td];
            }
            destination = self.sourceTexture;
        }
        MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
        rpd.colorAttachments[0].texture = destination;
        rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
        rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
        [enc setRenderPipelineState:self.pipeline];
        [enc setVertexBytes:&fr length:sizeof(fr) atIndex:0];
        [enc setFragmentBytes:&fr length:sizeof(fr) atIndex:0];
        [enc setFragmentBytes:localParams length:localLen atIndex:1];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [enc endEncoding];
        if (fxActive) bp_mac_fx_encode(self.fxState, cmd, self.sourceTexture, drawable.texture, elapsed, dpr, 0.5f, 0.5f);
        __weak BpMetalTarget *weakSelf = self;
        [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) {
            BpMetalTarget *strong = weakSelf;
            if (!strong) return;
            atomic_fetch_add_explicit(&strong->_frameCount, 1, memory_order_relaxed);
            if (cb.GPUEndTime > cb.GPUStartTime) {
                atomic_store_explicit(&strong->_lastGpuUs, (uint32_t)((cb.GPUEndTime - cb.GPUStartTime) * 1e6), memory_order_relaxed);
            }
        }];
        [cmd presentDrawable:drawable];
        [cmd commit];
    }
}
@end
@interface BpMetalRenderer : NSObject {
@public
    os_unfair_lock _rlLock;
    CFRunLoopRef _renderRunLoop;
    _Atomic BOOL _stopRequested;
}
@property (nonatomic, strong) NSMutableArray<BpMetalTarget *> *targets;
@property (nonatomic, strong) NSThread *renderThread;
@property (nonatomic, assign) int32_t fpsLimit;
@property (nonatomic, assign) float renderScale;
@property (nonatomic, strong) dispatch_semaphore_t readySem;
@end
@implementation BpMetalRenderer
- (instancetype)init {
    if ((self = [super init])) {
        _rlLock = OS_UNFAIR_LOCK_INIT;
        _renderRunLoop = NULL; atomic_init(&_stopRequested, NO);    }
    return self;
}
- (void)renderThreadEntry:(id)unused {
    @autoreleasepool {
        NSRunLoop *rl = [NSRunLoop currentRunLoop];
        CFRunLoopRef cfRl = [rl getCFRunLoop];
        CFRetain(cfRl);
        os_unfair_lock_lock(&_rlLock);
        _renderRunLoop = cfRl;
        os_unfair_lock_unlock(&_rlLock);
        NSPort *keepAlive = [NSPort port];
        [rl addPort:keepAlive forMode:NSRunLoopCommonModes];
        if (@available(macOS 15.0, *)) {
            os_unfair_lock_lock(&_rlLock);
            int32_t fpsLimit = self.fpsLimit;
            os_unfair_lock_unlock(&_rlLock);
            float fps = (fpsLimit >= 15 && fpsLimit <= 120) ? (float)fpsLimit : 60.0f;
            float minFps = fps < 15.0f ? fps : 15.0f;
            CAFrameRateRange range = CAFrameRateRangeMake(minFps, fps, fps);
            for (BpMetalTarget *t in self.targets) {
                CAMetalDisplayLink *link = [[CAMetalDisplayLink alloc] initWithMetalLayer:t.layer];
                link.delegate = t;
                link.preferredFrameLatency = 1.0f;
                link.preferredFrameRateRange = range;
                os_unfair_lock_lock(&t->_lock);
                t.displayLink = link;
                link.paused = t->_displayPaused || t->_globalPaused;
                os_unfair_lock_unlock(&t->_lock);
                [link addToRunLoop:rl forMode:NSRunLoopCommonModes];
            }
        }
        dispatch_semaphore_signal(self.readySem);
        if (!atomic_load(&_stopRequested)) CFRunLoopRun();
        if (@available(macOS 15.0, *)) {
            for (BpMetalTarget *t in self.targets) {
                os_unfair_lock_lock(&t->_lock);
                CAMetalDisplayLink *link = t.displayLink;
                t.displayLink = nil;
                os_unfair_lock_unlock(&t->_lock);
                [link invalidate];
            }
        }
        [rl removePort:keepAlive forMode:NSRunLoopCommonModes];
        os_unfair_lock_lock(&_rlLock);
        CFRunLoopRef toRelease = _renderRunLoop;
        _renderRunLoop = NULL;
        os_unfair_lock_unlock(&_rlLock);
        if (toRelease) CFRelease(toRelease);
    }
}
@end
static float bp_clamp_render_scale(float s) {
    if (!isfinite(s) || s <= 0.0f) return 1.0f;
    return s < 0.5f ? 0.5f : (s > 1.0f ? 1.0f : s);
}
static void bp_configure_metal_layer_size(BpMetalTarget *t, float render_scale) {
    BpWallpaperWindow *win = t.window;
    if (!win || !t.layer) return;
    CGFloat backing = win.screen ? win.screen.backingScaleFactor : 1.0;
    if (backing < 1.0) backing = 1.0;
    NSRect bounds = win.contentView.bounds;
    t.layer.frame = bounds;
    t.layer.contentsScale = backing;
    t.layer.drawableSize = CGSizeMake(fmax(1.0, round(bounds.size.width * backing * (CGFloat)render_scale)), fmax(1.0, round(bounds.size.height * backing * (CGFloat)render_scale)));
    os_unfair_lock_lock(&t->_lock);
    t->_dpr = (float)(backing * (CGFloat)render_scale);
    os_unfair_lock_unlock(&t->_lock);
}
BpMetalRenderer *bp_mac_metal_attach(
    NSArray<BpWallpaperWindow *> *windows, NSString *msl_src, NSData *params,
    int32_t fps_limit, float render_scale, BpErr *out_err
) {
    if (out_err) *out_err = BP_OK;
    if (windows.count == 0 || msl_src.length == 0) {
        if (out_err) *out_err = BP_ERR_INVALID_ARG;
        return nil;
    }
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    if (!device) {
        if (out_err) *out_err = BP_ERR_UNSUPPORTED;
        return nil;
    }
    BpErr cerr = BP_OK;
    id<MTLRenderPipelineState> pso = bp_mac_compile_pso(device, msl_src, MTLPixelFormatBGRA8Unorm, &cerr);
    if (!pso) {
        if (out_err) *out_err = cerr;
        return nil;
    }
    float rscale = bp_clamp_render_scale(render_scale);
    BpMetalRenderer *renderer = [[BpMetalRenderer alloc] init];
    renderer.targets = [NSMutableArray arrayWithCapacity:windows.count];
    renderer.fpsLimit = (fps_limit >= 15 && fps_limit <= 120) ? fps_limit : 60;
    renderer.renderScale = rscale;
    renderer.readySem = dispatch_semaphore_create(0);    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (BpWallpaperWindow *win in windows) {
        CAMetalLayer *ml = [CAMetalLayer layer];
        ml.device = device;
        ml.pixelFormat = MTLPixelFormatBGRA8Unorm;
        ml.framebufferOnly = YES;
        ml.maximumDrawableCount = 2;
        ml.displaySyncEnabled = YES;
        ml.allowsNextDrawableTimeout = YES;
        ml.autoresizingMask = kCALayerWidthSizable | kCALayerHeightSizable;
        BpMetalTarget *t = [[BpMetalTarget alloc] init];
        t.displayId = win.bpDisplayId ?: @"cg-0";
        t.window = win;
        t.layer = ml;
        t.pipeline = pso;
        t.queue = [device newCommandQueue];
        if (params && params.length > 0) {
            size_t n = params.length > BP_MAX_SHADER_PARAMS ? BP_MAX_SHADER_PARAMS : params.length;
            memcpy(t->_params, params.bytes, n);
            t->_paramsLen = n;
        }
        bp_configure_metal_layer_size(t, rscale);
        [win.contentView.layer addSublayer:ml];
        [renderer.targets addObject:t];
    }
    [CATransaction commit];
    [CATransaction flush];
    NSThread *thr = [[NSThread alloc] initWithTarget:renderer selector:@selector(renderThreadEntry:) object:nil];
    thr.name = @"dev.bloodpaper.metal-render";
    thr.qualityOfService = NSQualityOfServiceUserInteractive;
    renderer.renderThread = thr;
    [thr start];
    dispatch_semaphore_wait(renderer.readySem, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC));
    return renderer;
}
void bp_mac_metal_update_params(BpMetalRenderer *renderer, NSData *params) {
    if (!renderer || !params || params.length == 0) return;
    size_t n = params.length > BP_MAX_SHADER_PARAMS ? BP_MAX_SHADER_PARAMS : params.length;
    for (BpMetalTarget *t in renderer.targets) {
        os_unfair_lock_lock(&t->_lock);
        memcpy(t->_params, params.bytes, n);
        t->_paramsLen = n;
        os_unfair_lock_unlock(&t->_lock);
    }
}
BpErr bp_mac_metal_set_fx(BpMetalRenderer *renderer, NSString *source, NSData *params) {
    if (!renderer) return BP_ERR_INVALID_ARG;
    BpErr createErr = BP_OK;
    BpMacFxState *fx = renderer.targets.firstObject.fxState ?: bp_mac_fx_create(&createErr);
    if (!fx) return createErr;
    BpErr err = bp_mac_fx_set_source(fx, source);
    if (err != BP_OK) return err;
    if (params) { err = bp_mac_fx_set_params(fx, params); if (err != BP_OK) return err; }
    for (BpMetalTarget *t in renderer.targets) t.fxState = fx;
    return BP_OK;
}
BpErr bp_mac_metal_update_fx_params(BpMetalRenderer *renderer, NSData *params) {
    if (!renderer || !params || params.length != 64) return BP_ERR_INVALID_ARG;
    BpMacFxState *fx = renderer.targets.firstObject.fxState;
    return fx ? bp_mac_fx_set_params(fx, params) : BP_ERR_INVALID_ARG;
}
void bp_mac_metal_set_fps(BpMetalRenderer *renderer, int32_t fps_limit) {
    if (!renderer) return;
    int32_t clamped = (fps_limit >= 15 && fps_limit <= 120) ? fps_limit : 60;
    os_unfair_lock_lock(&renderer->_rlLock);
    renderer.fpsLimit = clamped;
    os_unfair_lock_unlock(&renderer->_rlLock);
    if (@available(macOS 15.0, *)) {
        CAFrameRateRange range = CAFrameRateRangeMake(15.0f, (float)clamped, (float)clamped);
        for (BpMetalTarget *t in renderer.targets) {
            os_unfair_lock_lock(&t->_lock);
            t.displayLink.preferredFrameRateRange = range;
            os_unfair_lock_unlock(&t->_lock);
        }
    }
}
void bp_mac_metal_set_display_paused(BpMetalRenderer *renderer, NSString *display_id, bool paused) {
    if (!renderer || !display_id) return;
    for (BpMetalTarget *t in renderer.targets) {
        if ([t.displayId isEqualToString:display_id]) {
            os_unfair_lock_lock(&t->_lock);
            t->_displayPaused = paused ? YES : NO;
            [t syncLinkPauseLocked];
            os_unfair_lock_unlock(&t->_lock);
        }
    }
}
void bp_mac_metal_set_global_paused(BpMetalRenderer *renderer, bool paused) {
    if (!renderer) return;
    for (BpMetalTarget *t in renderer.targets) {
        os_unfair_lock_lock(&t->_lock);
        t->_globalPaused = paused ? YES : NO;
        [t syncLinkPauseLocked];
        os_unfair_lock_unlock(&t->_lock);
    }
}
void bp_mac_metal_resize(BpMetalRenderer *renderer, float render_scale) {
    if (!renderer) return;
    float rscale = bp_clamp_render_scale(render_scale);
    renderer.renderScale = rscale;
    for (BpMetalTarget *t in renderer.targets) bp_configure_metal_layer_size(t, rscale);
}
void bp_mac_metal_metrics(BpMetalRenderer *renderer, uint64_t *out_frames, uint32_t *out_gpu_us) {
    uint64_t frames = 0;
    uint32_t gpu_us = 0;
    if (renderer) {
        for (BpMetalTarget *t in renderer.targets) {
            frames += atomic_load_explicit(&t->_frameCount, memory_order_relaxed);
            uint32_t u = atomic_load_explicit(&t->_lastGpuUs, memory_order_relaxed);
            if (u > gpu_us) gpu_us = u;
        }
    }
    if (out_frames) *out_frames = frames;
    if (out_gpu_us) *out_gpu_us = gpu_us;
}
void bp_mac_metal_teardown(BpMetalRenderer *renderer) {
    if (!renderer) return;
    atomic_store(&renderer->_stopRequested, YES);
    os_unfair_lock_lock(&renderer->_rlLock);
    CFRunLoopRef rl = renderer->_renderRunLoop;
    if (rl) CFRetain(rl);
    os_unfair_lock_unlock(&renderer->_rlLock);
    if (rl) {
        CFRunLoopPerformBlock(rl, kCFRunLoopCommonModes, ^{ CFRunLoopStop(rl); });
        CFRunLoopWakeUp(rl);
        CFRelease(rl);
    }
    NSThread *thr = renderer.renderThread;
    for (int i = 0; thr && !thr.isFinished && i < 400; i++) usleep(5000);
    for (BpMetalTarget *t in renderer.targets) { [t.layer removeFromSuperlayer]; t.layer = nil; }
    [renderer.targets removeAllObjects];
    renderer.renderThread = nil;
}
