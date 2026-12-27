#include "bp_win_private.h"
#include <ctype.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <wincodec.h>

#define BP_SCENE_MAX_LAYERS 64
#define BP_SCENE_MAX_BYTES (256u * 1024u * 1024u)

typedef struct BpSceneLayer {
    ID3D11Texture2D *tex;
    ID3D11ShaderResourceView *srv;
    float ox, oy, sw, sh, sx, sy, alpha, px, py, rgb[3];
    bool additive;
} BpSceneLayer;

struct BpWinSceneRenderer {
    BpWinDisplay *display;
    ID3D11Buffer *quad;
    ID3D11VertexShader *vs;
    ID3D11PixelShader *fs;
    ID3D11BlendState *normal, *add;
    ID3D11SamplerState *sampler;
    BpSceneLayer layers[BP_SCENE_MAX_LAYERS];
    int count;
    float clear[4], ow, oh, amount;
    bool parallax;
};

typedef struct { float x, y, u, v; } BpSceneVertex;
typedef struct { float rect[4]; float color[4]; float pad[4]; } BpSceneCb;

static bool bp_scene_file(const char *s) {
    if (!s) return false;
    size_t n = strlen(s);
    if (strncmp(s, "layer_", 6) || n < 11 || strcmp(s + n - 4, ".png")) return false;
    for (size_t i = 6; i < n - 4; i++) if (s[i] < '0' || s[i] > '9') return false;
    return true;
}

static bool bp_scene_num(const char *json, const char *key, float *v) {
    const char *p = bp_json_value(json, key);
    if (!p) return false;
    char *end = NULL; double d = strtod(p, &end);
    float f = (float)d;
    if (end == p || !isfinite(f)) return false;
    *v = f; return true;
}

static bool bp_scene_vec(const char *json, const char *key, float *v, int n) {
    const char *p = bp_json_value(json, key);
    if (!p) return false;
    while (isspace((unsigned char)*p)) p++;
    if (*p++ != '[') return false;
    for (int i = 0; i < n; i++) {
        while (isspace((unsigned char)*p)) p++;
        char *end = NULL; double d = strtod(p, &end);
        float f = (float)d;
        if (end == p || !isfinite(f)) return false;
        v[i] = f; p = end;
        while (isspace((unsigned char)*p)) p++;
        if (*p == ',') p++; else if (*p != ']') return false;
    }
    while (isspace((unsigned char)*p)) p++;
    return *p == ']';
}

static bool bp_scene_final(const wchar_t *p, wchar_t *out, size_t cap) {
    HANDLE f = CreateFileW(p, 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        NULL, OPEN_EXISTING, FILE_FLAG_BACKUP_SEMANTICS, NULL);
    if (f == INVALID_HANDLE_VALUE) return false;
    DWORD n = GetFinalPathNameByHandleW(f, out, (DWORD)cap, FILE_NAME_NORMALIZED);
    CloseHandle(f);
    return n > 0 && n < cap;
}

static BpErr bp_scene_layer(BpWinDisplay *d, const char *dir, const wchar_t *dir_final, const char *obj, uint64_t *total, BpSceneLayer *l) {
    char name[128] = "";
    if (!bp_json_string(obj, "file", name, sizeof(name)) || !bp_scene_file(name)) return BP_ERR_INVALID_ARG;
    size_t dn = strlen(dir), nn = strlen(name);
    char *path = (char *)malloc(dn + nn + 2u);
    if (!path) return BP_ERR_INTERNAL;
    memcpy(path, dir, dn); path[dn] = '\\'; memcpy(path + dn + 1u, name, nn + 1u);
    wchar_t *wpath = bp_win_utf8_to_wide(path);
    wchar_t pfinal[BP_WIN_MAX_PATH];
    bool inside = wpath && bp_scene_final(wpath, pfinal, BP_WIN_MAX_PATH);
    free(wpath);
    size_t dfn = wcslen(dir_final);
    if (!inside || _wcsnicmp(pfinal, dir_final, dfn) != 0 || pfinal[dfn] != L'\\') { free(path); return BP_ERR_INVALID_ARG; }
    free(path);
    int cn = WideCharToMultiByte(CP_UTF8, 0, pfinal, -1, NULL, 0, NULL, NULL);
    char *canon = cn > 0 ? (char *)malloc((size_t)cn) : NULL;
    if (!canon || !WideCharToMultiByte(CP_UTF8, 0, pfinal, -1, canon, cn, NULL, NULL)) { free(canon); return BP_ERR_IO; }
    uint8_t *rgba = NULL; int32_t w = 0, h = 0;
    BpErr err = bp_win_load_image_rgba_bounded(canon, BP_SCENE_MAX_BYTES - *total, &rgba, &w, &h);
    free(canon);
    if (err != BP_OK) return err;
    uint64_t bytes = (uint64_t)w * (uint64_t)h * 4u;
    if (bytes > BP_SCENE_MAX_BYTES - *total) { free(rgba); return BP_ERR_INVALID_ARG; }
    *total += bytes;
    float size[2] = {0}, scale[2] = {1,1}, origin[2] = {0}, color[3] = {1,1,1}, par[2] = {0};
    bp_scene_vec(obj, "size", size, 2); bp_scene_vec(obj, "scale", scale, 2);
    bp_scene_vec(obj, "origin", origin, 2); bp_scene_vec(obj, "color", color, 3);
    bp_scene_vec(obj, "parallax", par, 2);
    l->ox = origin[0]; l->oy = origin[1]; l->sw = size[0]; l->sh = size[1];
    l->sx = scale[0]; l->sy = scale[1]; l->px = par[0]; l->py = par[1];
    l->alpha = 1.0f; bp_scene_num(obj, "alpha", &l->alpha);
    l->alpha = fmaxf(0.0f, fminf(1.0f, l->alpha));
    for (int ci = 0; ci < 3; ci++) l->rgb[ci] = fmaxf(0.0f, fminf(1.0f, color[ci]));
    char blend[16] = "normal"; bp_json_string(obj, "blend", blend, sizeof(blend));
    l->additive = !_stricmp(blend, "additive");
    D3D11_TEXTURE2D_DESC td = { (UINT)w, (UINT)h, 1, 1, DXGI_FORMAT_R8G8B8A8_UNORM, {1,0},
        D3D11_USAGE_DEFAULT, D3D11_BIND_SHADER_RESOURCE, 0, 0 };
    D3D11_SUBRESOURCE_DATA init = { rgba, (UINT)(w * 4), 0 };
    HRESULT hr = ID3D11Device_CreateTexture2D(d->device, &td, &init, &l->tex);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateShaderResourceView(d->device,
        (ID3D11Resource *)l->tex, NULL, &l->srv);
    if (FAILED(hr) && l->tex) { ID3D11Texture2D_Release(l->tex); l->tex = NULL; }
    free(rgba);
    return bp_win_hr(hr);
}

void bp_win_scene_rebind(BpWinSceneRenderer *r, BpWinDisplay *d) { if (r) r->display = d; }

void bp_win_scene_destroy(BpWinSceneRenderer *r) {
    if (!r) return;
    if (r->display && r->display->context) {
        ID3D11Buffer *nb = NULL; ID3D11ShaderResourceView *ns = NULL; ID3D11SamplerState *nsamp = NULL;
        ID3D11DeviceContext_VSSetShader(r->display->context, NULL, NULL, 0);
        ID3D11DeviceContext_PSSetShader(r->display->context, NULL, NULL, 0);
        ID3D11DeviceContext_VSSetConstantBuffers(r->display->context, 0, 1, &nb);
        ID3D11DeviceContext_PSSetConstantBuffers(r->display->context, 0, 1, &nb);
        ID3D11DeviceContext_PSSetShaderResources(r->display->context, 0, 1, &ns);
        ID3D11DeviceContext_PSSetSamplers(r->display->context, 0, 1, &nsamp);
        ID3D11DeviceContext_OMSetBlendState(r->display->context, NULL, NULL, 0xffffffffu);
    }
    for (int i = 0; i < r->count; i++) {
        if (r->layers[i].srv) ID3D11ShaderResourceView_Release(r->layers[i].srv);
        if (r->layers[i].tex) ID3D11Texture2D_Release(r->layers[i].tex);
    }
    if (r->quad) ID3D11Buffer_Release(r->quad);
    if (r->vs) ID3D11VertexShader_Release(r->vs);
    if (r->fs) ID3D11PixelShader_Release(r->fs);
    if (r->normal) ID3D11BlendState_Release(r->normal);
    if (r->add) ID3D11BlendState_Release(r->add);
    if (r->sampler) ID3D11SamplerState_Release(r->sampler);
    free(r);
}

static BpErr bp_scene_gpu(BpWinSceneRenderer *r) {
    const char *src =
        "cbuffer C : register(b0) { float4 rect; float4 tint; float4 pad; };"
        "struct VOut { float4 pos : SV_Position; float2 uv : TEXCOORD0; float4 tint : COLOR0; };"
        "VOut vs(uint id : SV_VertexID) {"
        " static const float2 corners[6] = { float2(-1,-1), float2(1,-1), float2(1,1), float2(-1,-1), float2(1,1), float2(-1,1) };"
        " float2 c = corners[id]; VOut o;"
        " o.pos = float4(rect.xy + c * rect.zw, 0, 1);"
        " o.uv = float2(c.x * 0.5 + 0.5, 0.5 - c.y * 0.5); o.tint = tint; return o; }"
        "Texture2D tex : register(t0); SamplerState samp : register(s0);"
        "float4 fs(VOut i) : SV_Target0 { float4 c = tex.Sample(samp, i.uv); return float4(c.rgb * i.tint.rgb, c.a * i.tint.a); }";
    ID3DBlob *vb = bp_win_compile_blob(src, strlen(src), "vs", "vs_5_0");
    ID3DBlob *fb = bp_win_compile_blob(src, strlen(src), "fs", "ps_5_0");
    BpWinDisplay *d = r->display;
    if (!vb || !fb) {
        if (vb) ID3D10Blob_Release(vb);
        if (fb) ID3D10Blob_Release(fb);
        return BP_ERR_COMPILE_FAILED;
    }
    HRESULT hr = ID3D11Device_CreateVertexShader(d->device,
        vb->lpVtbl->GetBufferPointer(vb), vb->lpVtbl->GetBufferSize(vb), NULL, &r->vs);
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreatePixelShader(d->device,
        fb->lpVtbl->GetBufferPointer(fb), fb->lpVtbl->GetBufferSize(fb), NULL, &r->fs);
    ID3D10Blob_Release(vb);
    ID3D10Blob_Release(fb);
    D3D11_BUFFER_DESC bd = { sizeof(BpSceneCb), D3D11_USAGE_DYNAMIC,
        D3D11_BIND_CONSTANT_BUFFER, D3D11_CPU_ACCESS_WRITE, 0, 0 };
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBuffer(d->device, &bd, NULL, &r->quad);
    D3D11_BLEND_DESC blend = {0};
    blend.RenderTarget[0].BlendEnable = TRUE; blend.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA;
    blend.RenderTarget[0].DestBlend = D3D11_BLEND_INV_SRC_ALPHA;
    blend.RenderTarget[0].SrcBlendAlpha = D3D11_BLEND_ONE; blend.RenderTarget[0].DestBlendAlpha = D3D11_BLEND_INV_SRC_ALPHA;
    blend.RenderTarget[0].BlendOp = D3D11_BLEND_OP_ADD;
    blend.RenderTarget[0].BlendOpAlpha = D3D11_BLEND_OP_ADD;
    blend.RenderTarget[0].RenderTargetWriteMask = 15;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBlendState(d->device, &blend, &r->normal);
    blend.RenderTarget[0].SrcBlend = D3D11_BLEND_SRC_ALPHA; blend.RenderTarget[0].DestBlend = D3D11_BLEND_ONE;
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateBlendState(d->device, &blend, &r->add);
    D3D11_SAMPLER_DESC sd = { .Filter = D3D11_FILTER_MIN_MAG_MIP_LINEAR,
        .AddressU = D3D11_TEXTURE_ADDRESS_CLAMP, .AddressV = D3D11_TEXTURE_ADDRESS_CLAMP,
        .AddressW = D3D11_TEXTURE_ADDRESS_CLAMP, .MaxAnisotropy = 1 };
    if (SUCCEEDED(hr)) hr = ID3D11Device_CreateSamplerState(d->device, &sd, &r->sampler);
    return bp_win_hr(hr);
}

BpErr bp_win_scene_attach(BpWinDisplay *d, const char *path, BpWinSceneRenderer **out) {
    if (out) *out = NULL;
    if (!d || !d->device || !d->context || !d->rasterizer || !path) return BP_ERR_INVALID_ARG;
    BpErr dev_err = bp_win_check_device(d);
    if (dev_err != BP_OK) return dev_err;
    wchar_t *wide = bp_win_utf8_to_wide(path);
    if (!wide) return BP_ERR_INVALID_ARG;
    wchar_t *bs = wcsrchr(wide, L'\\'), *fwd_slash = wcsrchr(wide, L'/');
    wchar_t *slash = (bs && fwd_slash) ? (bs > fwd_slash ? bs : fwd_slash) : (bs ? bs : fwd_slash);
    if (!slash) { free(wide); return BP_ERR_INVALID_ARG; }
    *slash = 0;
    wchar_t dir_final[BP_WIN_MAX_PATH];
    if (!bp_scene_final(wide, dir_final, BP_WIN_MAX_PATH)) { free(wide); return BP_ERR_NOT_FOUND; }
    int n = WideCharToMultiByte(CP_UTF8, 0, wide, -1, NULL, 0, NULL, NULL);
    if (n <= 0) { free(wide); return BP_ERR_IO; }
    char *dir = (char *)malloc((size_t)n);
    if (!dir) { free(wide); return BP_ERR_INTERNAL; }
    if (WideCharToMultiByte(CP_UTF8, 0, wide, -1, dir, n, NULL, NULL) <= 0) {
        free(dir); free(wide); return BP_ERR_IO;
    }
    free(wide);
    wchar_t *wpath = bp_win_utf8_to_wide(path);
    HANDLE f = wpath ? CreateFileW(wpath, GENERIC_READ, FILE_SHARE_READ, NULL,
        OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, NULL) : INVALID_HANDLE_VALUE;
    free(wpath);
    if (f == INVALID_HANDLE_VALUE) { free(dir); return BP_ERR_NOT_FOUND; }
    LARGE_INTEGER fs; bool ok = GetFileSizeEx(f, &fs) && fs.QuadPart > 0 && fs.QuadPart <= 1024 * 1024;
    char *json = ok ? (char *)malloc((size_t)fs.QuadPart + 1u) : NULL;
    DWORD got = 0;
    if (json) ok = ReadFile(f, json, (DWORD)fs.QuadPart, &got, NULL) && got == fs.QuadPart;
    CloseHandle(f); if (json) json[got] = 0;
    if (!ok || !json || bp_json_int(json, "v", 0) != 1) {
        free(json); free(dir); return BP_ERR_INVALID_ARG;
    }
    BpWinSceneRenderer *r = (BpWinSceneRenderer *)calloc(1, sizeof(*r));
    if (!r) { free(json); free(dir); return BP_ERR_INTERNAL; }
    r->display = d; r->ow = 1920.0f; r->oh = 1080.0f; r->parallax = true; r->amount = 0.5f; r->clear[3] = 1.0f;
    float v[4] = {0}; if (bp_scene_vec(json, "clear", v, 3)) { for (int ci = 0; ci < 3; ci++) r->clear[ci] = fmaxf(0.0f, fminf(1.0f, v[ci])); }
    if (bp_scene_vec(json, "ortho", v, 2) && v[0] > 0 && v[1] > 0) { r->ow = v[0]; r->oh = v[1]; }
    bp_json_bool(json, "parallax_enabled", &r->parallax); bp_scene_num(json, "parallax_amount", &r->amount);
    const char *layers = bp_json_value(json, "layers");
    const char *p = layers; while (p && isspace((unsigned char)*p)) p++;
    uint64_t total = 0; BpErr err = (p && *p == '[') ? BP_OK : BP_ERR_INVALID_ARG;
    if (err == BP_OK) {
        p++;
        while (*p && *p != ']') {
            while (isspace((unsigned char)*p)) p++;
            if (*p == ']') break;
            if (r->count >= BP_SCENE_MAX_LAYERS) { err = BP_ERR_INVALID_ARG; break; }
            if (*p++ != '{') { err = BP_ERR_INVALID_ARG; break; }
            const char *end = p; int depth = 1; bool quote = false;
            for (; *end && depth; end++) {
                if (quote) { if (*end == '\\' && end[1]) end++; else if (*end == '"') quote = false; }
                else if (*end == '"') quote = true;
                else if (*end == '{') depth++;
                else if (*end == '}') depth--;
            }
            if (depth) { err = BP_ERR_INVALID_ARG; break; }
            size_t len = (size_t)(end - p - 1);
            char *obj = (char *)malloc(len + 3u);
            if (!obj) { err = BP_ERR_INTERNAL; break; }
            obj[0] = '{'; memcpy(obj + 1, p, len); obj[len + 1] = '}'; obj[len + 2] = 0;
            err = bp_scene_layer(d, dir, dir_final, obj, &total, &r->layers[r->count]);
            free(obj);
            if (err != BP_OK) break;
            r->count++;
            p = end;
            while (isspace((unsigned char)*p)) p++;
            if (*p == ',') p++; else if (*p != ']') { err = BP_ERR_INVALID_ARG; break; }
        }
        if (err == BP_OK && *p != ']') err = BP_ERR_INVALID_ARG;
    }
    free(json); free(dir);
    if (err == BP_OK) err = bp_scene_gpu(r);
    if (err != BP_OK) { bp_win_scene_destroy(r); return err; }
    *out = r; return BP_OK;
}

bool bp_win_scene_is_animated(const BpWinSceneRenderer *r) {
    if (!r || !r->parallax || fabsf(r->amount) <= 1e-5f) return false;
    for (int i = 0; i < r->count; i++) {
        if (fabsf(r->layers[i].px) > 1e-5f || fabsf(r->layers[i].py) > 1e-5f) return true;
    }
    return false;
}

BpErr bp_win_scene_draw(BpWinSceneRenderer *r, float t) {
    if (!r || !r->display) return BP_ERR_INVALID_ARG;
    BpWinDisplay *d = r->display;
    BpErr dev_err = bp_win_check_device(d);
    if (dev_err != BP_OK) return dev_err;
    if (!d->width || !d->height) return BP_ERR_INVALID_ARG;
    bool active = d->fx && bp_win_fx_is_active(d->fx);
    if (active) { BpErr fe = bp_win_fx_ensure_rt(d); if (fe != BP_OK) return fe; }
    else if (d->fx_rt_tex || d->fx_rt || d->fx_rt_srv) bp_win_fx_release_rt(d);
    ID3D11RenderTargetView *target = active ? d->fx_rt : d->rtv;
    if (!target) return BP_ERR_INVALID_ARG;
    float clear[4] = { r->clear[0], r->clear[1], r->clear[2], 1 };
    ID3D11DeviceContext_ClearRenderTargetView(d->context, target, clear);
    ID3D11DeviceContext_OMSetRenderTargets(d->context, 1, &target, NULL);
    D3D11_VIEWPORT vp = { 0, 0, (float)d->width, (float)d->height, 0, 1 };
    ID3D11DeviceContext_RSSetViewports(d->context, 1, &vp);
    ID3D11DeviceContext_RSSetState(d->context, d->rasterizer);
    ID3D11DeviceContext_IASetPrimitiveTopology(d->context, D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
    ID3D11DeviceContext_IASetInputLayout(d->context, NULL);
    ID3D11DeviceContext_VSSetShader(d->context, r->vs, NULL, 0);
    ID3D11DeviceContext_PSSetShader(d->context, r->fs, NULL, 0);
    ID3D11DeviceContext_VSSetConstantBuffers(d->context, 0, 1, &r->quad);
    ID3D11DeviceContext_PSSetConstantBuffers(d->context, 0, 1, &r->quad);
    ID3D11DeviceContext_PSSetSamplers(d->context, 0, 1, &r->sampler);
    float sx = (float)d->width / r->ow, sy = (float)d->height / r->oh;
    float px = r->parallax ? sinf(t * 0.65f) * 0.035f * r->ow * r->amount : 0;
    float py = r->parallax ? cosf(t * 0.45f) * 0.025f * r->oh * r->amount : 0;
    for (int i = 0; i < r->count; i++) {
        BpSceneLayer *l = &r->layers[i];
        ID3D11Texture2D *tex = l->tex; D3D11_TEXTURE2D_DESC desc;
        ID3D11Texture2D_GetDesc(tex, &desc);
        float qw = (l->sw > 0 ? l->sw : (float)desc.Width) * l->sx * sx;
        float qh = (l->sh > 0 ? l->sh : (float)desc.Height) * l->sy * sy;
        if (qw <= 0.0f || qh <= 0.0f) continue;
        float cx = (l->ox + px * l->px) * sx, cy = (r->oh - (l->oy + py * l->py)) * sy;
        BpSceneCb cb = { .rect = { cx * 2.0f / (float)d->width - 1.0f, 1.0f - cy * 2.0f / (float)d->height,
            qw / (float)d->width, qh / (float)d->height }, .color = { l->rgb[0], l->rgb[1], l->rgb[2], l->alpha } };
        D3D11_MAPPED_SUBRESOURCE m;
        HRESULT hr = ID3D11DeviceContext_Map(d->context, (ID3D11Resource *)r->quad, 0,
            D3D11_MAP_WRITE_DISCARD, 0, &m);
        if (FAILED(hr)) {
            BpErr map_err = bp_win_hr(hr);
            if (map_err == BP_ERR_DEVICE_LOST) d->device_lost = true;
            return map_err;
        }
        memcpy(m.pData, &cb, sizeof(cb)); ID3D11DeviceContext_Unmap(d->context, (ID3D11Resource *)r->quad, 0);
        ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &l->srv);
        ID3D11DeviceContext_OMSetBlendState(d->context, l->additive ? r->add : r->normal, NULL, 0xffffffffu);
        ID3D11DeviceContext_Draw(d->context, 6, 0);
    }
    ID3D11ShaderResourceView *null_srv = NULL;
    ID3D11DeviceContext_PSSetShaderResources(d->context, 0, 1, &null_srv);
    return active ? bp_win_fx_draw(d, d->fx_rt_srv, t) : BP_OK;
}
