# Wallpaper Engine Binary & JSON Formats (`v2.4.0`)

Implemented in safe pure Rust (`crates/bp-core/src/{pkg,tex,project,scene}.rs`), zero `unsafe`, zero FFI, grounded in RePKG reader layouts.

## `.pkg` Archive (`crates/bp-core/src/pkg.rs`)

- **Magic**: `i32` LE length (max 32) + UTF-8 string (`PKGV0001` or `PKGV0002`).
- **Entry table**: `i32` LE `entry_count` (`<= 65536`), followed by `entry_count` records:
  - `i32` LE path length (max 255) + UTF-8 `full_path` (sanitized against empty paths, leading `/` or `\`, drive prefixes `C:` including `./C:/...`, `..` segments, and NUL bytes).
  - `i32` LE `offset` (relative to `data_start`, immediately after the entry table).
  - `i32` LE `length`.
- **Bounds check**: `data_start + offset + length <= data.len()` using overflow-safe subtraction.
- **Zero-copy index**: `parse_pkg_index` validates the entry table and returns zero-copy `PkgEntrySpan`s; `pkg_index_read` extracts individual entries without copying the whole archive. `PKG_MAX_TOTAL_BYTES` caps copied payloads at `512 MiB`.

## `.tex` Texture (`crates/bp-core/src/tex.rs`)

1. **Magics**: NUL-terminated `"TEXV0005"`, then NUL-terminated `"TEXI0001"`.
2. **Header (28 bytes, LE)**: `format: i32` (`0=RGBA8888, 4=DXT5, 6=DXT3, 7=DXT1, 8=RG88, 9=R8`), `flags: u32` (`1=NoInterpolation, 2=ClampUVs, 4=IsGif, 32=IsVideoTexture`), `texture_width`, `texture_height`, `image_width`, `image_height`, `unk0`.
3. **Container**: NUL-terminated `TEXB0001..TEXB0004`, `image_count: i32` (`<= 256`).
   - `TEXB0003`: reads `image_format: i32` (`FreeImageFormat`: `-1=raw, 2=JPEG, 13=PNG, 25=GIF, 35=MP4`).
   - `TEXB0004`: reads `image_format: i32`, `is_video_mp4: i32`. If `image_format == -1 && is_video_mp4 == 1`, treats as `FIF_MP4 (35)`. Otherwise parses mipmaps as V3.
4. **Mipmaps** (`mipmap_count <= 32`):
   - V1: `w, h, byte_count, bytes`.
   - V2/V3: `w, h, is_lz4 (==1), decompressed_size, byte_count, bytes`.
   - V4 (MP4): `param1 (==1), param2 (==2), condition_json (NUL-str), param3 (==1), w, h, is_lz4, decompressed_size, byte_count, bytes`.
5. **Decompression & decoding**: `lz4_flex` block decompression (per-mip cap `64 MiB`), pure-Rust decoders for `RGBA8888`, `RG88`, `R8`, `DXT1` (BC1), `DXT3` (BC2), `DXT5` (BC3) with direct GPU pass-through where supported. Encoded images and `FIF_MP4` pass through cleanly.
6. **Hardening**: preflight accounts every image/mipmap before allocation, caps total decompressed bytes at `256 MiB`, validates raster dimensions at `16384×16384`, and uses checked byte-size math in DXT/RGBA/RG88/R8 decoders.

## `project.json` & `scene.json` (`crates/bp-core/src/{project,scene}.rs`)

- **`project.json`**: tolerant JSON parsing (`serde_json`) ignoring unknown Workshop fields. Extracts `title`, `description`, `file`, `type`, `preview`, `workshopid`, `tags`, and `general.properties` (`name`, `text`, `type`, `value`, `min`, `max`).
- **`scene.json` & `.bp-scene.json`**:
  - `crates/bp-core/src/scene.rs` parses loose `scene.json` / `.bp-scene.json` bundles and `.pkg` archives directly via `parse_pkg_index` + `pkg_index_read`.
  - Pre-decode caps enforced in `bp-core` and natively on both macOS (`CGImageSourceCopyPropertiesAtIndex`) and Windows (WIC `GetSize`): `SCENE_MAX_LAYERS = 64`, `SCENE_MAX_TEX_BYTES = 256 MiB` cumulative, `SCENE_MAX_DIM = 16384`.
  - Shared parallax + normal/additive blend math runs identically across CPU (`composite_scene_rgba_at`), Metal (`bp_mac_scene.m`), and D3D11 (`bp_win_scene.c`) with live FX chaining.
- **Workshop discovery**: `parse_steam_library_folders_vdf` reads all Steam library `path` values with Windows unescaping and deduplication; CLI and GUI use `discover_workshop_roots` plus `cfg.custom_dirs` (`rastra import <dir>`).
- **Container caveat**: `.webm` and `.mkv` are forwarded to `AVFoundation` on macOS, which generally does not support them natively; use `.mp4`/`.mov` (H.264/HEVC) for cross-platform looping video.
- **Scope boundary**: `SceneScript`/QuickJS and proprietary 3D particle systems remain out of scope.

## Synthetic Test Fixtures

Unit tests in `crates/bp-core` construct minimal synthetic `.pkg`, `.tex`, `project.json`, `scene.json`, and `libraryfolders.vdf` payloads inline. Never commit copyrighted Steam Workshop assets.
