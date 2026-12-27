# ADR-0006a: GPU Effects Post-Pass (`FxParams`), Dual MSL/HLSL Emitter, and Additive FX Helper (`v0.1.5`)

> **Numbering Note**: Historical Blood `v0.1.5` record designated **ADR-0006a** to disambiguate it from the active Rust + `clay.h` architecture record **ADR-0006b** ([`0006-rust-core-clay-ui-and-extreme-optimization.md`](0006-rust-core-clay-ui-and-extreme-optimization.md)). Filename preserved for existing links (see [`docs/adr/README.md`](README.md)).

- **Status**: Historical / Superseded on Rust FX layout (`FxParamsV2`) by [ADR-0006b](0006-rust-core-clay-ui-and-extreme-optimization.md) and [ADR-0010](0010-rastra-v2-hidpi-live-fx-100-shaders-and-quality-library.md) (originally Accepted 2026-12-24)
- **Deciders**: Azim Sukhanov (Project Owner), Bloodpaper Architecture Chat
- **Extends**: [ADR-0003](0003-blood-hlsl-emitter-for-windows-shaders.md), [ADR-0004](0004-product-vision-ascii-magic-effects-and-open-sources.md), [ADR-0005](0005-daemon-ipc-and-abi-v2.md)

## Context

`v0.1.5` delivers the Real-Time ASCII Magic GPU Effects Studio: ASCII, Halftone, ordered Bayer Dither, Retro Quantize, palettes, and a composable post-FX stack (chromatic lens, CRT scanlines, animated grain, contrast/tint, A/B split wipe) over images, videos, and shaders on macOS (Metal MSL 3.x) and Windows 11 (D3D11 HLSL SM 5.0). The effects pass must not break the locked ABI v2 signatures, `bp-ipc v1` frames, or the 3-package layout, and `host/native/macos/*`, `host/native/windows/*`, and `app/*` stay owned by parallel workstreams.

## Decisions

### 1. Locked `FxParams` Uniform (64 bytes) and `Frame` (32 bytes)

`core/effects.blood` owns the binary layout: 16 little-endian IEEE-754 `f32` values (4 x `float4`, 16-byte aligned). `pack_fx_params` clamps every field to its locked range and normalizes `bayer_size` to `2 | 4 | 8`.

| Constant | Bytes | Components | Range / Defaults |
|---|---|---|---|
| `c0` | 0..15 | `primary_mode`, `density`, `scale`, `bayer_size` | mode `0..4` (def `0`), density `16..128` (def `64`), scale `0.25..2.0` (def `0.75`), bayer `2\|4\|8` (def `4`) |
| `c1` | 16..31 | `palette_id`, `crt_amount`, `chroma_amount`, `grain_amount` | palette `0..4` (def `0`), each post amount `0..1` (def `0`) |
| `c2` | 32..47 | `split_enabled`, `split_pos`, `color_mix`, `contrast` | split `0\|1` (def `0`), split_pos `0..1` (def `0.5`), color_mix `0..1` (def `0.85`), contrast `0.5..2.0` (def `1.0`) |
| `c3` | 48..63 | `tint_r`, `tint_g`, `tint_b`, `flags_pad` | tint `0..1` (def `1.0`), pad `0.0` |

Mode codes: `0=None`, `1=ASCII`, `2=Halftone`, `3=BayerDither`, `4=RetroQuantize`. Palette codes: `0=Original`, `1=OneBit`, `2=GameBoy`, `3=CGA`, `4=PICO-8`.

Bindings are identical on both targets: `Frame` (`resolution.xy, time, dt, mouse.xy, speed, pad`, 32 bytes) in `b0` / `[[buffer(0)]]`; `FxParams` in `b1` / `[[buffer(1)]]`; `source_tex` in `t0` / `[[texture(0)]]`; `source_samp` in `s0` / `[[sampler(0)]]`. Entry points: `fx_vs` (`vs_5_0` / Metal `vertex`, full-screen 3-vertex triangle from `SV_VertexID` / `vertex_id`) and `fx_fs` (`ps_5_0` / Metal `fragment`, top-left pixel coordinates mapped to UV `(0,0)..(1,1)` without Y-flip). HLSL declares `cbuffer Frame : register(b0)` and `cbuffer FxParams : register(b1)` with `: packoffset(c0)`..`: packoffset(c3)`.

### 2. Dual MSL 3.x / HLSL SM 5.0 Emitter with Shared Body

`generate_fx_msl`, `generate_fx_hlsl`, and `generate_fx_shader_for_os(is_windows)` emit a byte-identical shared body (math, palettes, atlas, matrices) wrapped by target-specific prologues/epilogues and type/sample macros (`FX_CONST`, `FX_F_VIEW`, `FX_P_VIEW`, `FX_TEX`, `FX_SAMPLE`). This guarantees parity and avoids target-only constructs in the wrong emitter.

- **ASCII**: procedural 5x7 glyph bitmask atlas (`FX_GLYPH[70]`, 10 luminance-sorted glyphs ` ` `.` `:` `-` `=` `+` `*` `#` `%` `@`), 8x8 cells driven by `density` and `scale`, colored by `color_mix` between source cell color and tint + palette. No external font files.
- **Halftone**: 45-degree rotated circular dot screen per cell, radius from cell luminance, analytic anti-aliased edge (`smoothstep`), no derivative dependence.
- **Bayer Dither**: exact 8x8 ordered matrix (`FX_BAYER8[64]`) strided by `8 / bayer_size` so 2x2, 4x4, and 8x8 thresholds are exact normalized values; quantization levels from `density`; nearest-color palette mapping.
- **Retro Quantize**: 4-step posterize for `Original`; nearest-color mapping for `1-bit`, `GameBoy` (`#0f380f/#306230/#8bac0f/#9bbc0f`), `CGA` (cyan/magenta/white/black), and authentic 16-color `PICO-8`.
- **Post-FX stack**: radial chromatic RGB offset, CRT barrel curvature + scanlines + phosphor triad mask + vignette, deterministic 24 fps film grain hash from `Frame.time`, contrast around `0.5`, tint modulation. Composable over any primary mode or standalone (`primary_mode == 0`).
- **A/B split wipe**: `split_enabled >= 0.5` shows raw `source_tex` for `uv.x < split_pos`, FX output for `uv.x >= split_pos`, and a crisp 1px white divider when `(uint)floor(uv.x * f.resolution.x) == (uint)floor(clamp(split_pos, 0.0, 0.9999) * f.resolution.x)`.

### 3. `bp-ipc v1` Additive FX Extension (`core/ipc.blood`)

- `"v": 1` remains mandatory; `v != 1` still returns `BP_ERR_UNSUPPORTED`.
- `"update_params"` is accepted as an alias of `"set_params"`.
- Optional request fields: `fx_msl` (string), `fx_hlsl` (string), `packed_fx` (byte array), and `fx` (JSON object). Missing fields default to empty / `{}`. `fx` must be a JSON object (`BP_ERR_INVALID_ARG` otherwise); booleans stay real JSON `true`/`false` (validated by `fx_config_from_json` with `bool_or`). Encoders omit empty/default FX fields, so legacy frames are byte-identical.
- `FxConfig` JSON helpers (`fx_config_to_json`, `fx_config_from_json`) are the canonical schema for the `fx` object.

### 4. Single Additive `[GUI-SAFE]` ABI v2 Helper

`host/native/bp_host.h` keeps `BP_HOST_ABI_VERSION == 2u` and all existing signatures untouched. The only addition is:

```c
BpErr bp_host_render_image_fx_png(
    const uint8_t *rgba, size_t rgba_len,
    int32_t width, int32_t height,
    const char *fx_src, size_t fx_len,
    const uint8_t *fx_params, size_t fx_params_len,
    float time_sec, const char *out_png_path);
```

`host/host.blood` exposes it as `NativeBp.render_image_fx_png` and `WallpaperHost.render_image_fx_png` (`Live` + `Mock`). It runs the effects post-pass over a straight-alpha RGBA8 buffer with the 64-byte `FxParams` and writes a PNG; it never mutates AppKit state or calls `[NSApp run]`. Native implementations land in `host/native/macos/bp_mac_fx.m` (L2-3B) and `host/native/windows/bp_win_fx.c` (L2-3C).

## Consequences

- Real-time FX runs as a single full-screen post-pass with one 64-byte uniform upload; no per-effect shader recompilation.
- `core/effects.blood` is pure Blood with golden layout tests and MSL/HLSL parity assertions; MSL compiles cleanly with `xcrun -sdk macosx metal`.
- Existing `bp-ipc v1` clients and ABI v2 callers remain source- and wire-compatible.
- HLSL SM 5.0 compilation is validated on Windows CI (`D3DCompile` `vs_5_0`/`ps_5_0`) and the Windows workstation; macOS only verifies string parity plus MSL compilation.
- `app/app_tests.blood` version assertion is owned by L2-3B and must be bumped to `"0.1.5"` during integration; L2-3A leaves `app/*` untouched.
