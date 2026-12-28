#include "bp_mac_internal.h"
#import "bp_mac_metal_private.h"
#define BP_MAX_SHADER_PARAMS 4096u
#include <math.h>
#include <os/lock.h>
#include <pthread.h>
#include <stdio.h>
#include <stdatomic.h>
#include <string.h>
#include <unistd.h>
@implementation BpMetalTarget
- (instancetype)init {
    if ((self = [super init])) {
        _lock = OS_UNFAIR_LOCK_INIT; _paramsLen = 16; memset(_params, 0, sizeof(_params));
        _dpr = 1.0f; _startTimeNs = bp_mac_monotonic_ns();
        atomic_init(&_frameCount, 0); atomic_init(&_lastGpuUs, 0); _sourceUsers = 0;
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
        BpMacFxState *localFx = nil;
        id<MTLRenderPipelineState> localPipeline = nil;
        os_unfair_lock_lock(&_lock);
        BOOL paused = _displayPaused || _globalPaused;
        if (!paused) {
            localLen = _paramsLen > 0 ? _paramsLen : 16;
            memcpy(localParams, _params, localLen);
            dpr = _dpr;
            startNs = _startTimeNs;
            localFx = _fxState;
            localPipeline = _pipeline;
        }
        os_unfair_lock_unlock(&_lock);
        if (paused) return;
        id<CAMetalDrawable> drawable = update.drawable;
        if (!drawable || !drawable.texture) return;
        float elapsed = (float)((double)(bp_mac_monotonic_ns() - startNs) / 1e9);
        BpShaderFrame fr = { (float)drawable.texture.width, (float)drawable.texture.height, elapsed, dpr, 0.5f, 0.5f, 0.0f, 0.0f };
        id<MTLCommandBuffer> cmd = [self.queue commandBuffer];
        if (!cmd) return;
        BOOL fxActive = bp_mac_fx_is_active(localFx);
        id<MTLTexture> destination = drawable.texture;
        id<MTLTexture> sourceTexture = nil;
        if (fxActive) {
            sourceTexture = [self acquireSourceForDestination:drawable.texture];
            if (sourceTexture) destination = sourceTexture;
            else fxActive = NO;
        } else {
            [self trimSourceTextureIfIdle];
        }
        MTLRenderPassDescriptor *rpd = [MTLRenderPassDescriptor renderPassDescriptor];
        rpd.colorAttachments[0].texture = destination;
        rpd.colorAttachments[0].loadAction = MTLLoadActionDontCare;
        rpd.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:rpd];
        [enc setRenderPipelineState:localPipeline];
        [enc setVertexBytes:&fr length:sizeof(fr) atIndex:0];
        [enc setFragmentBytes:&fr length:sizeof(fr) atIndex:0];
        [enc setFragmentBytes:localParams length:localLen atIndex:1];
        [enc drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [enc endEncoding];
        if (fxActive) bp_mac_fx_encode(localFx, cmd, sourceTexture, drawable.texture, elapsed, dpr, 0.5f, 0.5f);
        __weak BpMetalTarget *weakSelf = self;
        [cmd addCompletedHandler:^(id<MTLCommandBuffer> cb) {
            BpMetalTarget *strong = weakSelf;
            if (!strong) return;
            atomic_fetch_add_explicit(&strong->_frameCount, 1, memory_order_relaxed);
            if (cb.GPUEndTime > cb.GPUStartTime) {
                atomic_store_explicit(&strong->_lastGpuUs, (uint32_t)((cb.GPUEndTime - cb.GPUStartTime) * 1e6), memory_order_relaxed);
            }
            [strong releaseSourceTexture:sourceTexture];
        }];
        [cmd presentDrawable:drawable];
        [cmd commit];
    }
}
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
        int qosResult = pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0);
        if (qosResult != 0) fprintf(stderr, "rastra: render thread QoS setup failed: %d\n", qosResult);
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
    CGFloat dw = fmax(1.0, round(bounds.size.width * backing * (CGFloat)render_scale));
    CGFloat dh = fmax(1.0, round(bounds.size.height * backing * (CGFloat)render_scale));
    t.layer.drawableSize = CGSizeMake(dw, dh);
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
        if (!t.queue) {
            for (BpMetalTarget *prev in renderer.targets) [prev.layer removeFromSuperlayer];
            [CATransaction commit]; [CATransaction flush];
            if (out_err) *out_err = BP_ERR_DEVICE_LOST;
            return nil;
        }
        if (params && params.length > 0) {
            size_t n = params.length > BP_MAX_SHADER_PARAMS ? BP_MAX_SHADER_PARAMS : params.length;
            memcpy(t->_params, params.bytes, n);
            if (n < 16u) memset(t->_params + n, 0, 16u - n);
            t->_paramsLen = n < 16u ? 16u : n;
        }
        bp_configure_metal_layer_size(t, rscale);
        [win.contentView.layer addSublayer:ml];
        [renderer.targets addObject:t];
    }
    [CATransaction commit];
    [CATransaction flush];
    NSThread *thr = [[NSThread alloc] initWithTarget:renderer selector:@selector(renderThreadEntry:) object:nil];
    thr.name = @"dev.rastra.metal-render";
    thr.qualityOfService = NSQualityOfServiceUtility;
    renderer.renderThread = thr;
    [thr start];
    if (dispatch_semaphore_wait(renderer.readySem, dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_SEC)) != 0) {
        bp_mac_metal_teardown(renderer);
        if (out_err) *out_err = BP_ERR_DEVICE_LOST;
        return nil;
    }
    return renderer;
}
void bp_mac_metal_update_params(BpMetalRenderer *renderer, NSData *params) {
    if (!renderer || !params || params.length == 0) return;
    size_t n = params.length > BP_MAX_SHADER_PARAMS ? BP_MAX_SHADER_PARAMS : params.length;
    for (BpMetalTarget *t in renderer.targets) {
        os_unfair_lock_lock(&t->_lock);
        memcpy(t->_params, params.bytes, n);
        if (n < 16u) memset(t->_params + n, 0, 16u - n);
        t->_paramsLen = n < 16u ? 16u : n;
        os_unfair_lock_unlock(&t->_lock);
    }
}
void bp_mac_metal_set_fx_state(BpMetalRenderer *renderer, BpMacFxState *fx) {
    if (!renderer) return;
    bool active = bp_mac_fx_is_active(fx);
    for (BpMetalTarget *t in renderer.targets) {
        os_unfair_lock_lock(&t->_lock);
        t->_fxState = fx;
        os_unfair_lock_unlock(&t->_lock);
        if (!active) [t trimSourceTextureIfIdle];
    }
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
            if (paused) [t trimSourceTextureIfIdle];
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
        if (paused) [t trimSourceTextureIfIdle];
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
    if (thr && !thr.isFinished) {
        for (BpMetalTarget *t in renderer.targets) [t.layer removeFromSuperlayer];
        fprintf(stderr, "rastra: Metal render thread did not stop; layers detached, objects retained for safety\n");
        return;
    }
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    for (BpMetalTarget *t in renderer.targets) {
        [t.layer removeFromSuperlayer];
        t.layer = nil;
        os_unfair_lock_lock(&t->_lock);
        if (t->_sourceUsers == 0 && t.sourceTexture) [t.sourceTexture setPurgeableState:MTLPurgeableStateEmpty];
        t.sourceTexture = nil; t.pipeline = nil; t->_fxState = nil;
        os_unfair_lock_unlock(&t->_lock);
        t.queue = nil;
    }
    [CATransaction commit];
    [CATransaction flush];
    [renderer.targets removeAllObjects];
    renderer.renderThread = nil;
}
