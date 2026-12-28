#import <Metal/Metal.h>
#include <stdbool.h>
#include "bp_ui.h"

void *bp_ui_metal_preview_create(void);
void bp_ui_metal_preview_destroy(void *state);
void bp_ui_metal_preview_clear(void *state);
BpUiErr bp_ui_metal_preview_render(void *state, id<MTLDevice> device, id<MTLCommandQueue> queue,
    const char *source, size_t source_len, const uint8_t *params, size_t params_len,
    uint32_t width, uint32_t height, float time_sec, bool sync_mode, float *out_luma);
BpUiErr bp_ui_metal_preview_render_ex(void *state, id<MTLDevice> device, id<MTLCommandQueue> queue,
    const char *shader_src, size_t shader_len, const uint8_t *params, size_t params_len,
    id<MTLTexture> source_tex, const char *fx_src, size_t fx_len,
    const uint8_t *fx_params, size_t fx_params_len,
    uint32_t width, uint32_t height, float time_sec, float dpr, bool sync_mode, float *out_luma);
BpUiErr bp_ui_metal_preview_upload_depth_r8(void *state, id<MTLDevice> device,
    const uint8_t *r8, uint32_t width, uint32_t height);
id<MTLTexture> bp_ui_metal_preview_texture(void *state);
uint64_t bp_ui_metal_preview_bytes(void *state);
bool bp_ui_metal_preview_pending(const void *state);
