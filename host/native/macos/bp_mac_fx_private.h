#ifndef RASTRA_MAC_FX_PRIVATE_H
#define RASTRA_MAC_FX_PRIVATE_H
#include "bp_mac_internal.h"
#include <os/lock.h>
#include <stdatomic.h>

typedef struct BpFxParams { float v[64]; } BpFxParams;
_Static_assert(sizeof(BpFxParams) == 256, "FxParams v2 must be 256 bytes");

@interface BpMacFxState : NSObject {
@public
    os_unfair_lock _lock;
    id<MTLDevice> _device;
    id<MTLSamplerState> _sampler;
    id<MTLTexture> _defaultDepthTex;
    NSMutableDictionary<NSString *, id<MTLRenderPipelineState>> *_cache;
    NSString *_source;
    uint64_t _hash;
    BpFxParams _params;
    BOOL _hasParams;
    _Atomic bool _active;
}
@end
id<MTLTexture> bp_mac_fx_make_default_depth_tex(id<MTLDevice> dev);
#endif
