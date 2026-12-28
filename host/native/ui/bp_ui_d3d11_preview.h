#ifndef RASTRA_UI_D3D11_PREVIEW_H
#define RASTRA_UI_D3D11_PREVIEW_H

#include "bp_ui.h"

void *bp_ui_d3d11_preview_create(void);
void bp_ui_d3d11_preview_destroy(void *state);
void bp_ui_d3d11_preview_clear(void *state);
ID3D11ShaderResourceView *bp_ui_d3d11_preview_srv(void *state);
uint64_t bp_ui_d3d11_preview_bytes(void *state);
bool bp_ui_d3d11_preview_pending(const void *state);
void bp_ui_d3d11_preview_set_wake_hwnd(void *state, HWND hwnd);

#endif
