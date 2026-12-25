#include "bp_mac_fx_private.h"

@implementation BpMacFxState
- (instancetype)init {
    if ((self = [super init])) {
        _lock = OS_UNFAIR_LOCK_INIT;
        _device = MTLCreateSystemDefaultDevice();
        MTLSamplerDescriptor *sd = [[MTLSamplerDescriptor alloc] init];
        sd.minFilter = MTLSamplerMinMagFilterLinear;
        sd.magFilter = MTLSamplerMinMagFilterLinear;
        sd.sAddressMode = MTLSamplerAddressModeClampToEdge;
        sd.tAddressMode = MTLSamplerAddressModeClampToEdge;
        _sampler = [_device newSamplerStateWithDescriptor:sd];
        _cache = [NSMutableDictionary dictionary];
        _params = (BpFxParams){ .v = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 } };
    }
    return self;
}
@end
