# ADR-0007: 2D Scenes, Hardened WebView, and Open 4K Catalog (`v0.2.0`)

- **Status**: Accepted (2026-12-24)
- **Deciders**: Azim Sukhanov (Project Owner), Bloodpaper Architecture Chat
- **Extends**: [ADR-0004](0004-product-vision-ascii-magic-effects-and-open-sources.md), [ADR-0005](0005-daemon-ipc-and-abi-v2.md), [ADR-0006a](0006-gpu-effects-post-pass-and-additive-fx-helper.md)

## Context

`v0.2.0` adds Wallpaper Engine-style 2D scenes, hardened Web wallpapers, and an offline open 4K/8K catalog. Untrusted inputs (`.pkg`, `scene.json`, models, materials, `.tex`, PNG/JPEG layers, Web props, Web targets, catalog metadata) must be parsed only in `core/` with strict memory and path budgets. The locked ABI v2 surface must stay intact, and macOS (`host/native/macos/*`), Windows (`host/native/windows/*`), and `app/*` remain owned by parallel workstreams.

## Decisions

### 1. ABI v2 Preservation

`host/native/bp_host.h` keeps `BP_HOST_ABI_VERSION == 2u` and all existing structs and function signatures untouched. The only addition is one renderer mode constant next to the existing `BP_MODE_*` values:

```c
#define BP_MODE_SCENE 5
```

No new exported host functions, structs, or DLL dependencies are introduced for `v0.2.0`. The 2D scene path reuses the existing RGBA image runner, IPC `apply`/`update_params` commands, and an internal `.bp-scene.json` suffix overload on `bp_host_render_shader_png` (64-byte `FxParams` + UTF-8 FX shader source) for offscreen GPU `smoke-render`; the daemon and native layers report `BP_ERR_UNSUPPORTED` gracefully when an optional backend (for example WebView2) is unavailable.

### 2. Untrusted 2D Scene Parsing in `core/scene.blood`

All `.pkg` and scene bundle parsing lives in `core/`. `load_scene_from_pkg` uses the zero-copy `parse_pkg_index` + `pkg_index_read` pair and `sanitize_entry_path`; it never calls the copying `parse_pkg` path. Loose `scene.json`, model/material JSON, `.tex`, PNG, and JPEG references are resolved relative to a directory only through sanitized paths.

- **Caps**: `SCENE_MAX_TEX_BYTES = 268435456` (256 MiB cumulative decoded RGBA across all layers) and `SCENE_MAX_LAYERS = 64`. Layer dimensions are capped at `16384` per axis. Budget checks are overflow-safe (`u64`) and run on header dimensions before any decode/allocation for `.tex`, PNG, and JPEG inputs.
- **Path hardening**: empty paths, NUL bytes, absolute/drive-qualified paths, `..` traversal segments, and backslash-normalized traversal are rejected with descriptive `Result<_, str>` errors.
- **Layer resolution**: `scene.json` `objects[]` with `visible != false` resolve either a direct texture (`*.tex` / `*.png` / `*.jpg` / `*.jpeg`) or `models/*.json` -> `materials/*.json` `passes[].textures[]`. Object fields `origin`, `size`, `scale`, `alpha`, `color`, `parallaxDepth`, and `blending` (`normal` / `additive`) map to `SceneLayer`. `general.clearcolor`, `general.orthogonalprojection`, and `general.parallax.{enabled,amount}` map to `SceneDocument`.
- **Loose sources**: `load_scene_from_path` accepts a `.pkg` file, a directory containing `scene.pkg`, `scene.json`, or `scene.bp-scene.json`, a direct loose `scene.json`, or a direct `scene.bp-scene.json` bundle.
- **Legacy naming**: the pre-`v0.2.0` `SceneLayer` helper in `core/engine.blood` is renamed `LegacySceneLayer` so the locked public `core.scene.SceneLayer` name is unique; its `composite_scene_rgba` behavior is unchanged.

### 3. Sanitized `scene.bp-scene.json` v1 Bundle and `0700` Cache Dir

`serialize_scene_bundle_json` emits the locked v1 schema:

```json
{"v":1,"clear":[r,g,b],"ortho":[w,h],"parallax_enabled":true,"parallax_amount":0.5,"layers":[{"file":"layer_00.png","width":640,"height":360,"origin":[x,y],"size":[sw,sh],"scale":[sx,sy],"alpha":1.0,"color":[r,g,b],"parallax":[px,py],"blend":"normal"}]}
```

`parse_scene_bundle_json` requires `v == 1`, requires every `file` to match flat `layer_<digits>.png` (digits only, lowercase `.png`, no `/`, `\`, `..`, NUL, or extra characters), caps layers at 64, and enforces the 256 MiB cumulative budget with overflow-safe arithmetic. `export_scene_bundle` writes `layer_00.png`..`layer_NN.png` (via `image.png_encode`) plus `scene.bp-scene.json` into a per-user cache directory created with POSIX mode `0700` (`create_dir_mode(dir, 448)`); existing directories are accepted. `load_scene_from_path` reloads bundle layers back into `SceneDocument.rgba`.

### 4. Shared CPU / Metal / D3D11 Parallax Math and Blend Pipeline

`composite_scene_rgba_at(scene, canvas_w, canvas_h, time_sec)` is the deterministic CPU reference and the locked shared formula for Metal and D3D11 renderers:

```text
px = parallax_enabled ? sin(t * 0.65) * 0.035 * ortho_w * parallax_amount : 0.0
py = parallax_enabled ? cos(t * 0.45) * 0.025 * ortho_h * parallax_amount : 0.0
sx = canvas_w / ortho_w; sy = canvas_h / ortho_h
cx = (origin_x + px * parallax_x) * sx
cy = (ortho_h - (origin_y + py * parallax_y)) * sy
qw = (size_w > 0 ? size_w : tex_w) * scale_x * sx
qh = (size_h > 0 ? size_h : tex_h) * scale_y * sy
```

Each layer is a quad centered at `(cx, cy)` with top-left `(cx - qw*0.5, cy - qh*0.5)`. Texture RGB is multiplied by `color` and alpha by `layer.alpha`. `blend == "normal"` performs straight-alpha-over; `blend == "additive"` adds `src_rgb * src_a` clamped to `1.0`. The canvas clears to `(clear_r, clear_g, clear_b, 1.0)`. Layers render in `scene.layers` order, so the FX post-pass (`FxParams` / `fx_*` from ADR-0006) chains over the composited RGBA frame on both native targets.

### 5. WebView Security Hardening (`core/web.blood` + native hosts)

- **Props**: `sanitize_web_props_json` requires a valid JSON object `<= 65536` bytes (`WEB_MAX_PROPS_BYTES`), rejects arrays/primitives/invalid JSON/NUL, and returns trimmed JSON.
- **Escaping**: `escape_json_for_js_string` escapes `\`, `'`, `"`, `\n`, `\r`, `\t`, `<`, `>`, `&`, control bytes `< 0x20`, and `U+2028`/`U+2029` (`\u2028`/`\u2029`), preventing `</script>` and JS line-separator breakouts.
- **Injection**: `build_web_props_js` emits `window.__BP_PROPS__ = JSON.parse('<escaped>'); window.__BLOODPAPER_PROPS__ = window.__BP_PROPS__;`. `build_web_pause_js` emits `window.__BP_PAUSED__ = <bool>; window.__BLOODPAPER_PAUSED__ = <bool>;`.
- **Targets**: `validate_web_target` allows local `.html`/`.htm` paths, `https://` with a non-empty host, and `http://localhost` / `http://127.0.0.1` with a strict boundary. It rejects `javascript:`, `data:`, `vbscript:`, `blob:`, any `file:` URL, non-local `http://`, protocol-relative `//`, NUL/control characters, and scheme-like local paths.
- **macOS (`WKWebView`, owned by L2-4B)**: use a non-persistent `WKWebsiteDataStore.nonPersistent()` configuration and a navigation sandbox restricted to the wallpaper root directory (rejecting navigation outside the root and non-local schemes); inject props/pause through `build_web_props_js` / `build_web_pause_js`.
- **Windows 11 (owned by L2-4C)**: pure-C COM dynamic loader with zero new external DLL dependencies. Try `WebView2Loader.dll` first, then the Windows 11 inbox `EmbeddedBrowserWebView.dll`, resolving the WebView2 Runtime via the `EdgeUpdate\Clients` registry key `{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}` (`pv` + `location`). Run WebView2 on an STA helper thread; if the loader/runtime is absent, return `BP_ERR_UNSUPPORTED` cleanly without failing the daemon.
- **Predator verification (2026-12-25)**: Windows 11 `26H2` build `26300.10253` reports WebView2 Runtime `159.0.4402.78` at `C:\Program Files (x86)\Microsoft\EdgeWebView\Application\159.0.4402.78\EBWebView\x64\EmbeddedBrowserWebView.dll`. `llvm-objdump -p` confirms ordinal `7` exports `CreateWebViewEnvironmentWithOptionsInternal`; the full export list is `CreateSharedWebViewEnvironmentInternal` (6), `CreateWebViewEnvironmentWithOptionsInternal` (7), `DllCanUnloadNow` (8), `GetHandleVerifier` (9), plus the two decorated `IDataFieldVisitor@telemetry_client` constructors (1, 2). Live `file://` apply, props updates, pause/resume, outside-root navigation cancellation, bad-path rollback, and clean daemon shutdown pass on this runtime. `bloodpaper doctor` reports `BP_CAP_WEBVIEW=1`.

### 6. Curated Open 4K/8K Catalog (`core/catalog.blood`)

`builtin_open_catalog()` is static, offline, and deterministic: at least 10 curated entries spanning 4K/8K space, earth/nature, architecture/abstract, and MIT/CC0 built-in shaders (`kind: "shader"`, `builtin://` URLs). `sha256` stays empty until a verified fetch pins a concrete asset.

- **License whitelist**: `is_license_allowed` strictly allows only `Public Domain`, `US-PD`, `CC0-1.0`, `CC-BY-4.0`, `MIT`, `BSD-3-Clause`, and `Apache-2.0`. Any `CC BY-NC-SA`, `NC`, `ND`, `Proprietary`, `All Rights Reserved`, unknown, or empty value is rejected.
- **Host allowlist**: `is_open_host_allowed` allows only `https://` on `images-assets.nasa.gov`, `svs.gsfc.nasa.gov`, `stsci-opo.org`, `webbtelescope.org`, `upload.wikimedia.org`, `commons.wikimedia.org`, `science.nasa.gov`, `esahubble.org`, or `builtin://<id>`. Plain `http://`, `file://`, `javascript:`, credentials (`@`), backslashes, and arbitrary hosts are rejected.
- **CI**: catalog tests run 100% offline with zero network calls; `format_catalog_table` renders a deterministic pipe-delimited table.

## Consequences

- `core/scene.blood`, `core/web.blood`, and `core/catalog.blood` are pure Blood with unit tests covering pkg/model/material/tex/PNG loading, parallax motion, normal/additive blends, 64-layer and 256 MiB rejections, path traversal/NUL rejection, bundle roundtrip/export, XSS escaping, target validation, and catalog policy.
- `core.version()` is `"0.2.0"`; `app/app_tests.blood` asserts `"0.2.0"` and covers `BP_GUI_ITEM=0` precedence on this branch.
- Native scene/WebView implementations land in L2-4B (macOS) and L2-4C (Windows) against these locked contracts; no ABI v2 struct or existing function changes.
