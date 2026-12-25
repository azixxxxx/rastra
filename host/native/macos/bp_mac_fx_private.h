#ifndef BLOODPAPER_MAC_FX_PRIVATE_H
#define BLOODPAPER_MAC_FX_PRIVATE_H
#include "bp_mac_internal.h"
#include <os/lock.h>

typedef struct BpFxParams { float v[16]; } BpFxParams;
_Static_assert(sizeof(BpFxParams) == 64, "FxParams must be 64 bytes");

@interface BpMacFxState : NSObject {
@public
    os_unfair_lock _lock;
    id<MTLDevice> _device;
    id<MTLSamplerState> _sampler;
    NSMutableDictionary<NSString *, id<MTLRenderPipelineState>> *_cache;
    NSString *_source;
    uint64_t _hash;
    BpFxParams _params;
    BOOL _hasParams;
    BOOL _active;
}
@end
#endif
