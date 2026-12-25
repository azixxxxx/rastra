#include "bp_mac_internal.h"
#import "bp_mac_metal_private.h"

BpErr bp_mac_metal_swap_shader(BpMetalRenderer *renderer, NSString *source) {
    if (!renderer || renderer.targets.count == 0 || source.length == 0) return BP_ERR_INVALID_ARG;
    BpMetalTarget *first = renderer.targets.firstObject;
    BpErr error = BP_OK;
    id<MTLRenderPipelineState> pipeline = bp_mac_compile_pso(first.queue.device, source, MTLPixelFormatBGRA8Unorm, &error);
    if (!pipeline) return error;
    for (BpMetalTarget *target in renderer.targets) target.pipeline = pipeline;
    return BP_OK;
}
