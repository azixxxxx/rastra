#include "bp_mac_internal.h"
#import "bp_mac_metal_private.h"

@implementation BpMetalTarget (BpSourceTexture)
- (id<MTLTexture>)acquireSourceForDestination:(id<MTLTexture>)destination {
    if (!destination || !self.queue) return nil;
    NSUInteger w = destination.width, h = destination.height;
    if (w == 0 || h == 0) return nil;
    os_unfair_lock_lock(&_lock);
    id<MTLTexture> sourceTexture = self.sourceTexture;
    BOOL reusable = sourceTexture && sourceTexture.width == w && sourceTexture.height == h
        && [sourceTexture setPurgeableState:MTLPurgeableStateNonVolatile] != MTLPurgeableStateEmpty;
    if (!reusable) {
        MTLTextureDescriptor *td = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:destination.pixelFormat width:w height:h mipmapped:NO];
        td.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        td.storageMode = MTLStorageModePrivate;
        sourceTexture = [self.queue.device newTextureWithDescriptor:td];
        if (sourceTexture) {
            self.sourceTexture = sourceTexture;
            [sourceTexture setPurgeableState:MTLPurgeableStateNonVolatile];
        }
    }
    if (sourceTexture) _sourceUsers += 1;
    os_unfair_lock_unlock(&_lock);
    return sourceTexture;
}
- (void)releaseSourceTexture:(id<MTLTexture>)texture {
    if (!texture) return;
    id<MTLTexture> dead = nil;
    os_unfair_lock_lock(&_lock);
    if (_sourceUsers > 0) _sourceUsers -= 1;
    if (_sourceUsers == 0 && self.sourceTexture == texture) {
        if (_displayPaused || _globalPaused || !bp_mac_fx_is_active(_fxState)) {
            [texture setPurgeableState:MTLPurgeableStateEmpty];
            dead = self.sourceTexture;
            self.sourceTexture = nil;
        } else {
            [texture setPurgeableState:MTLPurgeableStateVolatile];
        }
    }
    os_unfair_lock_unlock(&_lock);
    (void)dead;
}
- (void)trimSourceTextureIfIdle {
    id<MTLTexture> dead = nil;
    os_unfair_lock_lock(&_lock);
    if (_sourceUsers == 0 && self.sourceTexture
        && (_displayPaused || _globalPaused || !bp_mac_fx_is_active(_fxState))) {
        [self.sourceTexture setPurgeableState:MTLPurgeableStateEmpty];
        dead = self.sourceTexture;
        self.sourceTexture = nil;
    }
    os_unfair_lock_unlock(&_lock);
    (void)dead;
}
@end
