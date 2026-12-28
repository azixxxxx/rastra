#ifndef RASTRA_MAC_MEDIA_FX_PRIVATE_H
#define RASTRA_MAC_MEDIA_FX_PRIVATE_H

#include "bp_mac_internal.h"
#include <CoreVideo/CoreVideo.h>

@interface BpMediaFxTarget : BpMediaTarget
@property (nonatomic, strong) id videoOutput;
@property (nonatomic, strong) id item;
@property (nonatomic, strong) id<MTLCommandQueue> queue;
@property (nonatomic, strong) id<MTLTexture> imageTexture;
@property (nonatomic, strong) id<MTLTexture> scaledTex;
@property (nonatomic, strong) id<MTLRenderPipelineState> scalePso;
@property (nonatomic, strong) id<MTLSamplerState> scaleSamp;
@property (nonatomic, strong) BpMacFxState *fxState;
@property (nonatomic, assign) CVMetalTextureCacheRef textureCache;
@property (nonatomic, assign) CGImageRef image;
@property (nonatomic, assign) CGSize imageSize;
@property (nonatomic, assign) CFTimeInterval startTime;
@property (nonatomic, assign) int32_t scaleMode;
@property (nonatomic, assign) BOOL videoMode;
@property (nonatomic, assign) BOOL scaleFailed;
@end

id<MTLTexture> bp_mac_scale_video_tex(BpMediaFxTarget *t, id<MTLCommandBuffer> cmd,
    id<MTLTexture> src, id<MTLTexture> dst);

#endif
