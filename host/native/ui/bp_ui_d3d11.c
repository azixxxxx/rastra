#ifndef WIN32_LEAN_AND_MEAN
#define WIN32_LEAN_AND_MEAN
#endif
#ifndef NOMINMAX
#define NOMINMAX
#endif
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <windowsx.h>
#include <shellapi.h>
#include <d3d11.h>
#include <dxgi1_3.h>
#include <d3dcompiler.h>
#include <wincodec.h>
#include <objbase.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "bp_ui.h"
#include "bp_ui_assets.h"
#include "bp_ui_d3d11_shaders.h"
#include "bp_ui_dwrite_c.h"

#define REL(x) do { if (x) { IUnknown_Release((IUnknown *)(x)); (x) = NULL; } } while (0)
#define GLYPH_SLOTS 4096u
#define EV_SLOTS 256u

static const IID BP_UI_IID_IDXGIDevice = { 0x54ec77fau, 0x1377u, 0x44e6u, { 0x8cu, 0x32u, 0x88u, 0xfdu, 0x5fu, 0x44u, 0xc8u, 0x4cu } };
static const IID BP_UI_IID_IDXGIAdapter = { 0x2411e7e1u, 0x12acu, 0x4ccfu, { 0xbdu, 0x14u, 0x97u, 0x98u, 0xe8u, 0x53u, 0x4du, 0xc0u } };
static const IID BP_UI_IID_IDXGIFactory2 = { 0x50c83a1cu, 0xe072u, 0x4c48u, { 0x87u, 0xb0u, 0x36u, 0x30u, 0xfau, 0x36u, 0xa6u, 0xd0u } };
static const IID BP_UI_IID_IDXGISwapChain2 = { 0xa8be2ac4u, 0x199fu, 0x4946u, { 0xb3u, 0x31u, 0x79u, 0x59u, 0x9fu, 0xb9u, 0x8du, 0xe7u } };
static const IID BP_UI_IID_ID3D11Texture2D = { 0x6f15aaf2u, 0xd208u, 0x4e89u, { 0x9au, 0xb4u, 0x48u, 0x95u, 0x35u, 0xd3u, 0x4fu, 0x9cu } };

typedef struct { float x,y,w,h,r,g,b,a,r2,g2,b2,a2,p0,p1,p2,p3; uint32_t kind,flags,pad0,pad1; } BpDraw;
typedef struct { ID3D11Texture2D *tex; ID3D11ShaderResourceView *srv; UINT w,h; } BpImage;
typedef struct { uint32_t cp; uint16_t fid,px; int x,y,w,h; float ax,ay,adv; } BpGlyph;
struct BpUiPresenter {
    ID3D11Device *dev; ID3D11DeviceContext *ctx; IDXGISwapChain2 *swap; ID3D11Texture2D *back;
    ID3D11Texture2D *target,*ba,*bb; ID3D11RenderTargetView *target_rt,*ba_rt,*bb_rt; ID3D11ShaderResourceView *target_srv,*ba_srv,*bb_srv;
    ID3D11Texture2D *noise,*atlas; ID3D11RenderTargetView *atlas_rt; ID3D11ShaderResourceView *noise_srv,*atlas_srv;
    ID3D11VertexShader *ui_vs,*blur_vs; ID3D11PixelShader *ui_ps,*blur_ps; ID3D11Buffer *frame_cb,*draw_cb;
    ID3D11SamplerState *lin,*nearest; ID3D11RasterizerState *raster; ID3D11BlendState *blend;
    BpImage images[BP_UI_MAX_IMAGES + 1u]; BpDwSystem dw; BpGlyph glyphs[GLYPH_SLOTS];
    BpUiEvent events[EV_SLOTS]; uint32_t ev_head,ev_count; char drops[BP_UI_MAX_DROP_PATHS][BP_UI_DROP_PATH_CAP]; uint32_t drop_count;
    HWND hwnd; HANDLE waitable; UINT width,height,atlas_x,atlas_y,atlas_row; float scale; uint64_t bytes;
    bool headless; WCHAR high_surrogate; int32_t last_x,last_y;
};
_Static_assert(sizeof(BpDraw) == 80, "BpDraw cbuffer ABI");
static volatile LONG g_png_seq;
static LRESULT CALLBACK bp_wndproc(HWND,UINT,WPARAM,LPARAM);

static BpUiErr bp_hr(HRESULT hr) { return SUCCEEDED(hr) ? BP_UI_OK : hr == E_OUTOFMEMORY ? BP_UI_ERR_OOM : hr == E_INVALIDARG ? BP_UI_ERR_INVALID_ARG : BP_UI_ERR_DEVICE; }
static uint32_t bp_mods(void) { return (GetKeyState(VK_SHIFT)&0x8000?BP_MOD_SHIFT:0)|(GetKeyState(VK_CONTROL)&0x8000?BP_MOD_CTRL:0)|(GetKeyState(VK_MENU)&0x8000?BP_MOD_ALT:0)|(GetKeyState(VK_LWIN)&0x8000?BP_MOD_SUPER:0); }
static void bp_push(BpUiPresenter *p,uint32_t type,uint32_t key,float x,float y,float dx,float dy) {
    if (p->ev_count == EV_SLOTS) return; uint32_t i=(p->ev_head+p->ev_count)%EV_SLOTS;
    p->events[i]=(BpUiEvent){type,key,bp_mods(),0,x,y,dx,dy}; p->ev_count++;
}
static void bp_char(BpUiPresenter *p,WCHAR c) {
    if (c >= 0xD800u && c <= 0xDBFFu) { p->high_surrogate=c; return; }
    uint32_t cp=c; if (p->high_surrogate && c>=0xDC00u && c<=0xDFFFu) { cp=0x10000u+((p->high_surrogate-0xD800u)<<10)+(c-0xDC00u); p->high_surrogate=0; }
    else if (p->high_surrogate) { p->high_surrogate=0;bp_char(p,L'?'); }
    else if (c>=0xDC00u && c<=0xDFFFu) cp=0xFFFDu;
    if (p->ev_count == EV_SLOTS) return; uint32_t i=(p->ev_head+p->ev_count)%EV_SLOTS;
    p->events[i]=(BpUiEvent){BP_EV_TEXT_INPUT,BP_KEY_CHAR,bp_mods(),cp,0,0,0,0}; p->ev_count++;
}
static HRESULT bp_rt(BpUiPresenter *p,UINT w,UINT h,DXGI_FORMAT fmt,UINT bind,ID3D11Texture2D **tex,ID3D11RenderTargetView **rtv,ID3D11ShaderResourceView **srv) {
    D3D11_TEXTURE2D_DESC d={w,h,1,1,fmt,{1,0},D3D11_USAGE_DEFAULT,bind,0,0}; HRESULT hr=ID3D11Device_CreateTexture2D(p->dev,&d,NULL,tex);
    if (SUCCEEDED(hr) && (bind&D3D11_BIND_RENDER_TARGET)) hr=ID3D11Device_CreateRenderTargetView(p->dev,(ID3D11Resource*)*tex,NULL,rtv);
    if (SUCCEEDED(hr) && (bind&D3D11_BIND_SHADER_RESOURCE)) hr=ID3D11Device_CreateShaderResourceView(p->dev,(ID3D11Resource*)*tex,NULL,srv);
    return hr;
}
static void bp_account(BpUiPresenter *p) {
    p->bytes=(uint64_t)p->width*p->height*4u+(uint64_t)(p->width/4u>16u?p->width/4u:16u)*(p->height/4u>16u?p->height/4u:16u)*8u+4096u+1048576u;
    if (p->swap && p->back) p->bytes+=(uint64_t)p->width*p->height*8u;
    for (uint32_t i=1;i<=BP_UI_MAX_IMAGES;i++) p->bytes+=(uint64_t)p->images[i].w*p->images[i].h*4u;
}
static BpUiErr bp_ensure(BpUiPresenter *p,UINT w,UINT h) {
    if (!w || !h || w>16384u || h>16384u || (uint64_t)w*h>16777216u) return BP_UI_ERR_INVALID_ARG;
    if (p->target && p->width==w && p->height==h) return BP_UI_OK;
    ID3D11Texture2D *t=NULL,*a=NULL,*b=NULL; ID3D11RenderTargetView *tr=NULL,*ar=NULL,*br=NULL; ID3D11ShaderResourceView *ts=NULL,*as=NULL,*bs=NULL;
    UINT bw=w/4u>16u?w/4u:16u,bh=h/4u>16u?h/4u:16u; HRESULT hr=bp_rt(p,w,h,DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,&t,&tr,&ts);
    if (SUCCEEDED(hr)) hr=bp_rt(p,bw,bh,DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,&a,&ar,&as);
    if (SUCCEEDED(hr)) hr=bp_rt(p,bw,bh,DXGI_FORMAT_B8G8R8A8_UNORM,D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,&b,&br,&bs);
    if (FAILED(hr)) { REL(t);REL(a);REL(b);REL(tr);REL(ar);REL(br);REL(ts);REL(as);REL(bs);return bp_hr(hr); }
    REL(p->target);REL(p->target_rt);REL(p->target_srv);REL(p->ba);REL(p->ba_rt);REL(p->ba_srv);REL(p->bb);REL(p->bb_rt);REL(p->bb_srv);
    p->target=t;p->target_rt=tr;p->target_srv=ts;p->ba=a;p->ba_rt=ar;p->ba_srv=as;p->bb=b;p->bb_rt=br;p->bb_srv=bs;p->width=w;p->height=h;bp_account(p);return BP_UI_OK;
}
static HRESULT bp_shader(BpUiPresenter *p,const char *entry,const char *profile,IUnknown **out,BOOL vertex) {
    ID3DBlob *blob=NULL,*err=NULL; HRESULT hr=D3DCompile(bp_ui_d3d11_hlsl,strlen(bp_ui_d3d11_hlsl),"bp_ui.hlsl",NULL,NULL,entry,profile,0,0,&blob,&err);
    if (FAILED(hr) && err) fprintf(stderr,"bloodpaper UI HLSL: %s\n",(const char *)err->lpVtbl->GetBufferPointer(err)); REL(err);
    if (SUCCEEDED(hr) && vertex) hr=ID3D11Device_CreateVertexShader(p->dev,blob->lpVtbl->GetBufferPointer(blob),blob->lpVtbl->GetBufferSize(blob),NULL,(ID3D11VertexShader **)out);
    if (SUCCEEDED(hr) && !vertex) hr=ID3D11Device_CreatePixelShader(p->dev,blob->lpVtbl->GetBufferPointer(blob),blob->lpVtbl->GetBufferSize(blob),NULL,(ID3D11PixelShader **)out);
    REL(blob);return hr;
}
static BpUiErr bp_gpu_init(BpUiPresenter *p) {
    const D3D_FEATURE_LEVEL levels[]={D3D_FEATURE_LEVEL_11_1,D3D_FEATURE_LEVEL_11_0}; D3D_FEATURE_LEVEL level; UINT flags=D3D11_CREATE_DEVICE_BGRA_SUPPORT;
    const char *warp=getenv("BP_UI_FORCE_WARP"); HRESULT hr=warp&&*warp?D3D11CreateDevice(NULL,D3D_DRIVER_TYPE_WARP,NULL,flags,levels,2,D3D11_SDK_VERSION,&p->dev,&level,&p->ctx):D3D11CreateDevice(NULL,D3D_DRIVER_TYPE_HARDWARE,NULL,flags,levels,2,D3D11_SDK_VERSION,&p->dev,&level,&p->ctx);
    if (FAILED(hr)) hr=D3D11CreateDevice(NULL,D3D_DRIVER_TYPE_WARP,NULL,flags,levels,2,D3D11_SDK_VERSION,&p->dev,&level,&p->ctx);
    if (SUCCEEDED(hr)) hr=bp_dw_init(&p->dw); if (FAILED(hr)) return bp_hr(hr);
    if (SUCCEEDED(hr)) hr=bp_shader(p,"ui_vs","vs_5_0",(IUnknown **)&p->ui_vs,TRUE);
    if (SUCCEEDED(hr)) hr=bp_shader(p,"blur_vs","vs_5_0",(IUnknown **)&p->blur_vs,TRUE);
    if (SUCCEEDED(hr)) hr=bp_shader(p,"ui_fs","ps_5_0",(IUnknown **)&p->ui_ps,FALSE);
    if (SUCCEEDED(hr)) hr=bp_shader(p,"blur_fs","ps_5_0",(IUnknown **)&p->blur_ps,FALSE);
    D3D11_BUFFER_DESC bd={16,D3D11_USAGE_DYNAMIC,D3D11_BIND_CONSTANT_BUFFER,D3D11_CPU_ACCESS_WRITE,0,0};
    if (SUCCEEDED(hr)) hr=ID3D11Device_CreateBuffer(p->dev,&bd,NULL,&p->frame_cb); bd.ByteWidth=(UINT)sizeof(BpDraw);
    if (SUCCEEDED(hr)) hr=ID3D11Device_CreateBuffer(p->dev,&bd,NULL,&p->draw_cb);
    D3D11_SAMPLER_DESC sd={0};sd.Filter=D3D11_FILTER_MIN_MAG_MIP_LINEAR;sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_CLAMP;sd.ComparisonFunc=D3D11_COMPARISON_NEVER;sd.MaxLOD=D3D11_FLOAT32_MAX;
    if (SUCCEEDED(hr)) hr=ID3D11Device_CreateSamplerState(p->dev,&sd,&p->lin);
    sd.Filter=D3D11_FILTER_MIN_MAG_MIP_POINT;sd.AddressU=sd.AddressV=sd.AddressW=D3D11_TEXTURE_ADDRESS_WRAP;
    if (SUCCEEDED(hr)) hr=ID3D11Device_CreateSamplerState(p->dev,&sd,&p->nearest);
    D3D11_RASTERIZER_DESC rd={0};rd.FillMode=D3D11_FILL_SOLID;rd.CullMode=D3D11_CULL_NONE;rd.DepthClipEnable=TRUE;if (SUCCEEDED(hr)) hr=ID3D11Device_CreateRasterizerState(p->dev,&rd,&p->raster);
    D3D11_BLEND_DESC bl={0};D3D11_RENDER_TARGET_BLEND_DESC *rb=&bl.RenderTarget[0];rb->BlendEnable=TRUE;rb->SrcBlend=D3D11_BLEND_SRC_ALPHA;rb->DestBlend=D3D11_BLEND_INV_SRC_ALPHA;rb->BlendOp=D3D11_BLEND_OP_ADD;rb->SrcBlendAlpha=D3D11_BLEND_ONE;rb->DestBlendAlpha=D3D11_BLEND_INV_SRC_ALPHA;rb->BlendOpAlpha=D3D11_BLEND_OP_ADD;rb->RenderTargetWriteMask=D3D11_COLOR_WRITE_ENABLE_ALL;
    if (SUCCEEDED(hr)) hr=ID3D11Device_CreateBlendState(p->dev,&bl,&p->blend);
    uint8_t noise[4096];bp_ui_generate_blue_noise_64(noise);
    if (SUCCEEDED(hr)) hr=bp_rt(p,64,64,DXGI_FORMAT_R8_UNORM,D3D11_BIND_SHADER_RESOURCE,&p->noise,NULL,&p->noise_srv);
    if (SUCCEEDED(hr)) { D3D11_BOX box={0,0,0,64,64,1};ID3D11DeviceContext_UpdateSubresource(p->ctx,(ID3D11Resource*)p->noise,0,&box,noise,64,64*64); }
    if (SUCCEEDED(hr)) hr=bp_rt(p,1024,1024,DXGI_FORMAT_R8_UNORM,D3D11_BIND_RENDER_TARGET|D3D11_BIND_SHADER_RESOURCE,&p->atlas,&p->atlas_rt,&p->atlas_srv);
    if (SUCCEEDED(hr)) { float zero[4]={0,0,0,0};ID3D11DeviceContext_ClearRenderTargetView(p->ctx,p->atlas_rt,zero); }
    return bp_hr(hr);
}
static void bp_destroy(BpUiPresenter *p) {
    if (!p) return; if (p->hwnd && !DestroyWindow(p->hwnd)) { fprintf(stderr,"bloodpaper UI: DestroyWindow failed: %lu\n",(unsigned long)GetLastError());SetWindowLongPtrW(p->hwnd,GWLP_USERDATA,0); } if (p->waitable) CloseHandle(p->waitable);
    for (uint32_t i=0;i<=BP_UI_MAX_IMAGES;i++){REL(p->images[i].tex);REL(p->images[i].srv);} bp_dw_destroy(&p->dw);
    REL(p->back);REL(p->swap);REL(p->target);REL(p->target_rt);REL(p->target_srv);REL(p->ba);REL(p->ba_rt);REL(p->ba_srv);REL(p->bb);REL(p->bb_rt);REL(p->bb_srv);
    REL(p->noise);REL(p->noise_srv);REL(p->atlas);REL(p->atlas_rt);REL(p->atlas_srv);REL(p->ui_vs);REL(p->blur_vs);REL(p->ui_ps);REL(p->blur_ps);
    REL(p->frame_cb);REL(p->draw_cb);REL(p->lin);REL(p->nearest);REL(p->raster);REL(p->blend);REL(p->ctx);REL(p->dev);free(p);
}
static BpUiPresenter *bp_new(float scale) { BpUiPresenter *p=calloc(1,sizeof(*p));if(!p)return NULL;p->scale=scale>0?scale:1.0f;p->headless=true;if(bp_gpu_init(p)!=BP_UI_OK){bp_destroy(p);return NULL;}return p; }
static BpGlyph *bp_glyph(BpUiPresenter *p,uint32_t cp,uint16_t fid,int px) {
    uint32_t h=bp_ui_hash32(cp^(fid*2654435761u)^((uint32_t)px*2246822519u))&(GLYPH_SLOTS-1u);
    for(uint32_t n=0;n<GLYPH_SLOTS;n++){BpGlyph *g=&p->glyphs[(h+n)&(GLYPH_SLOTS-1u)];if(g->fid==fid&&g->px==(uint16_t)px&&g->cp==cp)return g;if(!g->cp){uint8_t pix[256*256];BpDwGlyph r;
        if(px<1)px=1;if(px>254)px=254;if(!bp_dw_rasterize(&p->dw,fid,cp,px,&r,pix))return NULL;
        if(r.w>1024||r.h>1024)return NULL;if(p->atlas_x+(UINT)r.w>1024u){p->atlas_x=0;p->atlas_y+=p->atlas_row+1u;p->atlas_row=0;}
        if(p->atlas_y+(UINT)r.h>1024u){memset(p->glyphs,0,sizeof(p->glyphs));p->atlas_x=p->atlas_y=p->atlas_row=0;float z[4]={0,0,0,0};ID3D11ShaderResourceView *null=NULL;ID3D11DeviceContext_PSSetShaderResources(p->ctx,3,1,&null);ID3D11DeviceContext_ClearRenderTargetView(p->ctx,p->atlas_rt,z);ID3D11DeviceContext_PSSetShaderResources(p->ctx,3,1,&p->atlas_srv);return bp_glyph(p,cp,fid,px);}
        r.x=(int)p->atlas_x;r.y=(int)p->atlas_y;if(r.w&&r.h){D3D11_BOX box={(UINT)r.x,(UINT)r.y,0,(UINT)(r.x+r.w),(UINT)(r.y+r.h),1};ID3D11DeviceContext_UpdateSubresource(p->ctx,(ID3D11Resource*)p->atlas,0,&box,pix,(UINT)r.w,(UINT)r.w*(UINT)r.h);}
        *g=(BpGlyph){cp,fid,(uint16_t)px,r.x,r.y,r.w,r.h,r.ax,r.ay,r.advance};p->atlas_x+=(UINT)r.w+1u;p->atlas_row=(UINT)(r.h> (int)p->atlas_row?r.h:(int)p->atlas_row);return g;}}
    memset(p->glyphs,0,sizeof(p->glyphs));p->atlas_x=p->atlas_y=p->atlas_row=0;return bp_glyph(p,cp,fid,px);
}
static BpUiErr bp_cb(BpUiPresenter *p,ID3D11Buffer *cb,const void *data,SIZE_T bytes) { D3D11_MAPPED_SUBRESOURCE m;HRESULT hr=ID3D11DeviceContext_Map(p->ctx,(ID3D11Resource*)cb,0,D3D11_MAP_WRITE_DISCARD,0,&m);if(FAILED(hr))return bp_hr(hr);memcpy(m.pData,data,bytes);ID3D11DeviceContext_Unmap(p->ctx,(ID3D11Resource*)cb,0);return BP_UI_OK; }
static BpUiErr bp_draw(BpUiPresenter *p,const BpDraw *d) { BpUiErr e=bp_cb(p,p->draw_cb,d,sizeof(*d));if(e==BP_UI_OK)ID3D11DeviceContext_Draw(p->ctx,6,0);return e; }
static BpUiErr bp_ui_state(BpUiPresenter *p,float scale) {
    float frame[4]={(float)p->width,(float)p->height,scale,0};BpUiErr e=bp_cb(p,p->frame_cb,frame,sizeof(frame));if(e)return e;D3D11_VIEWPORT vp={0,0,(float)p->width,(float)p->height,0,1};D3D11_RECT full={0,0,(LONG)p->width,(LONG)p->height};
    ID3D11DeviceContext_OMSetRenderTargets(p->ctx,1,&p->target_rt,NULL);ID3D11DeviceContext_RSSetViewports(p->ctx,1,&vp);ID3D11DeviceContext_RSSetState(p->ctx,p->raster);ID3D11DeviceContext_RSSetScissorRects(p->ctx,1,&full);
    ID3D11DeviceContext_IASetPrimitiveTopology(p->ctx,D3D11_PRIMITIVE_TOPOLOGY_TRIANGLELIST);ID3D11DeviceContext_VSSetShader(p->ctx,p->ui_vs,NULL,0);ID3D11DeviceContext_PSSetShader(p->ctx,p->ui_ps,NULL,0);
    ID3D11DeviceContext_VSSetConstantBuffers(p->ctx,0,1,&p->frame_cb);ID3D11DeviceContext_PSSetConstantBuffers(p->ctx,0,1,&p->frame_cb);ID3D11DeviceContext_VSSetConstantBuffers(p->ctx,1,1,&p->draw_cb);ID3D11DeviceContext_PSSetConstantBuffers(p->ctx,1,1,&p->draw_cb);
    ID3D11DeviceContext_PSSetShaderResources(p->ctx,0,1,&p->bb_srv);ID3D11DeviceContext_PSSetShaderResources(p->ctx,1,1,&p->noise_srv);ID3D11DeviceContext_PSSetShaderResources(p->ctx,3,1,&p->atlas_srv);
    ID3D11DeviceContext_PSSetSamplers(p->ctx,0,1,&p->lin);ID3D11DeviceContext_PSSetSamplers(p->ctx,1,1,&p->nearest);ID3D11DeviceContext_OMSetBlendState(p->ctx,p->blend,NULL,0xFFFFFFFFu);return BP_UI_OK;
}
static BpUiErr bp_blur(BpUiPresenter *p) {
    ID3D11ShaderResourceView *null=NULL;ID3D11DeviceContext_PSSetShaderResources(p->ctx,0,1,&null);ID3D11DeviceContext_VSSetShader(p->ctx,p->blur_vs,NULL,0);ID3D11DeviceContext_PSSetShader(p->ctx,p->blur_ps,NULL,0);ID3D11DeviceContext_OMSetBlendState(p->ctx,NULL,NULL,0xFFFFFFFFu);
    D3D11_RECT full={0,0,(LONG)p->width,(LONG)p->height};ID3D11DeviceContext_RSSetScissorRects(p->ctx,1,&full);
    UINT bw=p->width/4u>16u?p->width/4u:16u,bh=p->height/4u>16u?p->height/4u:16u;ID3D11RenderTargetView *rts[6]={p->ba_rt,p->bb_rt,p->ba_rt,p->bb_rt,p->ba_rt,p->bb_rt};ID3D11ShaderResourceView *srcs[6]={p->target_srv,p->ba_srv,p->bb_srv,p->ba_srv,p->bb_srv,p->ba_srv};
    for(UINT i=0;i<6;i++){float d[4]={i==0?1.0f/(float)p->width:1.0f/(float)bw,i==0?1.0f/(float)p->height:1.0f/(float)bh,i<3?0.0f:1.0f,0};BpUiErr e=bp_cb(p,p->draw_cb,d,sizeof(d));if(e)return e;D3D11_VIEWPORT vp={0,0,(float)bw,(float)bh,0,1};ID3D11DeviceContext_OMSetRenderTargets(p->ctx,1,&rts[i],NULL);ID3D11DeviceContext_RSSetViewports(p->ctx,1,&vp);ID3D11DeviceContext_PSSetShaderResources(p->ctx,0,1,&srcs[i]);ID3D11DeviceContext_PSSetSamplers(p->ctx,0,1,&p->lin);ID3D11DeviceContext_Draw(p->ctx,3,0);}
    ID3D11DeviceContext_PSSetShaderResources(p->ctx,0,1,&null);return BP_UI_OK;
}
static BpUiErr bp_text(BpUiPresenter *p,const BpUiCmd *c,const char *text,uint32_t tl,float scale) {
    if(!text||c->text_off>tl||c->text_len>tl-c->text_off||c->font_id>=BP_FONT_COUNT||!(c->p0>0))return BP_UI_ERR_INVALID_ARG;int px=(int)(c->p0*scale+0.5f);if(px<1)px=1;if(px>254)px=254;float spacing=c->p1*scale,line=bp_dw_line_height(&p->dw,c->font_id,c->p0)*scale,maxw=0,w=0;
    for(uint32_t j=0;j<c->text_len;){uint32_t pos=c->text_off+j,cp=bp_ui_utf8_decode(text,tl,&pos);j=pos-c->text_off;if(cp=='\n'){if(w>maxw)maxw=w;w=0;}else{BpGlyph *g=bp_glyph(p,cp,c->font_id,px);if(!g)return BP_UI_ERR_DEVICE;w+=g->adv+spacing;}}
    if(w>maxw)maxw=w;maxw=fmaxf(0,maxw-spacing);float pen_start=(c->flags&BP_UI_FLAG_TEXT_RIGHT)?(c->w*scale-maxw):(c->flags&BP_UI_FLAG_TEXT_CENTER)?((c->w*scale-maxw)*0.5f):0,pen=pen_start,baseline=c->y*scale+bp_dw_ascent(&p->dw,c->font_id,c->p0)*scale;
    for(uint32_t j=0;j<c->text_len;){uint32_t pos=c->text_off+j,cp=bp_ui_utf8_decode(text,tl,&pos);j=pos-c->text_off;if(cp=='\n'){pen=pen_start;baseline+=line;continue;}BpGlyph *g=bp_glyph(p,cp,c->font_id,px);if(!g)return BP_UI_ERR_DEVICE;if(g->w&&g->h){float inv=1.0f/1024.0f;BpDraw d={c->x*scale+pen+g->ax,baseline+g->ay,(float)g->w,(float)g->h,c->color.r,c->color.g,c->color.b,c->color.a,0,0,0,0,g->x*inv,g->y*inv,g->w*inv,g->h*inv,BP_UI_CMD_TEXT,0,0,0};BpUiErr e=bp_draw(p,&d);if(e)return e;}pen+=g->adv+spacing;}
    return BP_UI_OK;
}
static BpUiErr bp_render(BpUiPresenter *p,const BpUiCmd *cmds,uint32_t n,const char *text,uint32_t tl,float scale) {
    if((!cmds&&n)||(!text&&tl)||!(scale>0))return BP_UI_ERR_INVALID_ARG;if(n>BP_UI_MAX_CMDS||tl>BP_UI_MAX_TEXT_BYTES)return BP_UI_ERR_INVALID_ARG;BpUiErr e=bp_ensure(p,p->width,p->height);if(e)return e;p->scale=scale;
    float clear[4]={0,0,0,1};ID3D11DeviceContext_ClearRenderTargetView(p->ctx,p->target_rt,clear);e=bp_ui_state(p,scale);if(e)return e;D3D11_RECT clips[16],cur={0,0,(LONG)p->width,(LONG)p->height};uint32_t depth=0;
    for(uint32_t i=0;i<n;i++){const BpUiCmd *c=&cmds[i];if(c->kind==BP_UI_CMD_CLIP_PUSH){if(depth<16u){LONG x=(LONG)(c->x*scale),y=(LONG)(c->y*scale),r=x+(LONG)(c->w*scale),b=y+(LONG)(c->h*scale);if(x<0)x=0;if(y<0)y=0;if(r>(LONG)p->width)r=(LONG)p->width;if(b>(LONG)p->height)b=(LONG)p->height;D3D11_RECT q={x,y,r>x?r:x,b>y?b:y};clips[depth]=(D3D11_RECT){cur.left>q.left?cur.left:q.left,cur.top>q.top?cur.top:q.top,cur.right<q.right?cur.right:q.right,cur.bottom<q.bottom?cur.bottom:q.bottom};if(clips[depth].right<clips[depth].left)clips[depth].right=clips[depth].left;if(clips[depth].bottom<clips[depth].top)clips[depth].bottom=clips[depth].top;cur=clips[depth++];ID3D11DeviceContext_RSSetScissorRects(p->ctx,1,&cur);}continue;}
        if(c->kind==BP_UI_CMD_CLIP_POP){if(depth)depth--;cur=depth?clips[depth-1]:(D3D11_RECT){0,0,(LONG)p->width,(LONG)p->height};ID3D11DeviceContext_RSSetScissorRects(p->ctx,1,&cur);continue;}
        if(c->kind==BP_UI_CMD_BLUR_CAPTURE){e=bp_blur(p);if(e)return e;e=bp_ui_state(p,scale);if(e)return e;ID3D11DeviceContext_RSSetScissorRects(p->ctx,1,&cur);continue;}
        if(c->kind==BP_UI_CMD_TEXT){e=bp_text(p,c,text,tl,scale);if(e)return e;continue;}
        float x=c->x*scale,y=c->y*scale,w=c->w*scale,h=c->h*scale,sw=fmaxf(1.0f,roundf(c->p0*scale));if(c->kind==BP_UI_CMD_LINE){float x1=x+w,y1=y+h;x=fminf(x,x1)-sw*0.5f;y=fminf(y,y1)-sw*0.5f;w=fabsf(w)+sw;h=fabsf(h)+sw;}if(c->kind==BP_UI_CMD_GLASS){float pad=10.0f*scale;x-=pad;y-=pad-3.0f*scale;w+=pad*2.0f;h+=pad*2.0f;}
        BpDraw d={x,y,w,h,c->color.r,c->color.g,c->color.b,c->color.a,c->color2.r,c->color2.g,c->color2.b,c->color2.a,c->p0*scale,c->p1*scale,c->p2*scale,c->p3,c->kind,c->flags,0,0};
        if(c->kind==BP_UI_CMD_IMAGE){d.p0=c->p0;d.p1=c->p1;}if(c->kind==BP_UI_CMD_GLASS){d.p1=c->p1;d.p2=c->p2;}if(c->kind==BP_UI_CMD_SCRIM_BL){d.p1=c->p1;d.p3=c->p3;}
        if(c->kind==BP_UI_CMD_TICKS){float arm=fmaxf(1.0f,c->p0*scale),tk=fmaxf(1.0f,roundf(c->p1*scale)),tpad=ceilf(arm*0.5f+tk);d.x-=tpad;d.y-=tpad;d.w+=tpad*2.0f;d.h+=tpad*2.0f;d.p0=arm;d.p1=tk;d.p2=tpad;}
        if(c->kind==BP_UI_CMD_LINE){d.p0=sw;d.p1=c->p2*scale;}
        ID3D11ShaderResourceView *img=c->image_id&&c->image_id<=BP_UI_MAX_IMAGES?p->images[c->image_id].srv:p->bb_srv;ID3D11DeviceContext_PSSetShaderResources(p->ctx,2,1,&img);e=bp_draw(p,&d);if(e)return e;}
    ID3D11ShaderResourceView *null=NULL;ID3D11DeviceContext_PSSetShaderResources(p->ctx,0,1,&null);ID3D11DeviceContext_PSSetShaderResources(p->ctx,2,1,&null);return BP_UI_OK;
}
static HRESULT bp_swap_create(BpUiPresenter *p) {
    RECT r;GetClientRect(p->hwnd,&r);UINT w=(UINT)(r.right-r.left),h=(UINT)(r.bottom-r.top);IDXGIDevice *dx=NULL;IDXGIAdapter *ad=NULL;IDXGIFactory2 *fac=NULL;HRESULT hr=ID3D11Device_QueryInterface(p->dev,&BP_UI_IID_IDXGIDevice,(void**)&dx);
    if(SUCCEEDED(hr))hr=IDXGIDevice_GetParent(dx,&BP_UI_IID_IDXGIAdapter,(void**)&ad);if(SUCCEEDED(hr))hr=IDXGIAdapter_GetParent(ad,&BP_UI_IID_IDXGIFactory2,(void**)&fac);
    IDXGISwapChain1 *sc1=NULL;DXGI_SWAP_CHAIN_DESC1 d={w,h,DXGI_FORMAT_B8G8R8A8_UNORM,FALSE,{1,0},DXGI_USAGE_RENDER_TARGET_OUTPUT,2,DXGI_SCALING_STRETCH,DXGI_SWAP_EFFECT_FLIP_DISCARD,0,DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT};
    if(SUCCEEDED(hr))hr=IDXGIFactory2_CreateSwapChainForHwnd(fac,(IUnknown*)p->dev,p->hwnd,&d,NULL,NULL,&sc1);REL(fac);REL(ad);REL(dx);if(SUCCEEDED(hr))hr=IDXGISwapChain1_QueryInterface(sc1,&BP_UI_IID_IDXGISwapChain2,(void**)&p->swap);REL(sc1);if(FAILED(hr))return hr;
    p->waitable=IDXGISwapChain2_GetFrameLatencyWaitableObject(p->swap);if(!p->waitable)return E_FAIL;return IDXGISwapChain2_GetBuffer(p->swap,0,&BP_UI_IID_ID3D11Texture2D,(void**)&p->back);
}
static HRESULT bp_back_resize(BpUiPresenter *p,UINT w,UINT h) {
    DXGI_SWAP_CHAIN_DESC1 d;HRESULT hr=IDXGISwapChain2_GetDesc1(p->swap,&d);if(FAILED(hr))return hr;if(d.Width==w&&d.Height==h&&p->back)return S_OK;
    REL(p->back);hr=IDXGISwapChain2_ResizeBuffers(p->swap,0,w,h,DXGI_FORMAT_B8G8R8A8_UNORM,DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT);if(FAILED(hr))return hr;
    hr=IDXGISwapChain2_GetBuffer(p->swap,0,&BP_UI_IID_ID3D11Texture2D,(void**)&p->back);if(SUCCEEDED(hr))bp_account(p);return hr;
}
static LRESULT CALLBACK bp_wndproc(HWND hwnd,UINT msg,WPARAM wp,LPARAM lp) {
    BpUiPresenter *p=(BpUiPresenter*)GetWindowLongPtrW(hwnd,GWLP_USERDATA);if(msg==WM_NCCREATE){p=(BpUiPresenter*)((CREATESTRUCTW*)lp)->lpCreateParams;SetWindowLongPtrW(hwnd,GWLP_USERDATA,(LONG_PTR)p);}
    if(!p)return DefWindowProcW(hwnd,msg,wp,lp);float x=(float)GET_X_LPARAM(lp),y=(float)GET_Y_LPARAM(lp);
    switch(msg){case WM_MOUSEMOVE:bp_push(p,BP_EV_MOUSE_MOVE,0,x,y,x-p->last_x,y-p->last_y);p->last_x=(int32_t)x;p->last_y=(int32_t)y;return 0;
        case WM_LBUTTONDOWN:SetCapture(hwnd);bp_push(p,BP_EV_MOUSE_DOWN,0,x,y,0,0);return 0;case WM_LBUTTONUP:ReleaseCapture();bp_push(p,BP_EV_MOUSE_UP,0,x,y,0,0);return 0;
        case WM_MOUSEWHEEL:bp_push(p,BP_EV_SCROLL,0,x,y,0,(float)GET_WHEEL_DELTA_WPARAM(wp)/120.0f);return 0;
        case WM_KEYDOWN:{uint32_t k=BP_KEY_NONE;switch(wp){case VK_ESCAPE:k=BP_KEY_ESCAPE;break;case VK_RETURN:k=BP_KEY_ENTER;break;case VK_TAB:k=BP_KEY_TAB;break;case VK_BACK:k=BP_KEY_BACKSP;break;case VK_UP:k=BP_KEY_UP;break;case VK_DOWN:k=BP_KEY_DOWN;break;case VK_LEFT:k=BP_KEY_LEFT;break;case VK_RIGHT:k=BP_KEY_RIGHT;break;case VK_SPACE:k=BP_KEY_SPACE;break;}bp_push(p,BP_EV_KEY_DOWN,k,0,0,0,0);return 0;}
        case WM_CHAR:bp_char(p,(WCHAR)wp);return 0;case WM_SIZE:if(wp!=SIZE_MINIMIZED)bp_push(p,BP_EV_RESIZE,0,0,0,0,0);return 0;
        case WM_ERASEBKGND:return 1;
        case WM_CLOSE:bp_push(p,BP_EV_CLOSE,0,0,0,0,0);return 0;case WM_DESTROY:if(p->hwnd==hwnd)p->hwnd=NULL;return 0;
        case WM_DROPFILES:{HDROP drop=(HDROP)wp;UINT count=DragQueryFileW(drop,0xFFFFFFFFu,NULL,0);for(UINT i=0;i<count&&p->drop_count<BP_UI_MAX_DROP_PATHS;i++){UINT n=DragQueryFileW(drop,i,NULL,0);WCHAR *wide=(WCHAR*)malloc(((size_t)n+1u)*sizeof(WCHAR));if(!wide){fprintf(stderr,"bloodpaper UI: drop path OOM\n");break;}if(DragQueryFileW(drop,i,wide,n+1u)==n){int need=WideCharToMultiByte(CP_UTF8,0,wide,-1,NULL,0,NULL,NULL);char path[BP_UI_DROP_PATH_CAP];if(need>0&&(UINT)need<BP_UI_DROP_PATH_CAP&&WideCharToMultiByte(CP_UTF8,0,wide,-1,path,BP_UI_DROP_PATH_CAP,NULL,NULL)==need)memcpy(p->drops[p->drop_count++],path,(size_t)need);else fprintf(stderr,"bloodpaper UI: dropped path conversion failed or exceeds %u bytes\n",BP_UI_DROP_PATH_CAP);}free(wide);}DragFinish(drop);if(p->drop_count)bp_push(p,BP_EV_DROP_FILES,0,0,0,0,0);return 0;}}
    return DefWindowProcW(hwnd,msg,wp,lp);
}
BpUiPresenter *bp_ui_presenter_create_headless(uint32_t width_px,uint32_t height_px,float scale) { BpUiPresenter *p=bp_new(scale);if(!p)return NULL;if(bp_ensure(p,width_px,height_px)!=BP_UI_OK){bp_destroy(p);return NULL;}return p; }
BpUiPresenter *bp_ui_presenter_create_window(uint32_t width_pt,uint32_t height_pt,const char *title) {
    if(!width_pt||!height_pt||width_pt>16384u||height_pt>16384u)return NULL;BpUiPresenter *p=bp_new(1);if(!p)return NULL;p->headless=false;WNDCLASSEXW wc={0};wc.cbSize=sizeof(wc);wc.lpfnWndProc=bp_wndproc;wc.hInstance=GetModuleHandleW(NULL);wc.lpszClassName=L"BloodpaperUiWindow";if(!RegisterClassExW(&wc)&&GetLastError()!=ERROR_CLASS_ALREADY_EXISTS){bp_destroy(p);return NULL;}
    RECT r={0,0,(LONG)width_pt,(LONG)height_pt};AdjustWindowRectEx(&r,WS_OVERLAPPEDWINDOW,FALSE,0);int wchar_title=title?MultiByteToWideChar(CP_UTF8,0,title,-1,NULL,0):0;WCHAR *wide=title?(WCHAR*)malloc((size_t)wchar_title*sizeof(WCHAR)):NULL;if(title&&(!wide||!MultiByteToWideChar(CP_UTF8,0,title,-1,wide,wchar_title))){free(wide);bp_destroy(p);return NULL;}
    p->hwnd=CreateWindowExW(0,wc.lpszClassName,wide?wide:L"Bloodpaper",WS_OVERLAPPEDWINDOW,CW_USEDEFAULT,CW_USEDEFAULT,r.right-r.left,r.bottom-r.top,NULL,NULL,wc.hInstance,p);free(wide);if(!p->hwnd){bp_destroy(p);return NULL;}
    p->scale=(float)GetDpiForWindow(p->hwnd)/96.0f;if(FAILED(bp_swap_create(p))){fprintf(stderr,"bloodpaper UI: swapchain creation failed\n");bp_destroy(p);return NULL;}GetClientRect(p->hwnd,&r);if(bp_ensure(p,(UINT)(r.right-r.left),(UINT)(r.bottom-r.top))!=BP_UI_OK){bp_destroy(p);return NULL;}DragAcceptFiles(p->hwnd,TRUE);ShowWindow(p->hwnd,SW_SHOWNORMAL);return p;
}
void bp_ui_presenter_destroy(BpUiPresenter *p) { bp_destroy(p); }
BpUiErr bp_ui_presenter_upload_image(BpUiPresenter *p,uint32_t image_id,const uint8_t *rgba,uint32_t width,uint32_t height) {
    if(!p||!rgba||!image_id||image_id>BP_UI_MAX_IMAGES||!width||!height||width>16384u||height>16384u||(uint64_t)width*height>16777216u)return BP_UI_ERR_INVALID_ARG;
    if(p->images[image_id].tex&&p->images[image_id].w==width&&p->images[image_id].h==height){D3D11_BOX box={0,0,0,width,height,1};ID3D11DeviceContext_UpdateSubresource(p->ctx,(ID3D11Resource*)p->images[image_id].tex,0,&box,rgba,width*4u,width*4u*height);return BP_UI_OK;}
    D3D11_TEXTURE2D_DESC d={width,height,1,1,DXGI_FORMAT_R8G8B8A8_UNORM,{1,0},D3D11_USAGE_DEFAULT,D3D11_BIND_SHADER_RESOURCE,0,0};D3D11_SUBRESOURCE_DATA init={rgba,width*4u,width*4u*height};ID3D11Texture2D *tex=NULL;ID3D11ShaderResourceView *srv=NULL;
    HRESULT hr=ID3D11Device_CreateTexture2D(p->dev,&d,&init,&tex);if(SUCCEEDED(hr))hr=ID3D11Device_CreateShaderResourceView(p->dev,(ID3D11Resource*)tex,NULL,&srv);if(FAILED(hr)){REL(tex);REL(srv);return bp_hr(hr);}
    REL(p->images[image_id].tex);REL(p->images[image_id].srv);p->images[image_id]=(BpImage){tex,srv,width,height};bp_account(p);return BP_UI_OK;
}
void bp_ui_presenter_free_image(BpUiPresenter *p,uint32_t image_id) { if(!p||!image_id||image_id>BP_UI_MAX_IMAGES)return;REL(p->images[image_id].tex);REL(p->images[image_id].srv);memset(&p->images[image_id],0,sizeof(p->images[image_id]));bp_account(p); }
void bp_ui_presenter_measure_text(BpUiPresenter *p,const char *utf8,uint32_t len,uint16_t font_id,float font_size,float letter_spacing,float *out_w,float *out_h) {
    if(!out_w||!out_h)return;*out_w=*out_h=0;if(!p||font_id>=BP_FONT_COUNT||(!utf8&&len)||!(font_size>0))return;float maxw=0,w=0;uint32_t lines=1;
    for(uint32_t off=0;off<len;){uint32_t pos=off,cp=bp_ui_utf8_decode(utf8,len,&pos);off=pos;if(cp=='\n'){if(w>maxw)maxw=w;w=0;lines++;}else w+=bp_dw_advance(&p->dw,font_id,cp,font_size*p->scale)/p->scale+letter_spacing;}if(w>maxw)maxw=w;*out_w=fmaxf(0,maxw-letter_spacing);*out_h=bp_dw_line_height(&p->dw,font_id,font_size)*(float)lines;
}
static BpUiErr bp_png(const uint8_t *rgba,UINT w,UINT h,const char *path) {
    HRESULT ci=CoInitializeEx(NULL,COINIT_MULTITHREADED);bool uninit=SUCCEEDED(ci);if(FAILED(ci)&&ci!=RPC_E_CHANGED_MODE)return BP_UI_ERR_IO;IWICImagingFactory *fac=NULL;IStream *mem=NULL;IWICBitmapEncoder *enc=NULL;IWICBitmapFrameEncode *fr=NULL;BpUiErr err=BP_UI_ERR_IO;HRESULT hr=CoCreateInstance(&CLSID_WICImagingFactory,NULL,CLSCTX_INPROC_SERVER,&IID_IWICImagingFactory,(void**)&fac);
    if(SUCCEEDED(hr))hr=CreateStreamOnHGlobal(NULL,TRUE,&mem);if(SUCCEEDED(hr))hr=IWICImagingFactory_CreateEncoder(fac,&GUID_ContainerFormatPng,NULL,&enc);if(SUCCEEDED(hr))hr=IWICBitmapEncoder_Initialize(enc,mem,WICBitmapEncoderNoCache);if(SUCCEEDED(hr))hr=IWICBitmapEncoder_CreateNewFrame(enc,&fr,NULL);if(SUCCEEDED(hr))hr=IWICBitmapFrameEncode_Initialize(fr,NULL);if(SUCCEEDED(hr))hr=IWICBitmapFrameEncode_SetSize(fr,w,h);WICPixelFormatGUID pf=GUID_WICPixelFormat32bppRGBA;if(SUCCEEDED(hr))hr=IWICBitmapFrameEncode_SetPixelFormat(fr,&pf);
    uint8_t *conv=NULL;const uint8_t *src=rgba;if(SUCCEEDED(hr)&&IsEqualGUID(&pf,&GUID_WICPixelFormat32bppRGBA)){size_t bytes=(size_t)w*h*4u;conv=(uint8_t*)malloc(bytes);if(!conv)hr=E_OUTOFMEMORY;else{for(size_t i=0;i<bytes;i+=4u){conv[i]=rgba[i+2];conv[i+1]=rgba[i+1];conv[i+2]=rgba[i];conv[i+3]=rgba[i+3];}src=conv;}}else if(SUCCEEDED(hr)&&!IsEqualGUID(&pf,&GUID_WICPixelFormat32bppBGRA))hr=E_INVALIDARG;
    if(SUCCEEDED(hr))hr=IWICBitmapFrameEncode_WritePixels(fr,h,w*4u,w*h*4u,(BYTE*)src);free(conv);if(SUCCEEDED(hr))hr=IWICBitmapFrameEncode_Commit(fr);if(SUCCEEDED(hr))hr=IWICBitmapEncoder_Commit(enc);
    STATSTG st={0};HGLOBAL hg=NULL;if(SUCCEEDED(hr))hr=IStream_Stat(mem,&st,STATFLAG_NONAME);if(SUCCEEDED(hr))hr=GetHGlobalFromStream(mem,&hg);int wn=MultiByteToWideChar(CP_UTF8,0,path,-1,NULL,0);WCHAR *final=wn>0?(WCHAR*)malloc((size_t)wn*sizeof(WCHAR)):NULL,*tmp=NULL;if(wn>0&&final&&!MultiByteToWideChar(CP_UTF8,0,path,-1,final,wn)){free(final);final=NULL;}if(final){size_t n=wcslen(final);tmp=(WCHAR*)malloc((n+64u)*sizeof(WCHAR));if(tmp&&swprintf(tmp,n+64u,L"%s.%lu.%ld.tmp",final,(unsigned long)GetCurrentProcessId(),InterlockedIncrement(&g_png_seq))<0){free(tmp);tmp=NULL;}}
    if(SUCCEEDED(hr)&&hg&&tmp&&st.cbSize.QuadPart>0&&st.cbSize.QuadPart<=256ULL*1024ULL*1024ULL){HANDLE file=CreateFileW(tmp,GENERIC_WRITE,0,NULL,CREATE_NEW,FILE_ATTRIBUTE_TEMPORARY|FILE_FLAG_WRITE_THROUGH,NULL);void *ptr=file!=INVALID_HANDLE_VALUE?GlobalLock(hg):NULL;bool ok=ptr!=NULL;DWORD total=(DWORD)st.cbSize.QuadPart,off=0;while(ok&&off<total){DWORD wrote=0;ok=WriteFile(file,(const uint8_t*)ptr+off,total-off,&wrote,NULL)&&wrote>0;off+=wrote;}if(ptr)GlobalUnlock(hg);if(file!=INVALID_HANDLE_VALUE)CloseHandle(file);if(ok&&MoveFileExW(tmp,final,MOVEFILE_REPLACE_EXISTING|MOVEFILE_WRITE_THROUGH))err=BP_UI_OK;else DeleteFileW(tmp);}else if(tmp)DeleteFileW(tmp);
    free(tmp);free(final);REL(fr);REL(enc);REL(mem);REL(fac);if(uninit)CoUninitialize();return err;
}
BpUiErr bp_ui_presenter_render_headless_png(BpUiPresenter *p,const BpUiCmd *cmds,uint32_t cmd_count,const char *text_buf,uint32_t text_len,uint32_t width_px,uint32_t height_px,float scale,const char *out_png_path) {
    if(!p||!out_png_path||!*out_png_path)return BP_UI_ERR_INVALID_ARG;if(p->hwnd)return BP_UI_ERR_UNSUPPORTED;BpUiErr e=bp_ensure(p,width_px,height_px);if(e)return e;e=bp_render(p,cmds,cmd_count,text_buf,text_len,scale);if(e)return e;D3D11_TEXTURE2D_DESC d={width_px,height_px,1,1,DXGI_FORMAT_B8G8R8A8_UNORM,{1,0},D3D11_USAGE_STAGING,0,D3D11_CPU_ACCESS_READ,0};ID3D11Texture2D *staging=NULL;HRESULT hr=ID3D11Device_CreateTexture2D(p->dev,&d,NULL,&staging);if(FAILED(hr))return bp_hr(hr);ID3D11DeviceContext_CopyResource(p->ctx,(ID3D11Resource*)staging,(ID3D11Resource*)p->target);D3D11_MAPPED_SUBRESOURCE m;hr=ID3D11DeviceContext_Map(p->ctx,(ID3D11Resource*)staging,0,D3D11_MAP_READ,0,&m);if(FAILED(hr)){REL(staging);return bp_hr(hr);}size_t row=(size_t)width_px*4u;uint8_t *rgba=(uint8_t*)malloc(row*height_px);if(!rgba){ID3D11DeviceContext_Unmap(p->ctx,(ID3D11Resource*)staging,0);REL(staging);return BP_UI_ERR_OOM;}for(UINT y=0;y<height_px;y++)memcpy(rgba+(size_t)y*row,(uint8_t*)m.pData+(size_t)y*m.RowPitch,row);ID3D11DeviceContext_Unmap(p->ctx,(ID3D11Resource*)staging,0);REL(staging);e=bp_png(rgba,width_px,height_px,out_png_path);free(rgba);return e;
}
BpUiErr bp_ui_presenter_present(BpUiPresenter *p,const BpUiCmd *cmds,uint32_t cmd_count,const char *text_buf,uint32_t text_len,float scale) {
    if(!p||!p->hwnd||!p->swap)return BP_UI_ERR_UNSUPPORTED;RECT r;GetClientRect(p->hwnd,&r);UINT w=(UINT)(r.right-r.left),h=(UINT)(r.bottom-r.top);if(!w||!h)return BP_UI_OK;if(FAILED(bp_back_resize(p,w,h)))return BP_UI_ERR_DEVICE;BpUiErr e=bp_ensure(p,w,h);if(e)return e;bp_account(p);if(WaitForSingleObjectEx(p->waitable,1000,FALSE)!=WAIT_OBJECT_0)return BP_UI_ERR_DEVICE;e=bp_render(p,cmds,cmd_count,text_buf,text_len,scale);if(e)return e;ID3D11DeviceContext_CopyResource(p->ctx,(ID3D11Resource*)p->back,(ID3D11Resource*)p->target);HRESULT hr=IDXGISwapChain2_Present(p->swap,0,0);return bp_hr(hr);
}
uint32_t bp_ui_presenter_poll_events(BpUiPresenter *p,BpUiEvent *out,uint32_t cap) {
    if(!p||!out||!cap)return 0;
    if(p->hwnd){MSG msg;while(PeekMessageW(&msg,NULL,0,0,PM_REMOVE)){if(msg.message==WM_QUIT)bp_push(p,BP_EV_CLOSE,0,0,0,0,0);else{TranslateMessage(&msg);DispatchMessageW(&msg);}}}
    uint32_t n=p->ev_count<cap?p->ev_count:cap;for(uint32_t i=0;i<n;i++)out[i]=p->events[(p->ev_head+i)%EV_SLOTS];p->ev_head=(p->ev_head+n)%EV_SLOTS;p->ev_count-=n;return n;
}
uint32_t bp_ui_presenter_take_dropped_path(BpUiPresenter *p,char *out_buf,uint32_t cap) { if(!p||!out_buf||!cap||!p->drop_count)return 0;size_t n=strlen(p->drops[0]);if(n>=cap)n=cap-1;memcpy(out_buf,p->drops[0],n);out_buf[n]=0;for(uint32_t i=1;i<p->drop_count;i++)memcpy(p->drops[i-1],p->drops[i],BP_UI_DROP_PATH_CAP);p->drop_count--;return (uint32_t)n; }
void bp_ui_presenter_window_size(BpUiPresenter *p,uint32_t *out_w_pt,uint32_t *out_h_pt,float *out_scale) { if(!p)return;if(out_w_pt)*out_w_pt=p->hwnd?(uint32_t)(p->width/(p->scale>0?p->scale:1)):p->width;if(out_h_pt)*out_h_pt=p->hwnd?(uint32_t)(p->height/(p->scale>0?p->scale:1)):p->height;if(out_scale)*out_scale=p->hwnd?(float)GetDpiForWindow(p->hwnd)/96.0f:p->scale; }
uint64_t bp_ui_presenter_gpu_bytes(BpUiPresenter *p) { return p?p->bytes:0; }
bool bp_ui_presenter_prefers_reduced_motion(void) { BOOL anim=TRUE;if(!SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION,0,&anim,0)){fprintf(stderr,"bloodpaper UI: reduced-motion query failed: %lu\n",(unsigned long)GetLastError());return false;}return !anim; }
void bp_ui_presenter_set_title(BpUiPresenter *p,const char *title) { if(!p||!p->hwnd)return;const char *value=title?title:"Bloodpaper";int n=MultiByteToWideChar(CP_UTF8,0,value,-1,NULL,0);WCHAR *wide=n>0?(WCHAR*)malloc((size_t)n*sizeof(WCHAR)):NULL;if(wide){if(MultiByteToWideChar(CP_UTF8,0,value,-1,wide,n))SetWindowTextW(p->hwnd,wide);free(wide);} }
