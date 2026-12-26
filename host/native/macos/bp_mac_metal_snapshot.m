#include "bp_mac_internal.h"
#import "bp_mac_metal_private.h"

BpErr bp_mac_metal_snapshot(BpMetalRenderer *renderer, NSString *display_id, id<MTLTexture> destination) {
    if (!renderer || !display_id || !destination) return BP_ERR_INVALID_ARG;
    if ((destination.usage & MTLTextureUsageRenderTarget) == 0) return BP_ERR_INVALID_ARG;
    for (BpMetalTarget *target in renderer.targets) {
        if (![target.displayId isEqualToString:display_id]) continue;
        if (!target.queue || destination.device != target.queue.device) return BP_ERR_DEVICE_LOST;
        os_unfair_lock_lock(&target->_lock);
        id<MTLRenderPipelineState> pipeline = target.pipeline;
        NSData *params = [NSData dataWithBytes:target->_params length:target->_paramsLen];
        BpMacFxState *fx = target->_fxState;
        uint64_t startNs = target->_startTimeNs;
        float dpr = target->_dpr;
        os_unfair_lock_unlock(&target->_lock);
        if (!pipeline || !target.queue) return BP_ERR_DEVICE_LOST;
        if ([destination setPurgeableState:MTLPurgeableStateNonVolatile] == MTLPurgeableStateEmpty) return BP_ERR_DEVICE_LOST;
        BOOL fxActive = bp_mac_fx_is_active(fx);
        id<MTLTexture> intermediate = nil;
        id<MTLTexture> renderTarget = destination;
        if (fxActive) {
            MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:destination.pixelFormat
                width:destination.width height:destination.height mipmapped:NO];
            desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            desc.storageMode = MTLStorageModePrivate;
            intermediate = [target.queue.device newTextureWithDescriptor:desc];
            if (!intermediate) return BP_ERR_DEVICE_LOST;
            renderTarget = intermediate;
        }
        id<MTLCommandBuffer> command = [target.queue commandBuffer];
        if (!command) return BP_ERR_DEVICE_LOST;
        MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
        pass.colorAttachments[0].texture = renderTarget;
        pass.colorAttachments[0].loadAction = MTLLoadActionClear;
        pass.colorAttachments[0].clearColor = MTLClearColorMake(0,0,0,1);
        pass.colorAttachments[0].storeAction = MTLStoreActionStore;
        id<MTLRenderCommandEncoder> encoder = [command renderCommandEncoderWithDescriptor:pass];
        float elapsed = (float)((double)(bp_mac_monotonic_ns() - startNs) / 1e9);
        BpShaderFrame frame = { (float)destination.width, (float)destination.height, elapsed, dpr, 0.5f, 0.5f, 0.0f, 0.0f };
        [encoder setRenderPipelineState:pipeline];
        [encoder setVertexBytes:&frame length:sizeof(frame) atIndex:0];
        [encoder setFragmentBytes:&frame length:sizeof(frame) atIndex:0];
        [encoder setFragmentBytes:params.bytes length:params.length atIndex:1];
        [encoder drawPrimitives:MTLPrimitiveTypeTriangle vertexStart:0 vertexCount:3];
        [encoder endEncoding];
        if (fxActive) bp_mac_fx_encode(fx, command, intermediate, destination, elapsed, dpr, 0.5f, 0.5f);
        [command commit];
        [command waitUntilCompleted];
        return command.status == MTLCommandBufferStatusCompleted ? BP_OK : BP_ERR_DEVICE_LOST;
    }
    return BP_ERR_NOT_FOUND;
}
