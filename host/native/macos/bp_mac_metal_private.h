#ifndef RASTRA_MAC_METAL_PRIVATE_H
#define RASTRA_MAC_METAL_PRIVATE_H
#include "bp_mac_internal.h"
#include <os/lock.h>
#include <stdatomic.h>

@interface BpMetalTarget : NSObject <CAMetalDisplayLinkDelegate> {
@public
    os_unfair_lock _lock;
    uint8_t _params[4096];
    size_t _paramsLen;
    float _dpr;
    BOOL _displayPaused, _globalPaused;
    uint64_t _startTimeNs;
    BpMacFxState *_fxState;
    _Atomic uint64_t _frameCount;
    _Atomic uint32_t _lastGpuUs;
    uint32_t _sourceUsers;
}
@property (nonatomic, copy) NSString *displayId;
@property (nonatomic, weak) BpWallpaperWindow *window;
@property (nonatomic, strong) CAMetalLayer *layer;
@property (nonatomic, strong) id<MTLRenderPipelineState> pipeline;
@property (nonatomic, strong) id<MTLTexture> sourceTexture;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) CAMetalDisplayLink *displayLink API_AVAILABLE(macos(14.0));
@end

@interface BpMetalTarget (BpSourceTexture)
- (id<MTLTexture>)acquireSourceForDestination:(id<MTLTexture>)destination;
- (void)releaseSourceTexture:(id<MTLTexture>)texture;
- (void)trimSourceTextureIfIdle;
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
#endif
