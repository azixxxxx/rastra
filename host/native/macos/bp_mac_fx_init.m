#include "bp_mac_fx_private.h"
#include <string.h>

id<MTLTexture> bp_mac_fx_make_default_depth_tex(id<MTLDevice> dev) {
    if (!dev) return nil;
    MTLTextureDescriptor *dd = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatR8Unorm
        width:1 height:1 mipmapped:NO];
    dd.usage = MTLTextureUsageShaderRead;
    dd.storageMode = MTLStorageModeShared;
    id<MTLTexture> tex = [dev newTextureWithDescriptor:dd];
    if (tex) {
        uint8_t mid = 0x80u;
        [tex replaceRegion:MTLRegionMake2D(0, 0, 1, 1) mipmapLevel:0 withBytes:&mid bytesPerRow:1];
    }
    return tex;
}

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
        _defaultDepthTex = bp_mac_fx_make_default_depth_tex(_device);
        _cache = [NSMutableDictionary dictionary];
        atomic_init(&_active, false);
        _params = (BpFxParams){ .v = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 } };
    }
    return self;
}
@end

BpMacFxState *bp_mac_fx_create(BpErr *out_err) {
    if (out_err) *out_err = BP_OK;
    BpMacFxState *fx = [[BpMacFxState alloc] init];
    if (!fx->_device || !fx->_sampler || !fx->_defaultDepthTex) {
        if (out_err) *out_err = BP_ERR_UNSUPPORTED;
        return nil;
    }
    return fx;
}

void bp_mac_fx_teardown(BpMacFxState *fx) {
    if (!fx) return;
    os_unfair_lock_lock(&fx->_lock);
    [fx->_cache removeAllObjects];
    fx->_source = nil;
    fx->_hash = 0;
    memset(&fx->_params, 0, sizeof(fx->_params));
    const float v[16] = { 0, 64, 0.75f, 4, 0, 0, 0, 0, 0, 0.5f, 0.85f, 1, 1, 1, 1, 0 };
    memcpy(fx->_params.v, v, sizeof(v));
    fx->_hasParams = NO;
    atomic_store_explicit(&fx->_active, false, memory_order_release);
    os_unfair_lock_unlock(&fx->_lock);
}
