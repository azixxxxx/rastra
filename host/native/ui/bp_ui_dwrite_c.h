#ifndef RASTRA_UI_DWRITE_C_H
#define RASTRA_UI_DWRITE_C_H

// Pure ISO C11 DirectWrite COM ABI (dwrite.h / dwrite_3.h are C++-only in Windows SDK).
// Slot indices verified against Microsoft Win32Metadata dwrite.h; IUnknown is slots 0..2.
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <unknwn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>
#include "bp_ui.h"

typedef enum BpDwFactoryType {
    BP_DW_FACTORY_SHARED = 0,
    BP_DW_FACTORY_ISOLATED = 1
} BpDwFactoryType;

typedef enum BpDwFontWeight {
    BP_DW_WEIGHT_NORMAL = 400,
    BP_DW_WEIGHT_MEDIUM = 500,
    BP_DW_WEIGHT_SEMI_BOLD = 600,
    BP_DW_WEIGHT_BOLD = 700
} BpDwFontWeight;

typedef enum BpDwFontStretch { BP_DW_STRETCH_NORMAL = 5 } BpDwFontStretch;
typedef enum BpDwFontStyle { BP_DW_STYLE_NORMAL = 0 } BpDwFontStyle;
typedef enum BpDwRenderingMode { BP_DW_RENDER_NATURAL_SYMMETRIC = 5 } BpDwRenderingMode;
typedef enum BpDwMeasuringMode { BP_DW_MEASURE_NATURAL = 0 } BpDwMeasuringMode;
typedef enum BpDwTextureType {
    BP_DW_TEXTURE_ALIASED_1x1 = 0,
    BP_DW_TEXTURE_CLEARTYPE_3x1 = 1
} BpDwTextureType;

typedef struct BpDwFontMetrics {
    UINT16 designUnitsPerEm;
    UINT16 ascent;
    UINT16 descent;
    INT16  lineGap;
    UINT16 capHeight;
    UINT16 xHeight;
    INT16  underlinePosition;
    UINT16 underlineThickness;
    INT16  strikethroughPosition;
    UINT16 strikethroughThickness;
} BpDwFontMetrics;

typedef struct BpDwGlyphMetrics {
    INT32  leftSideBearing;
    UINT32 advanceWidth;
    INT32  rightSideBearing;
    INT32  topSideBearing;
    UINT32 advanceHeight;
    INT32  bottomSideBearing;
    INT32  verticalOriginY;
} BpDwGlyphMetrics;

typedef struct BpDwGlyphOffset { FLOAT advanceOffset; FLOAT ascenderOffset; } BpDwGlyphOffset;
typedef struct BpDwMatrix { FLOAT m11, m12, m21, m22, dx, dy; } BpDwMatrix;

typedef struct BpDwFontCollection BpDwFontCollection;
typedef struct BpDwFontFamily BpDwFontFamily;
typedef struct BpDwFont BpDwFont;
typedef struct BpDwFontFace BpDwFontFace;
typedef struct BpDwGlyphRunAnalysis BpDwGlyphRunAnalysis;
typedef struct BpDwFactory BpDwFactory;

typedef struct BpDwGlyphRun {
    BpDwFontFace *fontFace;
    FLOAT fontEmSize;
    UINT32 glyphCount;
    const UINT16 *glyphIndices;
    const FLOAT *glyphAdvances;
    const BpDwGlyphOffset *glyphOffsets;
    BOOL isSideways;
    UINT32 bidiLevel;
} BpDwGlyphRun;

typedef struct BpDwGlyphRunAnalysisVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwGlyphRunAnalysis *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwGlyphRunAnalysis *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwGlyphRunAnalysis *);                             // 2
    HRESULT (STDMETHODCALLTYPE *GetAlphaTextureBounds)(BpDwGlyphRunAnalysis *, BpDwTextureType, RECT *); // 3
    HRESULT (STDMETHODCALLTYPE *CreateAlphaTexture)(BpDwGlyphRunAnalysis *, BpDwTextureType, const RECT *, BYTE *, UINT32); // 4
    void *GetAlphaBlendParams;                                                              // 5
} BpDwGlyphRunAnalysisVtbl;
struct BpDwGlyphRunAnalysis { const BpDwGlyphRunAnalysisVtbl *lpVtbl; };

typedef struct BpDwFontCollectionVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFontCollection *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFontCollection *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFontCollection *);                             // 2
    UINT32 (STDMETHODCALLTYPE *GetFontFamilyCount)(BpDwFontCollection *);                 // 3
    HRESULT (STDMETHODCALLTYPE *GetFontFamily)(BpDwFontCollection *, UINT32, BpDwFontFamily **); // 4
    HRESULT (STDMETHODCALLTYPE *FindFamilyName)(BpDwFontCollection *, const WCHAR *, UINT32 *, BOOL *); // 5
    void *GetFontFromFontFace;                                                            // 6
} BpDwFontCollectionVtbl;
struct BpDwFontCollection { const BpDwFontCollectionVtbl *lpVtbl; };

typedef struct BpDwFontFamilyVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFontFamily *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFontFamily *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFontFamily *);                             // 2
    void *GetFontCollection;                                                          // 3
    void *GetFontCount;                                                               // 4
    void *GetFont;                                                                    // 5
    void *GetFamilyNames;                                                             // 6
    HRESULT (STDMETHODCALLTYPE *GetFirstMatchingFont)(BpDwFontFamily *, BpDwFontWeight, BpDwFontStretch, BpDwFontStyle, BpDwFont **); // 7
    void *GetMatchingFonts;                                                           // 8
} BpDwFontFamilyVtbl;
struct BpDwFontFamily { const BpDwFontFamilyVtbl *lpVtbl; };

typedef struct BpDwFontVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFont *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFont *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFont *);                             // 2
    void *slot3_to_12[10];                                                      // 3..12
    HRESULT (STDMETHODCALLTYPE *CreateFontFace)(BpDwFont *, BpDwFontFace **);  // 13
} BpDwFontVtbl;
struct BpDwFont { const BpDwFontVtbl *lpVtbl; };

typedef struct BpDwFontFaceVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFontFace *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFontFace *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFontFace *);                             // 2
    void *slot3_to_7[5];                                                            // 3..7
    void (STDMETHODCALLTYPE *GetMetrics)(BpDwFontFace *, BpDwFontMetrics *);        // 8
    UINT16 (STDMETHODCALLTYPE *GetGlyphCount)(BpDwFontFace *);                      // 9
    HRESULT (STDMETHODCALLTYPE *GetDesignGlyphMetrics)(BpDwFontFace *, const UINT16 *, UINT32, BpDwGlyphMetrics *, BOOL); // 10
    HRESULT (STDMETHODCALLTYPE *GetGlyphIndices)(BpDwFontFace *, const UINT32 *, UINT32, UINT16 *); // 11
} BpDwFontFaceVtbl;
struct BpDwFontFace { const BpDwFontFaceVtbl *lpVtbl; };

typedef struct BpDwFactoryVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFactory *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFactory *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFactory *);                             // 2
    HRESULT (STDMETHODCALLTYPE *GetSystemFontCollection)(BpDwFactory *, BpDwFontCollection **, BOOL); // 3
    void *slot4_to_22[19];                                                         // 4..22
    HRESULT (STDMETHODCALLTYPE *CreateGlyphRunAnalysis)(
        BpDwFactory *, const BpDwGlyphRun *, FLOAT, const BpDwMatrix *, BpDwRenderingMode,
        BpDwMeasuringMode, FLOAT, FLOAT, BpDwGlyphRunAnalysis **); // 23
} BpDwFactoryVtbl;
struct BpDwFactory { const BpDwFactoryVtbl *lpVtbl; };

STDAPI DWriteCreateFactory(BpDwFactoryType factoryType, REFIID iid, IUnknown **factory);
bool bp_ui_win_dll_ready(const wchar_t *name);

static const IID BP_UI_IID_IDWriteFactory = {
    0xb859ee5au, 0xd838u, 0x4b5bu, { 0xa2u, 0xe8u, 0x1au, 0xdcu, 0x7du, 0x93u, 0xdbu, 0x48u }
};

typedef struct BpDwGlyph { int x, y, w, h; float ax, ay, advance; } BpDwGlyph;
typedef struct BpDwSystem {
    BpDwFactory *factory; BpDwFontCollection *collection;
    BpDwFontFace *face[BP_FONT_COUNT]; BpDwFontMetrics metrics[BP_FONT_COUNT];
    BpDwFontFace *symbol_face; BpDwFontMetrics symbol_metrics;
    bool gdi_fallback;
} BpDwSystem;

static inline BpDwFontWeight bp_dw_weight(uint16_t id) {
    return id == BP_FONT_SANS_BOLD ? BP_DW_WEIGHT_BOLD :
        id == BP_FONT_SANS_SEMI || id == BP_FONT_MONO_SEMI ? BP_DW_WEIGHT_SEMI_BOLD :
        id == BP_FONT_SANS_MED ? BP_DW_WEIGHT_MEDIUM : BP_DW_WEIGHT_NORMAL;
}
static inline const WCHAR *bp_dw_family(uint16_t id, int candidate) {
    if (id >= BP_FONT_MONO_REG) return candidate ? L"Consolas" : L"Cascadia Mono";
    return candidate ? L"Segoe UI" : L"Segoe UI Variable";
}
static inline HFONT bp_dw_gdi_font(uint16_t id, int px) {
    int weight = bp_dw_weight(id) >= BP_DW_WEIGHT_BOLD ? FW_BOLD :
        bp_dw_weight(id) >= BP_DW_WEIGHT_SEMI_BOLD ? FW_SEMIBOLD : FW_NORMAL;
    return CreateFontW(-px, 0, 0, 0, weight, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
        bp_dw_family(id, 1));
}
static inline void bp_dw_destroy(BpDwSystem *s) {
    for (int i = 0; i < BP_FONT_COUNT; ++i) if (s->face[i]) IUnknown_Release((IUnknown *)s->face[i]);
    if (s->symbol_face) IUnknown_Release((IUnknown *)s->symbol_face);
    if (s->collection) IUnknown_Release((IUnknown *)s->collection);
    if (s->factory) IUnknown_Release((IUnknown *)s->factory);
    memset(s, 0, sizeof(*s));
}
static inline void bp_dw_load_face(BpDwFontCollection *col, const WCHAR *name, BpDwFontWeight wt, BpDwFontFace **out_face, BpDwFontMetrics *out_m) {
    *out_face = NULL;
    BpDwFontFamily *family = NULL; BpDwFont *font = NULL; UINT32 index = 0; BOOL exists = FALSE;
    HRESULT hr = col->lpVtbl->FindFamilyName(col, name, &index, &exists);
    if (SUCCEEDED(hr) && exists) hr = col->lpVtbl->GetFontFamily(col, index, &family);
    if (SUCCEEDED(hr) && family) hr = family->lpVtbl->GetFirstMatchingFont(family, wt, BP_DW_STRETCH_NORMAL, BP_DW_STYLE_NORMAL, &font);
    if (SUCCEEDED(hr) && font) hr = font->lpVtbl->CreateFontFace(font, out_face);
    if (font) IUnknown_Release((IUnknown *)font);
    if (family) IUnknown_Release((IUnknown *)family);
    if (SUCCEEDED(hr) && *out_face) (*out_face)->lpVtbl->GetMetrics(*out_face, out_m);
}
static inline HRESULT bp_dw_init(BpDwSystem *s) {
    memset(s, 0, sizeof(*s));
    if (!bp_ui_win_dll_ready(L"dwrite.dll")) { s->gdi_fallback = true; return S_OK; }
    HRESULT hr = DWriteCreateFactory(BP_DW_FACTORY_SHARED, &BP_UI_IID_IDWriteFactory, (IUnknown **)&s->factory);
    if (SUCCEEDED(hr) && s->factory) hr = s->factory->lpVtbl->GetSystemFontCollection(s->factory, &s->collection, FALSE);
    for (int id = 0; SUCCEEDED(hr) && id < BP_FONT_COUNT; ++id) {
        for (int candidate = 0; !s->face[id] && candidate < 2; ++candidate) {
            bp_dw_load_face(s->collection, bp_dw_family((uint16_t)id, candidate), bp_dw_weight((uint16_t)id), &s->face[id], &s->metrics[id]);
        }
        if (!s->face[id]) hr = E_FAIL;
    }
    if (SUCCEEDED(hr) && s->collection) {
        bp_dw_load_face(s->collection, L"Segoe UI Symbol", BP_DW_WEIGHT_NORMAL, &s->symbol_face, &s->symbol_metrics);
        if (!s->symbol_face) bp_dw_load_face(s->collection, L"Arial", BP_DW_WEIGHT_NORMAL, &s->symbol_face, &s->symbol_metrics);
    }
    if (FAILED(hr)) { bp_dw_destroy(s); s->gdi_fallback = true; return S_OK; }
    return S_OK;
}
static inline bool bp_dw_resolve_glyph(BpDwSystem *s, uint16_t id, uint32_t cp, BpDwFontFace **out_face, const BpDwFontMetrics **out_m, UINT16 *out_glyph) {
    BpDwFontFace *face = s->face[id];
    const BpDwFontMetrics *m = &s->metrics[id];
    if (!face || !m->designUnitsPerEm) return false;
    UINT16 glyph = 0;
    UINT32 ucp = cp == '\t' ? ' ' : cp;
    if (FAILED(face->lpVtbl->GetGlyphIndices(face, &ucp, 1, &glyph))) return false;
    if (!glyph && cp != ' ' && cp != '\t') {
        if (s->symbol_face && s->symbol_metrics.designUnitsPerEm) {
            UINT16 sg = 0;
            if (SUCCEEDED(s->symbol_face->lpVtbl->GetGlyphIndices(s->symbol_face, &ucp, 1, &sg)) && sg) {
                *out_face = s->symbol_face; *out_m = &s->symbol_metrics; *out_glyph = sg; return true;
            }
        }
        ucp = '?';
        if (FAILED(face->lpVtbl->GetGlyphIndices(face, &ucp, 1, &glyph))) return false;
    }
    *out_face = face; *out_m = m; *out_glyph = glyph; return true;
}
static inline float bp_dw_advance(BpDwSystem *s, uint16_t id, uint32_t cp, float px) {
    BpDwFontFace *face = NULL; const BpDwFontMetrics *m = NULL; UINT16 glyph = 0;
    if (bp_dw_resolve_glyph(s, id, cp, &face, &m, &glyph)) {
        BpDwGlyphMetrics gm = {0};
        if (FAILED(face->lpVtbl->GetDesignGlyphMetrics(face, &glyph, 1, &gm, FALSE))) return 0;
        return (float)gm.advanceWidth * px / (float)m->designUnitsPerEm;
    }
    HDC dc = GetDC(NULL); if (!dc) return 0;
    HFONT font = bp_dw_gdi_font(id, (int)(px + 0.5f)); if (!font) { ReleaseDC(NULL, dc); return 0; }
    HFONT old = (HFONT)SelectObject(dc, font); if (!old || old == HGDI_ERROR) { DeleteObject(font); ReleaseDC(NULL, dc); return 0; }
    WCHAR ch = cp <= 0xFFFFu ? (WCHAR)cp : L'?'; ABC abc = {0}; float advance = 0;
    if (GetCharABCWidthsW(dc, ch, ch, &abc)) advance = (float)(abc.abcA + (int32_t)abc.abcB + abc.abcC);
    else { SIZE size = {0}; if (GetTextExtentPoint32W(dc, &ch, 1, &size)) advance = (float)size.cx; }
    SelectObject(dc, old); DeleteObject(font); ReleaseDC(NULL, dc); return advance;
}
static inline float bp_dw_ascent(BpDwSystem *s, uint16_t id, float size) {
    if (!s->face[id] || !s->metrics[id].designUnitsPerEm) return size * 0.80f;
    return size * (float)s->metrics[id].ascent / (float)s->metrics[id].designUnitsPerEm;
}
static inline float bp_dw_cap_height(BpDwSystem *s, uint16_t id, float size) {
    if (!s->face[id] || !s->metrics[id].designUnitsPerEm || !s->metrics[id].capHeight) return size * 0.70f;
    return size * (float)s->metrics[id].capHeight / (float)s->metrics[id].designUnitsPerEm;
}
static inline float bp_dw_line_height(BpDwSystem *s, uint16_t id, float size) {
    if (!s->face[id] || !s->metrics[id].designUnitsPerEm) return size * 1.25f;
    BpDwFontMetrics *m = &s->metrics[id];
    return size * (float)((int32_t)m->ascent + (int32_t)m->descent + (int32_t)m->lineGap) / (float)m->designUnitsPerEm;
}
static inline bool bp_dw_rasterize_one(BpDwSystem *s, uint16_t id, uint32_t cp, int px, BpDwGlyph *g, uint8_t *pixels) {
    memset(g, 0, sizeof(*g));
    BpDwFontFace *face = NULL; const BpDwFontMetrics *m = NULL; UINT16 glyph = 0;
    if (s->factory && bp_dw_resolve_glyph(s, id, cp, &face, &m, &glyph)) {
        BpDwGlyphMetrics gm = {0};
        if (FAILED(face->lpVtbl->GetDesignGlyphMetrics(face, &glyph, 1, &gm, FALSE))) return false;
        g->advance = (float)gm.advanceWidth * (float)px / (float)m->designUnitsPerEm;
        float adv = g->advance; BpDwGlyphOffset go = {0, 0};
        BpDwGlyphRun run = { face, (FLOAT)px, 1u, &glyph, &adv, &go, FALSE, 0u };
        BpDwGlyphRunAnalysis *analysis = NULL;
        HRESULT hr = s->factory->lpVtbl->CreateGlyphRunAnalysis(s->factory, &run, 1.0f, NULL,
            BP_DW_RENDER_NATURAL_SYMMETRIC, BP_DW_MEASURE_NATURAL, 0.0f, 0.0f, &analysis);
        if (FAILED(hr) || !analysis) return false;
        RECT bounds = {0};
        hr = analysis->lpVtbl->GetAlphaTextureBounds(analysis, BP_DW_TEXTURE_CLEARTYPE_3x1, &bounds);
        int bw = bounds.right - bounds.left, bh = bounds.bottom - bounds.top;
        if (SUCCEEDED(hr) && bw > 0 && bh > 0 && bw <= 254 && bh <= 254) {
            size_t need = (size_t)bw * (size_t)bh * 3u;
            BYTE *rgb = (BYTE *)malloc(need);
            if (!rgb) hr = E_OUTOFMEMORY;
            else {
                hr = analysis->lpVtbl->CreateAlphaTexture(analysis, BP_DW_TEXTURE_CLEARTYPE_3x1, &bounds, rgb, (UINT32)need);
                if (SUCCEEDED(hr)) {
                    g->w = bw + 2; g->h = bh + 2; g->ax = (float)bounds.left - 1.0f; g->ay = (float)bounds.top - 1.0f;
                    memset(pixels, 0, (size_t)g->w * (size_t)g->h);
                    for (int y = 0; y < bh; ++y) {
                        for (int x = 0; x < bw; ++x) {
                            size_t si = ((size_t)y * (size_t)bw + (size_t)x) * 3u;
                            uint32_t cov = ((uint32_t)rgb[si] + (uint32_t)rgb[si + 1u] + (uint32_t)rgb[si + 2u] + 1u) / 3u;
                            pixels[(size_t)(y + 1) * (size_t)g->w + (size_t)(x + 1)] = (uint8_t)cov;
                        }
                    }
                }
                free(rgb);
            }
        }
        IUnknown_Release((IUnknown *)analysis);
        return SUCCEEDED(hr) && g->w >= 0 && g->h >= 0;
    }
    HDC dc = GetDC(NULL); if (!dc) return false;
    HFONT font = bp_dw_gdi_font(id, px); if (!font) { ReleaseDC(NULL, dc); return false; }
    HFONT old = (HFONT)SelectObject(dc, font); if (!old || old == HGDI_ERROR) { DeleteObject(font); ReleaseDC(NULL, dc); return false; }
    WCHAR ch = cp <= 0xFFFFu ? (WCHAR)cp : L'?'; ABC abc = {0};
    if (GetCharABCWidthsW(dc, ch, ch, &abc)) g->advance = (float)(abc.abcA + (int32_t)abc.abcB + abc.abcC);
    else { SIZE size = {0}; if (GetTextExtentPoint32W(dc, &ch, 1, &size)) g->advance = (float)size.cx; }
    MAT2 mat = {{0, 1}, {0, 0}, {0, 0}, {0, 1}}; GLYPHMETRICS gm = {0};
    DWORD bytes = GetGlyphOutlineW(dc, ch, GGO_GRAY8_BITMAP, &gm, 0, NULL, &mat);
    int bw = (int)gm.gmBlackBoxX, bh = (int)gm.gmBlackBoxY, pitch = (bw + 3) & ~3;
    if (bytes != GDI_ERROR && bytes && bw > 0 && bh > 0 && bw <= 254 && bh <= 254 && (DWORD)(pitch * bh) <= bytes && bytes <= 256u * 254u) {
        BYTE *gray = (BYTE *)malloc(bytes);
        if (gray && GetGlyphOutlineW(dc, ch, GGO_GRAY8_BITMAP, &gm, bytes, gray, &mat) != GDI_ERROR) {
            g->w = bw + 2; g->h = bh + 2; g->ax = (float)gm.gmptGlyphOrigin.x - 1.0f; g->ay = -(float)gm.gmptGlyphOrigin.y - 1.0f;
            memset(pixels, 0, (size_t)g->w * (size_t)g->h);
            for (int y = 0; y < bh; ++y) for (int x = 0; x < bw; ++x)
                pixels[(size_t)(y + 1) * (size_t)g->w + (size_t)(x + 1)] = (uint8_t)(gray[(size_t)y * (size_t)pitch + (size_t)x] * 255u / 64u);
        }
        free(gray);
    }
    SelectObject(dc, old); DeleteObject(font); ReleaseDC(NULL, dc); return true;
}
static inline bool bp_dw_rasterize(BpDwSystem *s, uint16_t id, uint32_t cp, int px, BpDwGlyph *g, uint8_t *pixels) {
    if (bp_dw_rasterize_one(s, id, cp, px, g, pixels)) {
        bool blank = cp == ' ' || cp == '\t' || cp == '?' || cp == 0x00A0u || cp == 0x200Bu || cp == 0x200Cu
            || cp == 0x200Du || cp == 0x2060u || cp == 0x00ADu || cp == 0xFEFFu || (cp >= 0xFE00u && cp <= 0xFE0Fu)
            || (cp >= 0xE0100u && cp <= 0xE01EFu);
        if ((g->w || g->h || blank) && g->w >= 0 && g->h >= 0) return true;
    }
    if (cp == '?') return false;
    return bp_dw_rasterize_one(s, id, '?', px, g, pixels) && (g->w > 0 && g->h > 0);
}

#endif
