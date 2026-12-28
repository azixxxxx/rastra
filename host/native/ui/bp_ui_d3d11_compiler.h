#ifndef RASTRA_UI_D3D11_COMPILER_H
#define RASTRA_UI_D3D11_COMPILER_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <windows.h>
#include <d3d11.h>

#define BP_UI_WM_DXBC_WAKE (WM_APP + 7u)

typedef enum BpUiDxbcStatus {
    BP_UI_DXBC_PENDING = 0,
    BP_UI_DXBC_READY   = 1,
    BP_UI_DXBC_FAILED  = 2
} BpUiDxbcStatus;

typedef struct BpUiDxbcPool BpUiDxbcPool;

HRESULT bp_ui_d3d_compile_owned(
    const char *src,
    size_t len,
    const char *source_name,
    const char *entry,
    const char *profile,
    uint8_t **out_bytes,
    size_t *out_len
);
HRESULT bp_ui_d3d_create_ui_shaders(
    ID3D11Device *dev,
    ID3D11VertexShader **out_ui_vs,
    ID3D11VertexShader **out_blur_vs,
    ID3D11PixelShader **out_ui_ps,
    ID3D11PixelShader **out_blur_ps
);
void bp_ui_d3d_compiler_trim(bool force);
bool bp_ui_win_dll_ready(const wchar_t *name);
uint64_t bp_ui_dxbc_hash(
    const char *src,
    size_t len,
    const char *vs_entry,
    const char *ps_entry,
    const char *vs_profile,
    const char *ps_profile
);

BpUiDxbcPool *bp_ui_dxbc_pool_create(void);
void bp_ui_dxbc_pool_set_wake_hwnd(BpUiDxbcPool *pool, HWND hwnd);
void bp_ui_dxbc_pool_invalidate(BpUiDxbcPool *pool);
void bp_ui_dxbc_pool_destroy(BpUiDxbcPool *pool);
BpUiDxbcStatus bp_ui_dxbc_pool_poll_or_start(
    BpUiDxbcPool *pool,
    bool is_fx,
    uint64_t hash,
    const char *src,
    size_t len,
    const char *vs_entry,
    const char *ps_entry,
    uint8_t **out_vs,
    size_t *out_vs_len,
    uint8_t **out_ps,
    size_t *out_ps_len
);

#endif
