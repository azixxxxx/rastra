#include "bp_mac_internal.h"
#include <string.h>

// ABI-internal hook for Rust's validated BC1/BC2/BC3 block stream. The Rust
// parser remains responsible for container validation and provenance checks.
id<MTLTexture> bp_mac_texture_from_compressed(
    id<MTLDevice> device, const uint8_t *blocks, size_t length,
    uint32_t width, uint32_t height, uint32_t block_format
) {
    if (!device || !blocks || width == 0 || height == 0 || (width & 3u) || (height & 3u)
        || width > 16384u || height > 16384u || ![device supportsBCTextureCompression]) return nil;
    MTLPixelFormat format;
    uint32_t blockBytes;
    switch (block_format) {
        case 1: format = MTLPixelFormatBC1_RGBA; blockBytes = 8u; break;
        case 2: format = MTLPixelFormatBC2_RGBA; blockBytes = 16u; break;
        case 3: format = MTLPixelFormatBC3_RGBA; blockBytes = 16u; break;
        default: return nil;
    }
    uint64_t rows = ((uint64_t)height + 3u) / 4u;
    size_t rowBytes = (((size_t)width + 3u) / 4u) * blockBytes;
    if (rowBytes > (256u * 1024u * 1024u) / rows || length < rowBytes * rows) return nil;
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format
        width:width height:height mipmapped:NO];
    desc.usage = MTLTextureUsageShaderRead;
    desc.storageMode = MTLStorageModeShared;
    id<MTLTexture> texture = [device newTextureWithDescriptor:desc];
    if (!texture) return nil;
    [texture replaceRegion:MTLRegionMake2D(0,0,width,height) mipmapLevel:0 withBytes:blocks bytesPerRow:rowBytes];
    return texture;
}
