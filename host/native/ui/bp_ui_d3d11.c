#define _WIN32_WINNT 0x0A00u
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <windowsx.h>
#include <d3d11.h>
#include <dxgi1_3.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "bp_ui.h"
#include "bp_ui_assets.h"
#include "bp_ui_d3d11_compiler.h"
#include "bp_ui_d3d11_preview.h"
#include "bp_ui_dwrite_c.h"
BpUiErr bp_hr(HRESULT hr) {
    if (SUCCEEDED(hr)) return BP_UI_OK; if (hr == E_OUTOFMEMORY) return BP_UI_ERR_OOM; if (hr == E_INVALIDARG) return BP_UI_ERR_INVALID_ARG;
    return BP_UI_ERR_DEVICE;
}
HRESULT bp_rt(BpUiPresenter *p, UINT w, UINT h, DXGI_FORMAT fmt, UINT bind,
                     ID3D11Texture2D **tex, ID3D11RenderTargetView **rtv, ID3D11ShaderResourceView **srv) {
    if (!p || !p->dev) return E_POINTER;
    D3D11_TEXTURE2D_DESC d = {w, h, 1, 1, fmt, {1, 0}, D3D11_USAGE_DEFAULT, bind, 0, 0}; HRESULT hr = ID3D11Device_CreateTexture2D(p->dev, &d, NULL, tex);
    if (SUCCEEDED(hr) && (bind & D3D11_BIND_RENDER_TARGET)) hr = ID3D11Device_CreateRenderTargetView(p->dev, (ID3D11Resource *)*tex, NULL, rtv);
    if (SUCCEEDED(hr) && (bind & D3D11_BIND_SHADER_RESOURCE)) hr = ID3D11Device_CreateShaderResourceView(p->dev, (ID3D11Resource *)*tex, NULL, srv);
    return hr;
}
void bp_account(BpUiPresenter *p) {
    UINT bw = p->width / 4u > 16u ? p->width / 4u : 16u; UINT bh = p->height / 4u > 16u ? p->height / 4u : 16u;
    p->bytes = (uint64_t)p->width * p->height * 4u + (uint64_t)bw * bh * 8u + p->atlas_dim * p->atlas_dim + 4096u + sizeof(p->glyphs);
    if (p->swap && p->back) p->bytes += (uint64_t)p->width * p->height * 8u; for (uint32_t i = 1; i <= BP_UI_MAX_IMAGES; ++i)
        p->bytes += (uint64_t)p->images[i].w * p->images[i].h * 4u;
    p->bytes += bp_ui_d3d11_preview_bytes(p->preview);
}
BpUiErr bp_ensure(BpUiPresenter *p, UINT w, UINT h) {
    if (!w || !h || w > 16384u || h > 16384u || (uint64_t)w * h > 67108864u) return BP_UI_ERR_INVALID_ARG;
    if (!p->dev || !p->ctx) return BP_UI_ERR_DEVICE; if (p->target && p->width == w && p->height == h) return BP_UI_OK;
    ID3D11Texture2D *t = NULL, *a = NULL, *b = NULL; ID3D11RenderTargetView *tr = NULL, *ar = NULL, *br = NULL;
    ID3D11ShaderResourceView *ts = NULL, *as = NULL, *bs = NULL;
    UINT bw = w / 4u > 16u ? w / 4u : 16u, bh = h / 4u > 16u ? h / 4u : 16u;
    UINT bind = D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE;
    HRESULT hr = bp_rt(p, w, h, DXGI_FORMAT_B8G8R8A8_UNORM, bind, &t, &tr, &ts);
    if (SUCCEEDED(hr)) hr = bp_rt(p, bw, bh, DXGI_FORMAT_B8G8R8A8_UNORM, bind, &a, &ar, &as);
    if (SUCCEEDED(hr)) hr = bp_rt(p, bw, bh, DXGI_FORMAT_B8G8R8A8_UNORM, bind, &b, &br, &bs);
    if (FAILED(hr)) {
        REL(t); REL(a); REL(b); REL(tr); REL(ar); REL(br); REL(ts); REL(as); REL(bs);
        return bp_ui_win_check_device_lost(p, hr) ? BP_UI_OK : bp_hr(hr);
    }
    REL(p->target); REL(p->target_rt); REL(p->target_srv); REL(p->ba); REL(p->ba_rt); REL(p->ba_srv); REL(p->bb); REL(p->bb_rt); REL(p->bb_srv);
    p->target = t; p->target_rt = tr; p->target_srv = ts; p->ba = a; p->ba_rt = ar; p->ba_srv = as; p->bb = b; p->bb_rt = br; p->bb_srv = bs;
    p->width = w; p->height = h; float clear[4] = {0, 0, 0, 1}; ID3D11DeviceContext_ClearRenderTargetView(p->ctx, p->ba_rt, clear);
    ID3D11DeviceContext_ClearRenderTargetView(p->ctx, p->bb_rt, clear); bp_account(p); return BP_UI_OK;
}
BpUiErr bp_ui_win_reset_atlas(BpUiPresenter *p, UINT dim) {
    if (dim != BP_UI_ATLAS_DIM && dim != BP_UI_ATLAS_DIM_HIDPI) return BP_UI_ERR_INVALID_ARG;
    if (!p->dev || !p->ctx) return BP_UI_ERR_DEVICE; if (p->atlas && p->atlas_dim == dim) return BP_UI_OK;
    ID3D11Texture2D *tex = NULL; ID3D11RenderTargetView *rtv = NULL; ID3D11ShaderResourceView *srv = NULL;
    HRESULT hr = bp_rt(p, dim, dim, DXGI_FORMAT_R8_UNORM, D3D11_BIND_RENDER_TARGET | D3D11_BIND_SHADER_RESOURCE, &tex, &rtv, &srv);
    if (FAILED(hr)) { REL(tex); REL(rtv); REL(srv); return bp_ui_win_check_device_lost(p, hr) ? BP_UI_OK : bp_hr(hr); }
    ID3D11ShaderResourceView *null = NULL; ID3D11DeviceContext_PSSetShaderResources(p->ctx, 3, 1, &null); float zero[4] = {0, 0, 0, 0};
    ID3D11DeviceContext_ClearRenderTargetView(p->ctx, rtv, zero); REL(p->atlas); REL(p->atlas_rt); REL(p->atlas_srv);
    p->atlas = tex; p->atlas_rt = rtv; p->atlas_srv = srv; p->atlas_dim = dim; memset(p->glyphs, 0, sizeof(p->glyphs));
    p->atlas_x = p->atlas_y = p->atlas_row = 0; bp_account(p); return BP_UI_OK;
}
BpUiErr bp_ui_win_set_scale(BpUiPresenter *p, float scale) {
    if (!(scale > 0.0f)) return BP_UI_ERR_INVALID_ARG; UINT dim = scale >= 1.5f ? BP_UI_ATLAS_DIM_HIDPI : BP_UI_ATLAS_DIM; p->scale = scale;
    return bp_ui_win_reset_atlas(p, dim);
}
static void bp_atlas_clear(BpUiPresenter *p) {
    memset(p->glyphs, 0, sizeof(p->glyphs)); p->atlas_x = p->atlas_y = p->atlas_row = 0;
    float z[4] = {0, 0, 0, 0}; ID3D11ShaderResourceView *null = NULL;
    ID3D11DeviceContext_PSSetShaderResources(p->ctx, 3, 1, &null);
    ID3D11DeviceContext_ClearRenderTargetView(p->ctx, p->atlas_rt, z);
    ID3D11DeviceContext_PSSetShaderResources(p->ctx, 3, 1, &p->atlas_srv);
}
static BpGlyph *bp_glyph(BpUiPresenter *p, uint32_t cp, uint16_t fid, int px) {
    if (px < 1) px = 1; if (px > 254) px = 254;
    uint32_t h = bp_ui_hash32(cp ^ (fid * 2654435761u) ^ ((uint32_t)px * 2246822519u)) & (BP_UI_GLYPH_SLOTS - 1u);
    for (uint32_t attempt = 0; attempt < 2; ++attempt) {
        bool overflow = false;
        for (uint32_t n = 0; n < BP_UI_GLYPH_SLOTS; ++n) {
            BpGlyph *g = &p->glyphs[(h + n) & (BP_UI_GLYPH_SLOTS - 1u)];
            if (g->used && g->fid == fid && g->px == (uint16_t)px && g->cp == cp) return g; if (!g->used) {
                BpDwGlyph r; if (!bp_dw_rasterize(p->dw, fid, cp, px, &r, p->glyph_scratch)) return NULL;
                if ((UINT)r.w > p->atlas_dim || (UINT)r.h > p->atlas_dim) return NULL;
                if (p->atlas_x + (UINT)r.w > p->atlas_dim) { p->atlas_x = 0; p->atlas_y += p->atlas_row + 1u; p->atlas_row = 0; }
                if (p->atlas_y + (UINT)r.h > p->atlas_dim) { bp_atlas_clear(p); overflow = true; break; }
                r.x = (int)p->atlas_x; r.y = (int)p->atlas_y; if (r.w && r.h) {
                    D3D11_BOX box = {(UINT)r.x, (UINT)r.y, 0, (UINT)(r.x + r.w), (UINT)(r.y + r.h), 1};
                    ID3D11DeviceContext_UpdateSubresource(p->ctx, (ID3D11Resource *)p->atlas, 0, &box,
                        p->glyph_scratch, (UINT)r.w, (UINT)r.w * (UINT)r.h);
                }
                *g = (BpGlyph){cp, fid, (uint16_t)px, r.x, r.y, r.w, r.h, r.ax, r.ay, r.advance, true};
                p->atlas_x += (UINT)r.w + 1u; p->atlas_row = (UINT)(r.h > (int)p->atlas_row ? r.h : (int)p->atlas_row); return g;
            }
        }
        if (!overflow && attempt == 0) bp_atlas_clear(p);
    }
    fprintf(stderr, "rastra UI: glyph atlas exhausted\n"); return NULL;
}
static BpUiErr bp_cb(BpUiPresenter *p, ID3D11Buffer *cb, const void *data, SIZE_T bytes) {
    D3D11_MAPPED_SUBRESOURCE m; HRESULT hr = ID3D11DeviceContext_Map(p->ctx, (ID3D11Resource *)cb, 0, D3D11_MAP_WRITE_DISCARD, 0, &m);
    if (FAILED(hr)) return bp_hr(hr); memcpy(m.pData, data, bytes); ID3D11DeviceContext_Unmap(p->ctx, (ID3D11Resource *)cb, 0); return BP_UI_OK;
}
static BpUiErr bp_draw(BpUiPresenter *p, const BpDraw *d) {
    BpUiErr e = bp_cb(p, p->draw_cb, d, sizeof(*d)); if (e == BP_UI_OK) ID3D11DeviceContext_Draw(p->ctx, 6, 0); return e;
}
static void bp_bind_ui(BpUiPresenter *p, float scale, const D3D11_RECT *clip) {
    float frame[4] = {(float)p->width, (float)p->height, scale, 0}; D3D11_VIEWPORT vp = {0, 0, (float)p->width, (float)p->height, 0, 1};
    ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &p->target_rt, NULL);
    ID3D11DeviceContext_RSSetViewports(p->ctx, 1, &vp); ID3D11DeviceContext_RSSetState(p->ctx, p->raster);
    ID3D11DeviceContext_RSSetScissorRects(p->ctx, 1, clip); ID3D11DeviceContext_IASetPrimitiveTopology(p->ctx, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_VSSetShader(p->ctx, p->ui_vs, NULL, 0); ID3D11DeviceContext_PSSetShader(p->ctx, p->ui_ps, NULL, 0);
    ID3D11DeviceContext_VSSetConstantBuffers(p->ctx, 0, 1, &p->frame_cb); ID3D11DeviceContext_PSSetConstantBuffers(p->ctx, 0, 1, &p->frame_cb);
    ID3D11DeviceContext_VSSetConstantBuffers(p->ctx, 1, 1, &p->draw_cb); ID3D11DeviceContext_PSSetConstantBuffers(p->ctx, 1, 1, &p->draw_cb);
    ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &p->bb_srv); ID3D11DeviceContext_PSSetShaderResources(p->ctx, 1, 1, &p->noise_srv);
    ID3D11DeviceContext_PSSetShaderResources(p->ctx, 3, 1, &p->atlas_srv);
    ID3D11DeviceContext_PSSetSamplers(p->ctx, 0, 1, &p->lin); ID3D11DeviceContext_PSSetSamplers(p->ctx, 1, 1, &p->nearest);
    ID3D11DeviceContext_OMSetBlendState(p->ctx, p->blend, NULL, 0xFFFFFFFFu); BpUiErr e = bp_cb(p, p->frame_cb, frame, sizeof(frame));
    if (e) fprintf(stderr, "rastra UI: frame constant upload failed\n");
}
static BpUiErr bp_blur(BpUiPresenter *p) {
    ID3D11ShaderResourceView *null = NULL, *null4[4] = {0}; ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 4, null4);
    ID3D11DeviceContext_VSSetShader(p->ctx, p->blur_vs, NULL, 0); ID3D11DeviceContext_PSSetShader(p->ctx, p->blur_ps, NULL, 0);
    ID3D11DeviceContext_OMSetBlendState(p->ctx, NULL, NULL, 0xFFFFFFFFu);
    D3D11_RECT full = {0, 0, (LONG)p->width, (LONG)p->height}; ID3D11DeviceContext_RSSetScissorRects(p->ctx, 1, &full);
    UINT bw = p->width / 4u > 16u ? p->width / 4u : 16u, bh = p->height / 4u > 16u ? p->height / 4u : 16u;
    ID3D11RenderTargetView *rts[6] = {p->ba_rt, p->bb_rt, p->ba_rt, p->bb_rt, p->ba_rt, p->bb_rt};
    ID3D11ShaderResourceView *srcs[6] = {p->target_srv, p->ba_srv, p->bb_srv, p->ba_srv, p->bb_srv, p->ba_srv};
    float dx = 1.0f / (float)bw, dy = 1.0f / (float)bh;
    for (UINT i = 0; i < 6; ++i) {
        float ox = (i % 3u == 0u) ? (i == 0u ? 1.0f / (float)p->width : dx) : ((i % 3u == 1u) ? dx : 0.0f);
        float oy = (i % 3u == 0u) ? (i == 0u ? 1.0f / (float)p->height : dy) : ((i % 3u == 2u) ? dy : 0.0f);
        float d[4] = {ox, oy, i < 3u ? 0.0f : 1.0f, 0.0f};
        BpUiErr e = bp_cb(p, p->draw_cb, d, sizeof(d)); if (e) { ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &null); return e; }
        ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &null);
        ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &rts[i], NULL);
        D3D11_VIEWPORT vp = {0, 0, (float)bw, (float)bh, 0, 1}; ID3D11DeviceContext_RSSetViewports(p->ctx, 1, &vp);
        ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &srcs[i]);
        ID3D11DeviceContext_PSSetSamplers(p->ctx, 0, 1, &p->lin); ID3D11DeviceContext_Draw(p->ctx, 3, 0);
    }
    ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 1, &null); return BP_UI_OK;
}
static BpUiErr bp_text(BpUiPresenter *p, const BpUiCmd *c, const char *text, uint32_t tl, float scale) {
    if (!text || c->text_off > tl || c->text_len > tl - c->text_off || c->font_id >= BP_FONT_COUNT || !(c->p0 > 0)) return BP_UI_ERR_INVALID_ARG;
    int px = (int)(c->p0 * scale + 0.5f); if (px < 1) px = 1; if (px > 254) px = 254;
    float spacing = c->p1 * scale, line = bp_dw_line_height(p->dw, c->font_id, c->p0) * scale;
    uint32_t end = c->text_off + c->text_len, line_start = c->text_off, n_lines = 1u;
    if (c->flags & BP_UI_FLAG_TEXT_VCENTER) for (uint32_t q = c->text_off; q < end; ++q) if (text[q] == '\n') ++n_lines;
    float cap_h = bp_dw_cap_height(p->dw, c->font_id, c->p0) * scale;
    float baseline = (c->flags & BP_UI_FLAG_TEXT_VCENTER)
        ? (c->y * scale + (c->h * scale - (float)(n_lines - 1u) * line + cap_h) * 0.5f)
        : (c->y * scale + bp_dw_ascent(p->dw, c->font_id, c->p0) * scale);
    while (line_start < end) {
        float width = 0, min_ink = 1e9f, max_ink = -1e9f; uint32_t scan = line_start;
        while (scan < end) {
            uint32_t pos = scan, cp = bp_ui_utf8_decode(text, end, &pos); scan = pos;
            if (cp == '\n') break; if (cp == '\r' || cp == 0) continue;
            BpGlyph *g = bp_glyph(p, cp, c->font_id, px);
            if (g) {
                if (g->w > 2 && g->h > 2) { min_ink = fminf(min_ink, width + g->ax + 1.0f); max_ink = fmaxf(max_ink, width + g->ax + (float)g->w - 1.0f); }
                width += g->adv + spacing;
            }
        }
        width = fmaxf(0, width - spacing);
        float pen = (c->flags & BP_UI_FLAG_TEXT_RIGHT) ? c->w * scale - width :
            ((c->flags & BP_UI_FLAG_TEXT_CENTER) ? (max_ink > min_ink ? (c->w * scale - (min_ink + max_ink)) * 0.5f : (c->w * scale - width) * 0.5f) : 0);
        uint32_t cursor = line_start;
        while (cursor < end) {
            uint32_t pos = cursor, cp = bp_ui_utf8_decode(text, end, &pos); cursor = pos;
            if (cp == '\n') break; if (cp == '\r' || cp == 0) continue;
            BpGlyph *g = bp_glyph(p, cp, c->font_id, px); if (!g) continue;
            if (g->w && g->h) {
                float inv = 1.0f / (float)p->atlas_dim;
                float gx = floorf(c->x * scale + pen + g->ax + 0.5f), gy = floorf(baseline + g->ay + 0.5f);
                BpDraw d = {{gx, gy, (float)g->w, (float)g->h}, {c->color.r, c->color.g, c->color.b, c->color.a},
                    {0}, {g->x * inv, g->y * inv, g->w * inv, g->h * inv}, BP_UI_CMD_TEXT, 0, 0, 0};
                BpUiErr e = bp_draw(p, &d); if (e) return e;
            }
            pen += g->adv + spacing;
        }
        line_start = cursor; baseline += line;
    }
    return BP_UI_OK;
}
static BpUiErr bp_render_err(BpUiPresenter *p, BpUiErr e) { return (e != BP_UI_OK && bp_ui_win_check_device_lost(p, S_OK)) ? BP_UI_OK : e; }
BpUiErr bp_render(BpUiPresenter *p, const BpUiCmd *cmds, uint32_t n, const char *text, uint32_t tl, float scale) {
    if ((!cmds && n) || (!text && tl) || !(scale > 0)) return BP_UI_ERR_INVALID_ARG;
    if (n > BP_UI_MAX_CMDS || tl > BP_UI_MAX_TEXT_BYTES) return BP_UI_ERR_INVALID_ARG;
    if (!p->dev || !p->ctx || ID3D11Device_GetDeviceRemovedReason(p->dev) != S_OK)
        return bp_ui_win_check_device_lost(p, DXGI_ERROR_DEVICE_REMOVED) ? BP_UI_OK : BP_UI_ERR_DEVICE;
    uint32_t ep = p->dev_epoch;
    BpUiErr e = bp_ui_win_set_scale(p, scale); if (p->dev_epoch != ep) return e; if (e) return bp_render_err(p, e);
    e = bp_ensure(p, p->width, p->height); if (p->dev_epoch != ep) return e; if (e) return bp_render_err(p, e);
    float clear[4] = {0, 0, 0, 1}; ID3D11DeviceContext_ClearRenderTargetView(p->ctx, p->target_rt, clear);
    D3D11_RECT full = {0, 0, (LONG)p->width, (LONG)p->height}, cur = full, clips[16]; uint32_t depth = 0, raw_depth = 0; bp_bind_ui(p, scale, &cur);
    for (uint32_t i = 0; i < n; ++i) {
        const BpUiCmd *c = &cmds[i]; if (c->kind == BP_UI_CMD_NONE || c->kind > BP_UI_CMD_BLUR_CAPTURE) continue;
        if (c->kind == BP_UI_CMD_CLIP_PUSH) {
            ++raw_depth; if (depth >= 16u) continue; float x0 = fminf(c->x, c->x + c->w) * scale, x1 = fmaxf(c->x, c->x + c->w) * scale;
            float y0 = fminf(c->y, c->y + c->h) * scale, y1 = fmaxf(c->y, c->y + c->h) * scale;
            LONG l = (LONG)floorf(fmaxf(0, fmaxf(x0, (float)cur.left))); LONG t = (LONG)floorf(fmaxf(0, fmaxf(y0, (float)cur.top)));
            LONG r = (LONG)ceilf(fminf((float)p->width, fminf(x1, (float)cur.right)));
            LONG b = (LONG)ceilf(fminf((float)p->height, fminf(y1, (float)cur.bottom))); D3D11_RECT q = {l, t, r > l ? r : l, b > t ? b : t};
            if (!(c->flags & BP_UI_FLAG_CLIP_X)) { q.left = cur.left; q.right = cur.right; }
            if (!(c->flags & BP_UI_FLAG_CLIP_Y)) { q.top = cur.top; q.bottom = cur.bottom; }
            clips[depth] = q; cur = q; ++depth; ID3D11DeviceContext_RSSetScissorRects(p->ctx, 1, &cur); continue;
        }
        if (c->kind == BP_UI_CMD_CLIP_POP) {
            if (raw_depth) { --raw_depth; if (raw_depth < depth) { depth = raw_depth;
                cur = depth ? clips[depth - 1] : full; ID3D11DeviceContext_RSSetScissorRects(p->ctx, 1, &cur); } }
            continue;
        }
        if (c->kind == BP_UI_CMD_BLUR_CAPTURE) { e = bp_blur(p); if (e) goto cleanup; bp_bind_ui(p, scale, &cur); continue; }
        if (c->kind == BP_UI_CMD_TEXT) { e = bp_text(p, c, text, tl, scale); if (e) goto cleanup; continue; }
        float x = c->x * scale, y = c->y * scale, w = c->w * scale, h = c->h * scale; float sw = fmaxf(1.0f, roundf(c->p0 * scale));
        if (c->kind == BP_UI_CMD_LINE) {
            if (w < 0.0f) { x += w; w = -w; } if (h < 0.0f) { y += h; h = -h; }
            x -= sw * 0.5f; y -= sw * 0.5f; w += sw; h += sw;
        }
        if (c->kind == BP_UI_CMD_GLASS) { float pad = 10.0f * scale; x -= pad; y -= pad; w += pad * 2.0f; h += pad * 2.0f + 3.0f * scale; }
        BpDraw d = {{x, y, w, h}, {c->color.r, c->color.g, c->color.b, c->color.a},
            {c->color2.r, c->color2.g, c->color2.b, c->color2.a}, {c->p0 * scale, c->p1 * scale, c->p2 * scale, c->p3}, c->kind, c->flags, 0, 0};
        if (c->kind == BP_UI_CMD_IMAGE) { d.params[0] = c->p0; d.params[1] = c->p1; }
        if (c->kind == BP_UI_CMD_GLASS) { d.params[1] = c->p1; d.params[2] = c->p2; }
        if (c->kind == BP_UI_CMD_SCRIM_BL) { d.params[1] = c->p1; d.params[3] = c->p3; }
        if (c->kind == BP_UI_CMD_TICKS) {
            float arm = fmaxf(1.0f, c->p0 * scale), tk = fmaxf(1.0f, roundf(c->p1 * scale));
            float tpad = ceilf(arm * 0.5f + tk); d.rect[0] -= tpad; d.rect[1] -= tpad;
            d.rect[2] += tpad * 2; d.rect[3] += tpad * 2; d.params[0] = arm; d.params[1] = tk; d.params[2] = tpad;
        }
        if (c->kind == BP_UI_CMD_LINE) { d.params[0] = sw; d.params[1] = c->p2 * scale; }
        ID3D11ShaderResourceView *img = NULL;
        if (c->kind == BP_UI_CMD_IMAGE) {
            ID3D11ShaderResourceView *slot_srv = c->image_id == 1u ? bp_ui_d3d11_preview_srv(p->preview) : NULL;
            if (!slot_srv && c->image_id && c->image_id <= BP_UI_MAX_IMAGES) slot_srv = p->images[c->image_id].srv;
            if (!(c->flags & BP_UI_FLAG_IMAGE_BLUR) && !slot_srv) { fprintf(stderr, "rastra UI: missing image_id=%u\n", c->image_id); continue; }
            img = (c->flags & BP_UI_FLAG_IMAGE_BLUR) ? p->bb_srv : slot_srv;
        }
        ID3D11DeviceContext_PSSetShaderResources(p->ctx, 2, 1, &img); e = bp_draw(p, &d); if (e) goto cleanup;
    }
    e = BP_UI_OK;
cleanup:
    if (p->ctx) {
        ID3D11ShaderResourceView *n4[4] = {0}; ID3D11RenderTargetView *nrtv = NULL;
        ID3D11DeviceContext_PSSetShaderResources(p->ctx, 0, 4, n4); ID3D11DeviceContext_OMSetRenderTargets(p->ctx, 1, &nrtv, NULL);
    }
    return bp_render_err(p, e);
}
BpUiErr bp_ui_win_cache_frame(BpUiPresenter *p, const BpUiCmd *cmds, uint32_t n, const char *text, uint32_t tl) {
    if (cmds == p->cache_cmds && text == p->cache_text && n == p->cache_count && tl == p->cache_text_len) return BP_UI_OK;
    BpUiCmd *nc = NULL; char *nt = NULL;
    if (n) { nc = malloc((size_t)n * sizeof(*nc)); if (!nc) return BP_UI_ERR_OOM; memcpy(nc, cmds, (size_t)n * sizeof(*nc)); }
    if (tl) { nt = malloc(tl); if (!nt) { free(nc); return BP_UI_ERR_OOM; } memcpy(nt, text, tl); }
    free(p->cache_cmds); free(p->cache_text); p->cache_cmds = nc; p->cache_count = n; p->cache_text = nt; p->cache_text_len = tl; p->cache_valid = true;
    return BP_UI_OK;
}
BpUiErr bp_ui_presenter_upload_image(BpUiPresenter *p, uint32_t image_id, const uint8_t *rgba, uint32_t width, uint32_t height) {
    if (!p || !rgba || !image_id || image_id > BP_UI_MAX_IMAGES || !width || !height || width > 16384u || height > 16384u
        || (uint64_t)width * height > 16777216u) return BP_UI_ERR_INVALID_ARG;
    if (!p->dev || !p->ctx || ID3D11Device_GetDeviceRemovedReason(p->dev) != S_OK)
        if (!bp_ui_win_check_device_lost(p, DXGI_ERROR_DEVICE_REMOVED)) return BP_UI_ERR_DEVICE;
    if (p->images[image_id].tex && p->images[image_id].w == width && p->images[image_id].h == height) {
        D3D11_BOX box = {0, 0, 0, width, height, 1};
        ID3D11DeviceContext_UpdateSubresource(p->ctx, (ID3D11Resource *)p->images[image_id].tex, 0, &box, rgba, width * 4u, width * 4u * height);
        if (image_id == 1u) { bp_ui_d3d11_preview_clear(p->preview); bp_account(p); }
        return BP_UI_OK;
    }
    D3D11_TEXTURE2D_DESC d = {width, height, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1, 0}, D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0};
    D3D11_SUBRESOURCE_DATA init = {rgba, width * 4u, width * 4u * height}; ID3D11Texture2D *tex = NULL; ID3D11ShaderResourceView *srv = NULL;
    HRESULT hr = ID3D11Device_CreateTexture2D(p->dev, &d, &init, &tex);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(p->dev, (ID3D11Resource *)tex, NULL, &srv);
    if (FAILED(hr)) {
        REL(tex); REL(srv); if (!bp_ui_win_check_device_lost(p, hr) || !p->dev || !p->ctx) return bp_hr(hr);
        hr = ID3D11Device_CreateTexture2D(p->dev, &d, &init, &tex);
        if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(p->dev, (ID3D11Resource *)tex, NULL, &srv);
        if (FAILED(hr)) { REL(tex); REL(srv); return bp_hr(hr); }
    }
    if (image_id == 1u) bp_ui_d3d11_preview_clear(p->preview);
    REL(p->images[image_id].tex); REL(p->images[image_id].srv); p->images[image_id] = (BpImage){tex, srv, width, height}; bp_account(p); return BP_UI_OK;
}
void bp_ui_presenter_free_image(BpUiPresenter *p, uint32_t image_id) {
    if (!p || !image_id || image_id > BP_UI_MAX_IMAGES) return;
    if (image_id == 1u) bp_ui_d3d11_preview_clear(p->preview);
    REL(p->images[image_id].tex); REL(p->images[image_id].srv);
    memset(&p->images[image_id], 0, sizeof(p->images[image_id])); bp_account(p);
}
void bp_ui_presenter_measure_text(BpUiPresenter *p, const char *utf8, uint32_t len, uint16_t font_id, float font_size,
                                  float letter_spacing, float *out_w, float *out_h) {
    if (!out_w || !out_h) return; *out_w = *out_h = 0; if (!p || !p->dw || font_id >= BP_FONT_COUNT || (!utf8 && len) || !(font_size > 0)) return;
    int px = (int)(font_size * p->scale + 0.5f); if (px < 1) px = 1; if (px > 254) px = 254;
    float maxw = 0, w = 0; uint32_t lines = 1; for (uint32_t off = 0; off < len;) {
        uint32_t pos = off, cp = bp_ui_utf8_decode(utf8, len, &pos); off = pos; if (cp == '\n') { if (w > maxw) maxw = w; w = 0; ++lines; }
        else if (cp != '\r' && cp != 0) w += bp_dw_advance(p->dw, font_id, cp, (float)px) / p->scale + letter_spacing;
    }
    if (w > maxw) maxw = w;
    *out_w = fmaxf(0, maxw - letter_spacing); *out_h = bp_dw_line_height(p->dw, font_id, font_size) * (float)lines;
}
static bool bp_dev_lost(HRESULT hr) {
    return hr == DXGI_ERROR_DEVICE_REMOVED || hr == DXGI_ERROR_DEVICE_RESET
        || hr == DXGI_ERROR_DEVICE_HUNG || hr == DXGI_ERROR_DRIVER_INTERNAL_ERROR;
}
bool bp_ui_win_check_device_lost(BpUiPresenter *p, HRESULT hr) {
    if (!p) return false;
    HRESULT reason = p->dev ? ID3D11Device_GetDeviceRemovedReason(p->dev) : DXGI_ERROR_DEVICE_REMOVED;
    if (!bp_dev_lost(hr) && reason == S_OK) return false;
    if (!p->hwnd || p->recovering) return false;
    fprintf(stderr, "rastra UI: D3D11 device lost (hr=0x%08lx reason=0x%08lx); recovering\n", (unsigned long)hr, (unsigned long)reason);
    return bp_ui_win_recover_device(p);
}
BpUiErr bp_ui_presenter_present(BpUiPresenter *p, const BpUiCmd *cmds, uint32_t cmd_count, const char *text_buf,
                                uint32_t text_len, float scale) {
    if (!p || !p->hwnd) return BP_UI_ERR_UNSUPPORTED;
    if (!p->swap || !p->waitable || !p->dev || !p->ctx) return bp_ui_win_recover_device(p) ? BP_UI_OK : BP_UI_ERR_DEVICE;
    if ((!cmds && cmd_count) || (!text_buf && text_len) || !(scale > 0.0f)
        || cmd_count > BP_UI_MAX_CMDS || text_len > BP_UI_MAX_TEXT_BYTES) return BP_UI_ERR_INVALID_ARG;
    RECT r; GetClientRect(p->hwnd, &r); UINT w = (UINT)(r.right - r.left), h = (UINT)(r.bottom - r.top);
    if (!w || !h || IsIconic(p->hwnd) || !IsWindowVisible(p->hwnd)) return BP_UI_OK;
    if (!SetTimer(p->hwnd, 2, 3000, NULL)) fprintf(stderr, "rastra UI: idle timer failed\n");
    uint32_t ep = p->dev_epoch;
    HRESULT hr = bp_ui_win_back_resize(p, w, h);
    if (FAILED(hr)) return bp_ui_win_check_device_lost(p, hr) ? BP_UI_OK : (bp_dev_lost(hr) ? BP_UI_ERR_DEVICE : bp_hr(hr));
    BpUiErr e = bp_ensure(p, w, h); if (e) return e; if (p->dev_epoch != ep) return BP_UI_OK;
    if (!p->in_timer_repaint) { e = bp_ui_win_cache_frame(p, cmds, cmd_count, text_buf, text_len); if (e) return e; }
    // Non-blocking frame-slot check (0 ms): distinguish WAIT_FAILED vs WAIT_TIMEOUT.
    DWORD wait = WaitForSingleObjectEx(p->waitable, 0, FALSE);
    if (wait == WAIT_FAILED) {
        fprintf(stderr, "rastra UI: swapchain wait failed: %lu\n", (unsigned long)GetLastError());
        bp_ui_d3d_compiler_trim(false); return bp_ui_win_recover_device(p) ? BP_UI_OK : BP_UI_ERR_DEVICE;
    }
    if (wait != WAIT_OBJECT_0) { p->frame_pending = true; bp_ui_d3d_compiler_trim(false); return BP_UI_OK; }
    p->frame_pending = false; e = bp_render(p, cmds, cmd_count, text_buf, text_len, scale);
    if (p->dev_epoch != ep || !p->swap || !p->ctx || !p->back || !p->target) {
        bp_ui_d3d_compiler_trim(false); return (!p->swap || !p->ctx || !p->back || !p->target) ? BP_UI_ERR_DEVICE : BP_UI_OK;
    }
    if (e != BP_UI_OK) {
        HRESULT phr = IDXGISwapChain2_Present(p->swap, 0, DXGI_PRESENT_DO_NOT_SEQUENCE); bp_ui_d3d_compiler_trim(false);
        return bp_ui_win_check_device_lost(p, phr) ? BP_UI_OK : (bp_dev_lost(phr) ? BP_UI_ERR_DEVICE : e);
    }
    ID3D11DeviceContext_CopyResource(p->ctx, (ID3D11Resource *)p->back, (ID3D11Resource *)p->target); hr = IDXGISwapChain2_Present(p->swap, 1, 0);
    bp_ui_d3d_compiler_trim(false); if (hr == DXGI_STATUS_OCCLUDED) return BP_UI_OK;
    return FAILED(hr) ? (bp_ui_win_check_device_lost(p, hr) ? BP_UI_OK : (bp_dev_lost(hr) ? BP_UI_ERR_DEVICE : bp_hr(hr))) : BP_UI_OK;
}
bool bp_ui_presenter_preview_pending(const BpUiPresenter *p) { return p && bp_ui_d3d11_preview_pending(p->preview); }
