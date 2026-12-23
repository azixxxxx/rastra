# Wallpaper Engine Binary & JSON Formats

Implemented in pure Blood (`core/`), zero FFI, grounded in RePKG reader layouts.

## `.pkg` Archive (`core/pkg_archive.blood`)

- **Magic**: `i32` LE length (max 32) + UTF-8 string (`PKGV0001` or `PKGV0002`).
- **Entry table**: `i32` LE `entry_count` (`<= 65536`), followed by `entry_count` records:
  - `i32` LE path length (max 255) + UTF-8 `full_path` (sanitized against empty paths, leading `/` or `\`, drive prefixes `C:`, `..` segments, and NUL bytes).
  - `i32` LE `offset` (relative to `data_start`, immediately after the entry table).
  - `i32` LE `length`.
- **Bounds check**: `data_start + offset + length <= data.len()` using overflow-safe subtraction.
- **Defect C2 (P1)**: `parse_pkg` currently copies every entry payload via `push_slice`, and `extract_pkg` calls `.clone()` again (3x RAM copy). Fix in `v0.4`: store `(offset, length)` index over the backing buffer (zero-copy view slices) and stream directly to disk.

## `.tex` Texture (`core/tex.blood`)

1. **Magics**: NUL-terminated `"TEXV0005"`, then NUL-terminated `"TEXI0001"`.
2. **Header (28 bytes, LE)**: `format: i32` (`0=RGBA8888, 4=DXT5, 6=DXT3, 7=DXT1, 8=RG88, 9=R8`), `flags: u32` (`1=NoInterpolation, 2=ClampUVs, 4=IsGif, 32=IsVideoTexture`), `texture_width`, `texture_height`, `image_width`, `image_height`, `unk0`.
3. **Container**: NUL-terminated `TEXB0001..TEXB0004`, `image_count: i32` (`<= 256`).
   - `TEXB0003`: reads `image_format: i32` (`FreeImageFormat`: `-1=raw, 2=JPEG, 13=PNG, 25=GIF, 35=MP4`).
   - `TEXB0004`: reads `image_format: i32`, `is_video_mp4: i32`. If `image_format == -1 && is_video_mp4 == 1`, treats as `FIF_MP4 (35)`. Otherwise parses mipmaps as V3.
4. **Mipmaps** (`mipmap_count <= 32`):
   - V1: `w, h, byte_count, bytes`.
   - V2/V3: `w, h, is_lz4 (==1), decompressed_size, byte_count, bytes`.
   - V4 (MP4): `param1 (==1), param2 (==2), condition_json (NUL-str), param3 (==1), w, h, is_lz4, decompressed_size, byte_count, bytes`.
5. **Decompression & decoding**: `lz4.decompress_block` (per-mip cap 64 MiB), pure-Blood decoders for `RGBA8888`, `RG88`, `R8`, `DXT1` (BC1), `DXT3` (BC2), `DXT5` (BC3). Encoded images and `FIF_MP4` pass through as `DecodedTex.EncodedImage` / `DecodedTex.VideoMp4`.
- **Defect C1 (P1)**: no **total** decompression cap across all images/mipmaps, and `parse_tex` eagerly decompresses everything (OOM bomb risk on untrusted Workshop `.tex`). Fix in `v0.4`: enforce `TEX_MAX_TOTAL_BYTES = 256 MiB` and add lazy primary-mipmap decoding (`parse_tex_primary_only`).

## `project.json` & `scene.json` (`core/project.blood`)

- **`project.json`**: tolerant DOM parsing (`std.json.Value.parse`) ignoring unknown Workshop fields. Extracts `title`, `description`, `file`, `type`, `preview`, `workshopid`, `tags`, and `general.properties` (`name`, `text`, `type`, `value`, `min`, `max`).
- **`scene.json`**: extracts `general.clearcolor`, `general.orthogonalprojection.{width,height}`, and `objects[]` (`name`, `image`, `origin`, `scale`, `alpha`, `visible`, `parallaxDepth`).
- **Defects C3 & C4 (P1)**:
  - `C3`: Scene wallpapers declare `"file": "scene.json"` while the actual file resides inside `scene.pkg`. Also `wallpaper_type_from_str` defaults unknown types to `.Scene`, masking unrecognized types. And `core/engine.blood`'s `composite_scene_rgba` is not yet wired into `app/main.blood`'s `cmd_play`.
  - `C4`: macOS Steam path (`~/Library/Application Support/Steam/steamapps/workshop/content/431960`) stays empty unless downloaded via `steamcmd +@sSteamCmdForcePlatformType windows`. Windows path is hardcoded to `C:\Program Files (x86)\Steam\...` instead of parsing Steam's `libraryfolders.vdf`.
- **Container caveat (C5)**: `.webm` and `.mkv` are currently forwarded to `AVFoundation` on macOS, which generally does not support them natively (verify on macOS 15+).

## Golden Test Fixtures (`tests/fixtures/`, planned `v0.4`)

Keep tiny licensed synthetic fixtures (`<= 1 MB` total) in `tests/fixtures/` for `.pkg` (V1/V2), `.tex` (RGBA8+LZ4, DXT1/3/5, V4 MP4), `project.json`, `scene.json`, and `libraryfolders.vdf`. Never commit copyrighted Steam Workshop assets.
