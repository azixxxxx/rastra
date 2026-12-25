#ifndef BLOODPAPER_UI_DWRITE_C_H
#define BLOODPAPER_UI_DWRITE_C_H

// Pure-C DirectWrite ABI, verified against Microsoft Win32Metadata dwrite.h:
// https://github.com/microsoft/win32metadata/blob/main/generation/WinSDK/RecompiledIdlHeaders/um/dwrite.h
// Slot comments are absolute vtable indices. IUnknown is always 0..2.
#ifndef COBJMACROS
#define COBJMACROS
#endif
#include <windows.h>
#include <dwrite.h>
#include <dwrite_3.h>
#include <stdbool.h>
#include <stdint.h>
#include <string.h>
#include "bp_ui.h"

typedef struct BpDwFontCollection BpDwFontCollection;
typedef struct BpDwFontFamily BpDwFontFamily;
typedef struct BpDwFont BpDwFont;
typedef struct BpDwFontFace BpDwFontFace;
typedef struct BpDwGlyphRunAnalysis BpDwGlyphRunAnalysis;
typedef struct BpDwTextFormat BpDwTextFormat;
typedef struct BpDwTextLayout BpDwTextLayout;
typedef struct BpDwFactory BpDwFactory;

typedef struct BpDwRenderingParamsVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwRenderingParams *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwRenderingParams *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwRenderingParams *);                             // 2
    FLOAT (STDMETHODCALLTYPE *GetGamma)(BpDwRenderingParams *);                             // 3
    FLOAT (STDMETHODCALLTYPE *GetEnhancedContrast)(BpDwRenderingParams *);                  // 4
    FLOAT (STDMETHODCALLTYPE *GetClearTypeLevel)(BpDwRenderingParams *);                    // 5
    DWRITE_PIXEL_GEOMETRY (STDMETHODCALLTYPE *GetPixelGeometry)(BpDwRenderingParams *);     // 6
    DWRITE_RENDERING_MODE (STDMETHODCALLTYPE *GetRenderingMode)(BpDwRenderingParams *);     // 7
} BpDwRenderingParamsVtbl;
typedef struct BpDwRenderingParams { const BpDwRenderingParamsVtbl *lpVtbl; } BpDwRenderingParams;

typedef struct BpDwGlyphRunAnalysisVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwGlyphRunAnalysis *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwGlyphRunAnalysis *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwGlyphRunAnalysis *);                             // 2
    HRESULT (STDMETHODCALLTYPE *GetAlphaTextureBounds)(BpDwGlyphRunAnalysis *, DWRITE_TEXTURE_TYPE, RECT *); // 3
    HRESULT (STDMETHODCALLTYPE *CreateAlphaTexture)(BpDwGlyphRunAnalysis *, DWRITE_TEXTURE_TYPE, const RECT *, BYTE *, UINT32); // 4
    HRESULT (STDMETHODCALLTYPE *GetAlphaBlendParams)(BpDwGlyphRunAnalysis *, BpDwRenderingParams *, FLOAT *, FLOAT *, FLOAT *); // 5
} BpDwGlyphRunAnalysisVtbl;
struct BpDwGlyphRunAnalysis { const BpDwGlyphRunAnalysisVtbl *lpVtbl; };

typedef struct BpDwFontCollectionVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFontCollection *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFontCollection *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFontCollection *);                             // 2
    UINT32 (STDMETHODCALLTYPE *GetFontFamilyCount)(BpDwFontCollection *);                  // 3
    HRESULT (STDMETHODCALLTYPE *GetFontFamily)(BpDwFontCollection *, UINT32, BpDwFontFamily **); // 4
    HRESULT (STDMETHODCALLTYPE *FindFamilyName)(BpDwFontCollection *, const WCHAR *, UINT32 *, BOOL *); // 5
    HRESULT (STDMETHODCALLTYPE *GetFontFromFontFace)(BpDwFontCollection *, BpDwFontFace *, BpDwFont **); // 6
} BpDwFontCollectionVtbl;
struct BpDwFontCollection { const BpDwFontCollectionVtbl *lpVtbl; };

typedef struct BpDwFontFamilyVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFontFamily *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFontFamily *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFontFamily *);                             // 2
    HRESULT (STDMETHODCALLTYPE *GetFontCollection)(BpDwFontFamily *, BpDwFontCollection **); // 3 (IDWriteFontList)
    UINT32 (STDMETHODCALLTYPE *GetFontCount)(BpDwFontFamily *);                         // 4
    HRESULT (STDMETHODCALLTYPE *GetFont)(BpDwFontFamily *, UINT32, BpDwFont **);        // 5
    HRESULT (STDMETHODCALLTYPE *GetFamilyNames)(BpDwFontFamily *, IDWriteLocalizedStrings **); // 6
    HRESULT (STDMETHODCALLTYPE *GetFirstMatchingFont)(BpDwFontFamily *, DWRITE_FONT_WEIGHT, DWRITE_FONT_STRETCH, DWRITE_FONT_STYLE, BpDwFont **); // 7
    HRESULT (STDMETHODCALLTYPE *GetMatchingFonts)(BpDwFontFamily *, DWRITE_FONT_WEIGHT, DWRITE_FONT_STRETCH, DWRITE_FONT_STYLE, IDWriteFontList **); // 8
} BpDwFontFamilyVtbl;
struct BpDwFontFamily { const BpDwFontFamilyVtbl *lpVtbl; };

typedef struct BpDwFontVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFont *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFont *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFont *);                             // 2
    HRESULT (STDMETHODCALLTYPE *GetFontFamily)(BpDwFont *, BpDwFontFamily **);  // 3
    DWRITE_FONT_WEIGHT (STDMETHODCALLTYPE *GetWeight)(BpDwFont *);              // 4
    DWRITE_FONT_STRETCH (STDMETHODCALLTYPE *GetStretch)(BpDwFont *);            // 5
    DWRITE_FONT_STYLE (STDMETHODCALLTYPE *GetStyle)(BpDwFont *);                // 6
    BOOL (STDMETHODCALLTYPE *IsSymbolFont)(BpDwFont *);                         // 7
    HRESULT (STDMETHODCALLTYPE *GetFaceNames)(BpDwFont *, IDWriteLocalizedStrings **); // 8
    HRESULT (STDMETHODCALLTYPE *GetInformationalStrings)(BpDwFont *, DWRITE_INFORMATIONAL_STRING_ID, IDWriteLocalizedStrings **, BOOL *); // 9
    DWRITE_FONT_SIMULATIONS (STDMETHODCALLTYPE *GetSimulations)(BpDwFont *);    // 10
    void (STDMETHODCALLTYPE *GetMetrics)(BpDwFont *, DWRITE_FONT_METRICS *);    // 11
    HRESULT (STDMETHODCALLTYPE *HasCharacter)(BpDwFont *, UINT32, BOOL *);      // 12
    HRESULT (STDMETHODCALLTYPE *CreateFontFace)(BpDwFont *, BpDwFontFace **);   // 13
} BpDwFontVtbl;
struct BpDwFont { const BpDwFontVtbl *lpVtbl; };

typedef struct BpDwFontFaceVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFontFace *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFontFace *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFontFace *);                             // 2
    DWRITE_FONT_FACE_TYPE (STDMETHODCALLTYPE *GetType)(BpDwFontFace *);             // 3
    HRESULT (STDMETHODCALLTYPE *GetFiles)(BpDwFontFace *, UINT32 *, IDWriteFontFile **); // 4
    UINT32 (STDMETHODCALLTYPE *GetIndex)(BpDwFontFace *);                           // 5
    DWRITE_FONT_SIMULATIONS (STDMETHODCALLTYPE *GetSimulations)(BpDwFontFace *);    // 6
    BOOL (STDMETHODCALLTYPE *IsSymbolFont)(BpDwFontFace *);                         // 7
    void (STDMETHODCALLTYPE *GetMetrics)(BpDwFontFace *, DWRITE_FONT_METRICS *);    // 8
    UINT16 (STDMETHODCALLTYPE *GetGlyphCount)(BpDwFontFace *);                      // 9
    HRESULT (STDMETHODCALLTYPE *GetDesignGlyphMetrics)(BpDwFontFace *, const UINT16 *, UINT32, DWRITE_GLYPH_METRICS *, BOOL); // 10
    HRESULT (STDMETHODCALLTYPE *GetGlyphIndices)(BpDwFontFace *, const UINT32 *, UINT32, UINT16 *); // 11
    void *reserved[32];                                                              // 12..43, unused ABI tail
} BpDwFontFaceVtbl;
struct BpDwFontFace { const BpDwFontFaceVtbl *lpVtbl; };

typedef struct BpDwTextFormatVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwTextFormat *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwTextFormat *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwTextFormat *);                             // 2
    HRESULT (STDMETHODCALLTYPE *SetTextAlignment)(BpDwTextFormat *, DWRITE_TEXT_ALIGNMENT); // 3
    HRESULT (STDMETHODCALLTYPE *SetParagraphAlignment)(BpDwTextFormat *, DWRITE_PARAGRAPH_ALIGNMENT); // 4
    HRESULT (STDMETHODCALLTYPE *SetWordWrapping)(BpDwTextFormat *, DWRITE_WORD_WRAPPING); // 5
    HRESULT (STDMETHODCALLTYPE *SetReadingDirection)(BpDwTextFormat *, DWRITE_READING_DIRECTION); // 6
    HRESULT (STDMETHODCALLTYPE *SetFlowDirection)(BpDwTextFormat *, DWRITE_FLOW_DIRECTION); // 7
    HRESULT (STDMETHODCALLTYPE *SetIncrementalTabStop)(BpDwTextFormat *, FLOAT);      // 8
    HRESULT (STDMETHODCALLTYPE *SetTrimming)(BpDwTextFormat *, const DWRITE_TRIMMING *, IDWriteInlineObject *); // 9
    HRESULT (STDMETHODCALLTYPE *SetLineSpacing)(BpDwTextFormat *, DWRITE_LINE_SPACING_METHOD, FLOAT, FLOAT); // 10
    DWRITE_TEXT_ALIGNMENT (STDMETHODCALLTYPE *GetTextAlignment)(BpDwTextFormat *);   // 11
    DWRITE_PARAGRAPH_ALIGNMENT (STDMETHODCALLTYPE *GetParagraphAlignment)(BpDwTextFormat *); // 12
    DWRITE_WORD_WRAPPING (STDMETHODCALLTYPE *GetWordWrapping)(BpDwTextFormat *);    // 13
    DWRITE_READING_DIRECTION (STDMETHODCALLTYPE *GetReadingDirection)(BpDwTextFormat *); // 14
    DWRITE_FLOW_DIRECTION (STDMETHODCALLTYPE *GetFlowDirection)(BpDwTextFormat *);  // 15
    FLOAT (STDMETHODCALLTYPE *GetIncrementalTabStop)(BpDwTextFormat *);            // 16
    HRESULT (STDMETHODCALLTYPE *GetTrimming)(BpDwTextFormat *, DWRITE_TRIMMING *, IDWriteInlineObject **); // 17
    HRESULT (STDMETHODCALLTYPE *GetLineSpacing)(BpDwTextFormat *, DWRITE_LINE_SPACING_METHOD *, FLOAT *, FLOAT *); // 18
    HRESULT (STDMETHODCALLTYPE *GetFontCollection)(BpDwTextFormat *, BpDwFontCollection **); // 19
    UINT32 (STDMETHODCALLTYPE *GetFontFamilyNameLength)(BpDwTextFormat *);          // 20
    HRESULT (STDMETHODCALLTYPE *GetFontFamilyName)(BpDwTextFormat *, WCHAR *, UINT32); // 21
    DWRITE_FONT_WEIGHT (STDMETHODCALLTYPE *GetFontWeight)(BpDwTextFormat *);        // 22
    DWRITE_FONT_STYLE (STDMETHODCALLTYPE *GetFontStyle)(BpDwTextFormat *);          // 23
    DWRITE_FONT_STRETCH (STDMETHODCALLTYPE *GetFontStretch)(BpDwTextFormat *);      // 24
    FLOAT (STDMETHODCALLTYPE *GetFontSize)(BpDwTextFormat *);                       // 25
    UINT32 (STDMETHODCALLTYPE *GetLocaleNameLength)(BpDwTextFormat *);              // 26
    HRESULT (STDMETHODCALLTYPE *GetLocaleName)(BpDwTextFormat *, WCHAR *, UINT32);  // 27
} BpDwTextFormatVtbl;
struct BpDwTextFormat { const BpDwTextFormatVtbl *lpVtbl; };

typedef struct BpDwTextLayoutVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwTextLayout *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwTextLayout *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwTextLayout *);                             // 2
    HRESULT (STDMETHODCALLTYPE *SetTextAlignment)(BpDwTextLayout *, DWRITE_TEXT_ALIGNMENT); // 3
    HRESULT (STDMETHODCALLTYPE *SetParagraphAlignment)(BpDwTextLayout *, DWRITE_PARAGRAPH_ALIGNMENT); // 4
    HRESULT (STDMETHODCALLTYPE *SetWordWrapping)(BpDwTextLayout *, DWRITE_WORD_WRAPPING); // 5
    HRESULT (STDMETHODCALLTYPE *SetReadingDirection)(BpDwTextLayout *, DWRITE_READING_DIRECTION); // 6
    HRESULT (STDMETHODCALLTYPE *SetFlowDirection)(BpDwTextLayout *, DWRITE_FLOW_DIRECTION); // 7
    HRESULT (STDMETHODCALLTYPE *SetIncrementalTabStop)(BpDwTextLayout *, FLOAT);      // 8
    HRESULT (STDMETHODCALLTYPE *SetTrimming)(BpDwTextLayout *, const DWRITE_TRIMMING *, IDWriteInlineObject *); // 9
    HRESULT (STDMETHODCALLTYPE *SetLineSpacing)(BpDwTextLayout *, DWRITE_LINE_SPACING_METHOD, FLOAT, FLOAT); // 10
    DWRITE_TEXT_ALIGNMENT (STDMETHODCALLTYPE *GetTextAlignment)(BpDwTextLayout *);   // 11
    DWRITE_PARAGRAPH_ALIGNMENT (STDMETHODCALLTYPE *GetParagraphAlignment)(BpDwTextLayout *); // 12
    DWRITE_WORD_WRAPPING (STDMETHODCALLTYPE *GetWordWrapping)(BpDwTextLayout *);    // 13
    DWRITE_READING_DIRECTION (STDMETHODCALLTYPE *GetReadingDirection)(BpDwTextLayout *); // 14
    DWRITE_FLOW_DIRECTION (STDMETHODCALLTYPE *GetFlowDirection)(BpDwTextLayout *);  // 15
    FLOAT (STDMETHODCALLTYPE *GetIncrementalTabStop)(BpDwTextLayout *);            // 16
    HRESULT (STDMETHODCALLTYPE *GetTrimming)(BpDwTextLayout *, DWRITE_TRIMMING *, IDWriteInlineObject **); // 17
    HRESULT (STDMETHODCALLTYPE *GetLineSpacing)(BpDwTextLayout *, DWRITE_LINE_SPACING_METHOD *, FLOAT *, FLOAT *); // 18
    HRESULT (STDMETHODCALLTYPE *GetFontCollection)(BpDwTextLayout *, BpDwFontCollection **); // 19
    UINT32 (STDMETHODCALLTYPE *GetFontFamilyNameLength)(BpDwTextLayout *);          // 20
    HRESULT (STDMETHODCALLTYPE *GetFontFamilyName)(BpDwTextLayout *, WCHAR *, UINT32); // 21
    DWRITE_FONT_WEIGHT (STDMETHODCALLTYPE *GetFontWeight)(BpDwTextLayout *);        // 22
    DWRITE_FONT_STYLE (STDMETHODCALLTYPE *GetFontStyle)(BpDwTextLayout *);          // 23
    DWRITE_FONT_STRETCH (STDMETHODCALLTYPE *GetFontStretch)(BpDwTextLayout *);      // 24
    FLOAT (STDMETHODCALLTYPE *GetFontSize)(BpDwTextLayout *);                       // 25
    UINT32 (STDMETHODCALLTYPE *GetLocaleNameLength)(BpDwTextLayout *);              // 26
    HRESULT (STDMETHODCALLTYPE *GetLocaleName)(BpDwTextLayout *, WCHAR *, UINT32);  // 27
    HRESULT (STDMETHODCALLTYPE *SetMaxWidth)(BpDwTextLayout *, FLOAT);              // 28
    HRESULT (STDMETHODCALLTYPE *SetMaxHeight)(BpDwTextLayout *, FLOAT);             // 29
    HRESULT (STDMETHODCALLTYPE *SetFontCollection)(BpDwTextLayout *, BpDwFontCollection *, DWRITE_TEXT_RANGE); // 30
    HRESULT (STDMETHODCALLTYPE *SetFontFamilyName)(BpDwTextLayout *, const WCHAR *, DWRITE_TEXT_RANGE); // 31
    HRESULT (STDMETHODCALLTYPE *SetFontWeight)(BpDwTextLayout *, DWRITE_FONT_WEIGHT, DWRITE_TEXT_RANGE); // 32
    HRESULT (STDMETHODCALLTYPE *SetFontStyle)(BpDwTextLayout *, DWRITE_FONT_STYLE, DWRITE_TEXT_RANGE); // 33
    HRESULT (STDMETHODCALLTYPE *SetFontStretch)(BpDwTextLayout *, DWRITE_FONT_STRETCH, DWRITE_TEXT_RANGE); // 34
    HRESULT (STDMETHODCALLTYPE *SetFontSize)(BpDwTextLayout *, FLOAT, DWRITE_TEXT_RANGE); // 35
    HRESULT (STDMETHODCALLTYPE *SetUnderline)(BpDwTextLayout *, BOOL, DWRITE_TEXT_RANGE); // 36
    HRESULT (STDMETHODCALLTYPE *SetStrikethrough)(BpDwTextLayout *, BOOL, DWRITE_TEXT_RANGE); // 37
    HRESULT (STDMETHODCALLTYPE *SetDrawingEffect)(BpDwTextLayout *, IUnknown *, DWRITE_TEXT_RANGE); // 38
    HRESULT (STDMETHODCALLTYPE *SetInlineObject)(BpDwTextLayout *, IDWriteInlineObject *, DWRITE_TEXT_RANGE); // 39
    HRESULT (STDMETHODCALLTYPE *SetTypography)(BpDwTextLayout *, IDWriteTypography *, DWRITE_TEXT_RANGE); // 40
    HRESULT (STDMETHODCALLTYPE *SetLocaleName)(BpDwTextLayout *, const WCHAR *, DWRITE_TEXT_RANGE); // 41
    FLOAT (STDMETHODCALLTYPE *GetMaxWidth)(BpDwTextLayout *);                       // 42
    FLOAT (STDMETHODCALLTYPE *GetMaxHeight)(BpDwTextLayout *);                      // 43
    HRESULT (STDMETHODCALLTYPE *GetFontCollectionAt)(BpDwTextLayout *, UINT32, BpDwFontCollection **, DWRITE_TEXT_RANGE *); // 44
    HRESULT (STDMETHODCALLTYPE *GetFontFamilyNameLengthAt)(BpDwTextLayout *, UINT32, UINT32 *, DWRITE_TEXT_RANGE *); // 45
    HRESULT (STDMETHODCALLTYPE *GetFontFamilyNameAt)(BpDwTextLayout *, UINT32, WCHAR *, UINT32, DWRITE_TEXT_RANGE *); // 46
    HRESULT (STDMETHODCALLTYPE *GetFontWeightAt)(BpDwTextLayout *, UINT32, DWRITE_FONT_WEIGHT *, DWRITE_TEXT_RANGE *); // 47
    HRESULT (STDMETHODCALLTYPE *GetFontStyleAt)(BpDwTextLayout *, UINT32, DWRITE_FONT_STYLE *, DWRITE_TEXT_RANGE *); // 48
    HRESULT (STDMETHODCALLTYPE *GetFontStretchAt)(BpDwTextLayout *, UINT32, DWRITE_FONT_STRETCH *, DWRITE_TEXT_RANGE *); // 49
    HRESULT (STDMETHODCALLTYPE *GetFontSizeAt)(BpDwTextLayout *, UINT32, FLOAT *, DWRITE_TEXT_RANGE *); // 50
    HRESULT (STDMETHODCALLTYPE *GetUnderlineAt)(BpDwTextLayout *, UINT32, BOOL *, DWRITE_TEXT_RANGE *); // 51
    HRESULT (STDMETHODCALLTYPE *GetStrikethroughAt)(BpDwTextLayout *, UINT32, BOOL *, DWRITE_TEXT_RANGE *); // 52
    HRESULT (STDMETHODCALLTYPE *GetDrawingEffectAt)(BpDwTextLayout *, UINT32, IUnknown **, DWRITE_TEXT_RANGE *); // 53
    HRESULT (STDMETHODCALLTYPE *GetInlineObjectAt)(BpDwTextLayout *, UINT32, IDWriteInlineObject **, DWRITE_TEXT_RANGE *); // 54
    HRESULT (STDMETHODCALLTYPE *GetTypographyAt)(BpDwTextLayout *, UINT32, IDWriteTypography **, DWRITE_TEXT_RANGE *); // 55
    HRESULT (STDMETHODCALLTYPE *GetLocaleNameLengthAt)(BpDwTextLayout *, UINT32, UINT32 *, DWRITE_TEXT_RANGE *); // 56
    HRESULT (STDMETHODCALLTYPE *GetLocaleNameAt)(BpDwTextLayout *, UINT32, WCHAR *, UINT32, DWRITE_TEXT_RANGE *); // 57
    HRESULT (STDMETHODCALLTYPE *Draw)(BpDwTextLayout *, void *, IDWriteTextRenderer *, FLOAT, FLOAT); // 58
    HRESULT (STDMETHODCALLTYPE *GetLineMetrics)(BpDwTextLayout *, DWRITE_LINE_METRICS *, UINT32, UINT32 *); // 59
    HRESULT (STDMETHODCALLTYPE *GetMetrics)(BpDwTextLayout *, DWRITE_TEXT_METRICS *); // 60
    HRESULT (STDMETHODCALLTYPE *GetOverhangMetrics)(BpDwTextLayout *, DWRITE_OVERHANG_METRICS *); // 61
    HRESULT (STDMETHODCALLTYPE *GetClusterMetrics)(BpDwTextLayout *, DWRITE_CLUSTER_METRICS *, UINT32, UINT32 *); // 62
    HRESULT (STDMETHODCALLTYPE *DetermineMinWidth)(BpDwTextLayout *, FLOAT *);      // 63
    HRESULT (STDMETHODCALLTYPE *HitTestPoint)(BpDwTextLayout *, FLOAT, FLOAT, BOOL *, BOOL *, DWRITE_HIT_TEST_METRICS *); // 64
    HRESULT (STDMETHODCALLTYPE *HitTestTextPosition)(BpDwTextLayout *, UINT32, BOOL, FLOAT *, FLOAT *, DWRITE_HIT_TEST_METRICS *); // 65
    HRESULT (STDMETHODCALLTYPE *HitTestTextRange)(BpDwTextLayout *, UINT32, UINT32, FLOAT, FLOAT, DWRITE_HIT_TEST_METRICS *, UINT32, UINT32 *); // 66
} BpDwTextLayoutVtbl;
struct BpDwTextLayout { const BpDwTextLayoutVtbl *lpVtbl; };

typedef struct BpDwFactoryVtbl {
    HRESULT (STDMETHODCALLTYPE *QueryInterface)(BpDwFactory *, REFIID, void **); // 0
    ULONG (STDMETHODCALLTYPE *AddRef)(BpDwFactory *);                              // 1
    ULONG (STDMETHODCALLTYPE *Release)(BpDwFactory *);                             // 2
    HRESULT (STDMETHODCALLTYPE *GetSystemFontCollection)(BpDwFactory *, BpDwFontCollection **, BOOL); // 3
    HRESULT (STDMETHODCALLTYPE *CreateCustomFontCollection)(BpDwFactory *, IDWriteFontCollectionLoader *, const void *, UINT32, BpDwFontCollection **); // 4
    HRESULT (STDMETHODCALLTYPE *RegisterFontCollectionLoader)(BpDwFactory *, IDWriteFontCollectionLoader *); // 5
    HRESULT (STDMETHODCALLTYPE *UnregisterFontCollectionLoader)(BpDwFactory *, IDWriteFontCollectionLoader *); // 6
    HRESULT (STDMETHODCALLTYPE *CreateFontFileReference)(BpDwFactory *, const WCHAR *, const FILETIME *, IDWriteFontFile **); // 7
    HRESULT (STDMETHODCALLTYPE *CreateCustomFontFileReference)(BpDwFactory *, const void *, UINT32, IDWriteFontFileLoader *, IDWriteFontFile **); // 8
    HRESULT (STDMETHODCALLTYPE *CreateFontFace)(BpDwFactory *, DWRITE_FONT_FACE_TYPE, UINT32, IDWriteFontFile *const *, UINT32, DWRITE_FONT_SIMULATIONS, BpDwFontFace **); // 9
    HRESULT (STDMETHODCALLTYPE *CreateRenderingParams)(BpDwFactory *, BpDwRenderingParams **); // 10
    HRESULT (STDMETHODCALLTYPE *CreateMonitorRenderingParams)(BpDwFactory *, HMONITOR, BpDwRenderingParams **); // 11
    HRESULT (STDMETHODCALLTYPE *CreateCustomRenderingParams)(BpDwFactory *, FLOAT, FLOAT, FLOAT, DWRITE_PIXEL_GEOMETRY, DWRITE_RENDERING_MODE, BpDwRenderingParams **); // 12
    HRESULT (STDMETHODCALLTYPE *RegisterFontFileLoader)(BpDwFactory *, IDWriteFontFileLoader *); // 13
    HRESULT (STDMETHODCALLTYPE *UnregisterFontFileLoader)(BpDwFactory *, IDWriteFontFileLoader *); // 14
    HRESULT (STDMETHODCALLTYPE *CreateTextFormat)(BpDwFactory *, const WCHAR *, BpDwFontCollection *, DWRITE_FONT_WEIGHT, DWRITE_FONT_STYLE, DWRITE_FONT_STRETCH, FLOAT, const WCHAR *, BpDwTextFormat **); // 15
    HRESULT (STDMETHODCALLTYPE *CreateTypography)(BpDwFactory *, IDWriteTypography **); // 16
    HRESULT (STDMETHODCALLTYPE *GetGdiInterop)(BpDwFactory *, IDWriteGdiInterop **); // 17
    HRESULT (STDMETHODCALLTYPE *CreateTextLayout)(BpDwFactory *, const WCHAR *, UINT32, BpDwTextFormat *, FLOAT, FLOAT, BpDwTextLayout **); // 18
    HRESULT (STDMETHODCALLTYPE *CreateGdiCompatibleTextLayout)(BpDwFactory *, const WCHAR *, UINT32, BpDwTextFormat *, FLOAT, FLOAT, FLOAT, const DWRITE_MATRIX *, BOOL, BpDwTextLayout **); // 19
    HRESULT (STDMETHODCALLTYPE *CreateEllipsisTrimmingSign)(BpDwFactory *, BpDwTextFormat *, IDWriteInlineObject **); // 20
    HRESULT (STDMETHODCALLTYPE *CreateTextAnalyzer)(BpDwFactory *, IDWriteTextAnalyzer **); // 21
    HRESULT (STDMETHODCALLTYPE *CreateNumberSubstitution)(BpDwFactory *, DWRITE_NUMBER_SUBSTITUTION_METHOD, const WCHAR *, BOOL, IDWriteNumberSubstitution **); // 22
    HRESULT (STDMETHODCALLTYPE *CreateGlyphRunAnalysis)(BpDwFactory *, const DWRITE_GLYPH_RUN *, FLOAT, const DWRITE_MATRIX *, DWRITE_RENDERING_MODE, DWRITE_MEASURING_MODE, FLOAT, FLOAT, BpDwGlyphRunAnalysis **); // 23
} BpDwFactoryVtbl;
struct BpDwFactory { const BpDwFactoryVtbl *lpVtbl; };

typedef struct BpDwGlyph { int x, y, w, h; float ax, ay, advance; } BpDwGlyph;
typedef struct BpDwSystem {
    BpDwFactory *factory; IDWriteFactory3 *factory3; BpDwFontCollection *collection; BpDwRenderingParams *params;
    BpDwFontFace *face[BP_FONT_COUNT]; DWRITE_FONT_METRICS metrics[BP_FONT_COUNT];
    bool gdi_fallback;
} BpDwSystem;

static inline DWRITE_FONT_WEIGHT bp_dw_weight(uint16_t id) {
    return id == BP_FONT_SANS_BOLD ? DWRITE_FONT_WEIGHT_BOLD :
        id == BP_FONT_SANS_SEMI || id == BP_FONT_MONO_SEMI ? DWRITE_FONT_WEIGHT_SEMI_BOLD :
        id == BP_FONT_SANS_MED ? DWRITE_FONT_WEIGHT_MEDIUM : DWRITE_FONT_WEIGHT_NORMAL;
}
static inline const WCHAR *bp_dw_family(uint16_t id, int candidate) {
    bool mono = id >= BP_FONT_MONO_REG;
    if (mono) return candidate ? L"Consolas" : L"Cascadia Mono";
    return candidate ? L"Segoe UI" : L"Segoe UI Variable";
}
static inline HFONT bp_dw_gdi_font(uint16_t id, int px) {
    int weight = bp_dw_weight(id) >= DWRITE_FONT_WEIGHT_BOLD ? FW_BOLD :
        bp_dw_weight(id) >= DWRITE_FONT_WEIGHT_SEMI_BOLD ? FW_SEMIBOLD : FW_NORMAL;
    return CreateFontW(-px, 0, 0, 0, weight, FALSE, FALSE, FALSE, DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, DEFAULT_PITCH | FF_DONTCARE,
        bp_dw_family(id, 0));
}
static inline HRESULT bp_dw_init(BpDwSystem *s) {
    memset(s, 0, sizeof(*s));
    HRESULT hr = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory), (IUnknown **)&s->factory);
    if (FAILED(hr)) { s->gdi_fallback = true; return S_OK; }
    hr = IUnknown_QueryInterface((IUnknown *)s->factory, __uuidof(IDWriteFactory3), (void **)&s->factory3);
    if (SUCCEEDED(hr)) hr = s->factory->lpVtbl->GetSystemFontCollection(s->factory, &s->collection, FALSE);
    if (SUCCEEDED(hr)) hr = s->factory->lpVtbl->CreateRenderingParams(s->factory, &s->params);
    for (int id = 0; SUCCEEDED(hr) && id < BP_FONT_COUNT; ++id) {
        for (int candidate = 0; SUCCEEDED(hr) && !s->face[id] && candidate < 2; ++candidate) {
            BpDwFontFamily *family = NULL; BpDwFont *font = NULL; UINT32 index = 0; BOOL exists = FALSE;
            hr = s->collection->lpVtbl->FindFamilyName(s->collection, bp_dw_family((uint16_t)id, candidate), &index, &exists);
            if (SUCCEEDED(hr) && exists) hr = s->collection->lpVtbl->GetFontFamily(s->collection, index, &family);
            if (SUCCEEDED(hr) && family) hr = family->lpVtbl->GetFirstMatchingFont(family, bp_dw_weight((uint16_t)id), DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, &font);
            if (SUCCEEDED(hr) && font) hr = font->lpVtbl->CreateFontFace(font, &s->face[id]);
            if (font) IUnknown_Release((IUnknown *)font);
            if (family) IUnknown_Release((IUnknown *)family);
        }
        if (SUCCEEDED(hr) && !s->face[id]) hr = E_FAIL;
        if (SUCCEEDED(hr)) s->face[id]->lpVtbl->GetMetrics(s->face[id], &s->metrics[id]);
    }
    return hr;
}
static inline void bp_dw_destroy(BpDwSystem *s) {
    for (int i = 0; i < BP_FONT_COUNT; ++i) if (s->face[i]) IUnknown_Release((IUnknown *)s->face[i]);
    if (s->params) IUnknown_Release((IUnknown *)s->params);
    if (s->factory3) IUnknown_Release((IUnknown *)s->factory3);
    if (s->collection) IUnknown_Release((IUnknown *)s->collection);
    if (s->factory) IUnknown_Release((IUnknown *)s->factory);
    memset(s, 0, sizeof(*s));
}
static inline float bp_dw_advance(BpDwSystem *s, uint16_t id, uint32_t cp, float px) {
    if (s->face[id]) {
        UINT16 glyph = 0; UINT32 ucp = cp; if (FAILED(s->face[id]->lpVtbl->GetGlyphIndices(s->face[id], &ucp, 1, &glyph))) return 0;
        if (!glyph && cp != ' ' && cp != '\t') { ucp = '?'; if (FAILED(s->face[id]->lpVtbl->GetGlyphIndices(s->face[id], &ucp, 1, &glyph))) return 0; }
        DWRITE_GLYPH_METRICS gm = {0}; if (FAILED(s->face[id]->lpVtbl->GetDesignGlyphMetrics(s->face[id], &glyph, 1, &gm, FALSE))) return 0;
        return (float)gm.advanceWidth * (float)px / (float)s->metrics[id].designUnitsPerEm;
    }
    HDC dc = GetDC(NULL); if (!dc) return 0;
    HFONT font = bp_dw_gdi_font(id, (int)(px + 0.5f)); if (!font) { ReleaseDC(NULL, dc); return 0; }
    HFONT old = SelectObject(dc, font); if (!old || old == HGDI_ERROR) { DeleteObject(font); ReleaseDC(NULL, dc); return 0; }
    WCHAR ch = cp <= 0xFFFFu ? (WCHAR)cp : L'?'; ABC abc = {0}; float advance = 0;
    if (GetCharABCWidthsW(dc, ch, ch, &abc)) advance = (float)(abc.abcA + (int16_t)abc.abcB + abc.abcC);
    else { SIZE size = {0}; if (GetTextExtentPoint32W(dc, &ch, 1, &size)) advance = (float)size.cx; }
    SelectObject(dc, old); DeleteObject(font); ReleaseDC(NULL, dc); return advance;
}
static inline float bp_dw_line_height(BpDwSystem *s, uint16_t id, float size) {
    if (!s->face[id]) return size * 1.25f;
    DWRITE_FONT_METRICS *m = &s->metrics[id];
    return size * (float)(m->ascent + m->descent + m->lineGap) / (float)m->designUnitsPerEm;
}
static inline bool bp_dw_rasterize_one(BpDwSystem *s, uint16_t id, uint32_t cp, int px, BpDwGlyph *g, uint8_t *pixels) {
    memset(g, 0, sizeof(*g));
    if (s->face[id]) {
        UINT16 glyph = 0; UINT32 ucp = cp; if (FAILED(s->face[id]->lpVtbl->GetGlyphIndices(s->face[id], &ucp, 1, &glyph))) return 0;
        if (!glyph && cp != ' ' && cp != '\t') { ucp = '?'; if (FAILED(s->face[id]->lpVtbl->GetGlyphIndices(s->face[id], &ucp, 1, &glyph))) return 0; }
        DWRITE_GLYPH_METRICS gm = {0}; if (FAILED(s->face[id]->lpVtbl->GetDesignGlyphMetrics(s->face[id], &glyph, 1, &gm, FALSE))) return 0;
        g->advance = (float)gm.advanceWidth * (float)px / (float)s->metrics[id].designUnitsPerEm;
        float adv = g->advance, off = 0; DWRITE_GLYPH_OFFSET go = {0};
        DWRITE_GLYPH_RUN run = {0}; run.fontFace = (IDWriteFontFace *)s->face[id]; run.fontEmSize = (FLOAT)px;
        run.glyphCount = 1; run.glyphIndices = &glyph; run.glyphAdvances = &adv; run.glyphOffsets = &go;
        BpDwGlyphRunAnalysis *analysis = NULL;
        HRESULT hr = IDWriteFactory3_CreateGlyphRunAnalysis(s->factory3, &run, NULL,
            DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL,
            DWRITE_GRID_FIT_MODE_DISABLED, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, 0, 0, (IDWriteGlyphRunAnalysis **)&analysis);
        if (FAILED(hr) || !analysis) return false;
        RECT bounds = {0}; hr = analysis->lpVtbl->GetAlphaTextureBounds(analysis, DWRITE_TEXTURE_ALIASED_1x1, &bounds);
        int bw = bounds.right - bounds.left, bh = bounds.bottom - bounds.top;
        if (SUCCEEDED(hr) && bw > 0 && bh > 0 && bw <= 254 && bh <= 254) {
            BYTE alpha[254 * 254]; hr = analysis->lpVtbl->CreateAlphaTexture(analysis, DWRITE_TEXTURE_ALIASED_1x1, &bounds, alpha, (UINT32)(bw * bh));
            if (SUCCEEDED(hr)) {
                g->w = bw + 2; g->h = bh + 2; g->ax = (float)bounds.left - 1.0f; g->ay = (float)bounds.top - 1.0f;
                memset(pixels, 0, (size_t)g->w * (size_t)g->h);
                for (int y = 0; y < bh; ++y) memcpy(pixels + (size_t)(y + 1) * g->w + 1, alpha + (size_t)y * bw, (size_t)bw);
            }
        }
        IUnknown_Release((IUnknown *)analysis); return SUCCEEDED(hr) && g->w >= 0 && g->h >= 0;
    }
    HDC dc = GetDC(NULL); if (!dc) return false;
    HFONT font = bp_dw_gdi_font(id, (int)(px + 0.5f)); if (!font) { ReleaseDC(NULL, dc); return false; }
    HFONT old = SelectObject(dc, font); if (!old || old == HGDI_ERROR) { DeleteObject(font); ReleaseDC(NULL, dc); return false; }
    WCHAR ch = cp <= 0xFFFFu ? (WCHAR)cp : L'?'; ABC abc = {0};
    if (GetCharABCWidthsW(dc, ch, ch, &abc)) g->advance = (float)(abc.abcA + (int16_t)abc.abcB + abc.abcC);
    else { SIZE size = {0}; if (GetTextExtentPoint32W(dc, &ch, 1, &size)) g->advance = (float)size.cx; }
    MAT2 mat = {{0, 1}, {0, 0}, {0, 0}, {0, 1}}; GLYPHMETRICS gm = {0};
    DWORD bytes = GetGlyphOutlineW(dc, ch, GGO_GRAY8_BITMAP, &gm, 0, NULL, &mat);
    int bw = (int)gm.gmBlackBoxX, bh = (int)gm.gmBlackBoxY, pitch = (bw + 3) & ~3;
    if (bytes != GDI_ERROR && bytes && bw > 0 && bh > 0 && bw <= 254 && bh <= 254 && bytes <= sizeof(BYTE[254 * 254]) && (DWORD)(pitch * bh) <= sizeof(BYTE[254 * 254])) {
        BYTE gray[254 * 254]; if (GetGlyphOutlineW(dc, ch, GGO_GRAY8_BITMAP, &gm, bytes, gray, &mat) != GDI_ERROR) {
            g->w = bw + 2; g->h = bh + 2; g->ax = (float)gm.gmptGlyphOrigin.x - 1.0f; g->ay = -(float)gm.gmptGlyphOrigin.y - 1.0f;
            memset(pixels, 0, (size_t)g->w * (size_t)g->h);
            for (int y = 0; y < bh; ++y) for (int x = 0; x < bw; ++x)
                pixels[(size_t)(y + 1) * g->w + x + 1] = (uint8_t)(gray[(size_t)y * pitch + x] * 255u / 64u);
        }
    }
    SelectObject(dc, old); DeleteObject(font); ReleaseDC(NULL, dc); return true;
}
static inline bool bp_dw_rasterize(BpDwSystem *s, uint16_t id, uint32_t cp, int px, BpDwGlyph *g, uint8_t *pixels) {
    if (bp_dw_rasterize_one(s, id, cp, px, g, pixels)) {
        if ((g->w || g->h || cp == ' ' || cp == '\t' || cp == '?') && g->w >= 0 && g->h >= 0) return true;
    }
    if (cp == '?') return false;
    return bp_dw_rasterize_one(s, id, '?', px, g, pixels) && (g->w > 0 && g->h > 0);
}

#endif
