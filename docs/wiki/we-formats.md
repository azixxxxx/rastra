# Wallpaper Engine Binary & JSON Formats

Implemented in pure Blood (`core/`), zero FFI, grounded in RePKG reader layouts.

## `.pkg` Archive (`core/pkg_archive.blood`)

- **Magic**: `i32` LE length (max 32) + UTF-8 string (`PKGV0001` or `PKGV0002`).
- **Entry table**: `i32` LE `entry_count` (`<= 65536`), followed by `entry_count` records:
  - `i32` LE path length (max 255) + UTF-8 `full_path` (sanitized against empty paths, leading `/` or `\`, drive prefixes `C:`, `..` segments, and NUL bytes).
  - `i32` LE `offset` (relative to `data_start`, immediately after the entry table).
  - `i32` LE `length`.
- **Bounds check**: `data_start + offset + length <= data.len()` using overflow-safe subtraction.
- **C2 fixed in `v0.1.1`**: `parse_pkg_index` validates the entry table and returns zero-copy `PkgEntrySpan`s. `parse_pkg` caps copied payloads at 512 MiB; inspection and `scene.json` reads use the index without copying archive payloads.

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
- **C1 fixed in `v0.1.1`**: preflight accounts every image/mipmap before allocation, caps total decompressed bytes at 256 MiB, validates raster dimensions at 16384x16384, and uses checked byte-size math in DXT/RGBA/RG88/R8 decoders.

## `project.json` & `scene.json` (`core/project.blood`)

- **`project.json`**: tolerant DOM parsing (`std.json.Value.parse`) ignoring unknown Workshop fields. Extracts `title`, `description`, `file`, `type`, `preview`, `workshopid`, `tags`, and `general.properties` (`name`, `text`, `type`, `value`, `min`, `max`).
- **`scene.json`**: extracts `general.clearcolor`, `general.orthogonalprojection.{width,height}`, and `objects[]` (`name`, `image`, `origin`, `scale`, `alpha`, `visible`, `parallaxDepth`).
- **C3/C4 status in `v0.1.1`**:
  - `C3`: scanning falls back to `scene.pkg` when `scene.json` is absent; inspection and `cmd_play` parse `scene.json` directly from the archive. Scene compositor playback and unknown-type handling remain later work.
  - `C4`: `parse_steam_library_folders_vdf` reads all Steam library `path` values with Windows unescaping and deduplication; CLI and GUI use `discover_workshop_roots`.
- **Container caveat (C5)**: `.webm` and `.mkv` are currently forwarded to `AVFoundation` on macOS, which generally does not support them natively (verify on macOS 15+).

## Golden Test Fixtures (`tests/fixtures/`, planned `v0.4`)

Keep tiny licensed synthetic fixtures (`<= 1 MB` total) in `tests/fixtures/` for `.pkg` (V1/V2), `.tex` (RGBA8+LZ4, DXT1/3/5, V4 MP4), `project.json`, `scene.json`, and `libraryfolders.vdf`. Never commit copyrighted Steam Workshop assets.
