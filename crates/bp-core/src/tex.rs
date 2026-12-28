//! Wallpaper Engine `.tex` parser (`TEXV0005`/`TEXI0001`/`TEXB0001..0004`) with
//! direct `BC1`/`BC2`/`BC3` compressed GPU pass-through (`ADR-0006`).

use crate::binary::{
    MAX_TEX_FILE_BYTES, ParseError, parse_err, push_i32_le, push_nul_str, push_u32_le, read_i32_le,
    read_nul_str, read_u32_le,
};

/// Maximum mipmap count accepted in a `.tex` image.
pub const TEX_MAX_MIPMAPS: usize = 32;

/// Maximum image count accepted in a `.tex` container.
pub const TEX_MAX_IMAGES: usize = 256;

/// Maximum decompressed mipmap byte count (64 MiB).
pub const TEX_MAX_DECOMPRESSED: u64 = 67_108_864;

/// Maximum total decompressed bytes across one `.tex` file (256 MiB).
pub const TEX_MAX_TOTAL_DECOMPRESSED: u64 = 268_435_456;

/// Maximum accepted width or height for a raster mipmap.
pub const TEX_MAX_DIM: u32 = 16384;

/// TexFlags bitmask constants from Wallpaper Engine.
pub const TEX_FLAG_NO_INTERPOLATION: u32 = 1;
pub const TEX_FLAG_CLAMP_UVS: u32 = 2;
pub const TEX_FLAG_IS_GIF: u32 = 4;
pub const TEX_FLAG_IS_VIDEO_TEXTURE: u32 = 32;

/// FreeImageFormat numeric IDs relevant to Wallpaper Engine `TEXB0003`/`TEXB0004`.
pub const FIF_UNKNOWN: i32 = -1;
pub const FIF_JPEG: i32 = 2;
pub const FIF_PNG: i32 = 13;
pub const FIF_GIF: i32 = 25;
pub const FIF_MP4: i32 = 35;

/// Pixel format stored inside a Wallpaper Engine `.tex` header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TexFormat {
    Rgba8888,
    Dxt5,
    Dxt3,
    Dxt1,
    Rg88,
    R8,
}

impl TexFormat {
    pub fn from_i32(v: i32) -> Result<Self, ParseError> {
        match v {
            0 => Ok(Self::Rgba8888),
            4 => Ok(Self::Dxt5),
            6 => Ok(Self::Dxt3),
            7 => Ok(Self::Dxt1),
            8 => Ok(Self::Rg88),
            9 => Ok(Self::R8),
            _ => Err(parse_err(format!("unsupported TexFormat id: {v}"), 0)),
        }
    }

    pub fn to_i32(self) -> i32 {
        match self {
            Self::Rgba8888 => 0,
            Self::Dxt5 => 4,
            Self::Dxt3 => 6,
            Self::Dxt1 => 7,
            Self::Rg88 => 8,
            Self::R8 => 9,
        }
    }
}

/// Parsed `.tex` header (`TEXI0001` block).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TexHeader {
    pub format: TexFormat,
    pub flags: u32,
    pub texture_width: u32,
    pub texture_height: u32,
    pub image_width: u32,
    pub image_height: u32,
    pub unk0: u32,
}

/// One mipmap level decoded from disk (LZ4 already decompressed if flagged).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexMipmap {
    pub width: u32,
    pub height: u32,
    pub was_lz4: bool,
    pub bytes: Vec<u8>,
}

/// One image slot inside a `.tex` container.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexImage {
    pub mipmaps: Vec<TexMipmap>,
}

/// Full parsed `.tex` container (`TEXV0005` + `TEXI0001` + `TEXB0001..0004`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TexFile {
    pub container_version: u32,
    pub image_format: i32,
    pub header: TexHeader,
    pub images: Vec<TexImage>,
}

/// Block-compressed GPU texture format (`BC1` = DXT1, `BC2` = DXT3, `BC3` = DXT5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BcFormat {
    Bc1,
    Bc2,
    Bc3,
}

/// Ready-to-use decoded payload for the primary mipmap of a `.tex` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodedTex {
    Rgba {
        width: u32,
        height: u32,
        pixels: Vec<u8>,
    },
    EncodedImage {
        image_format: i32,
        bytes: Vec<u8>,
    },
    VideoMp4 {
        bytes: Vec<u8>,
    },
    /// Direct compressed GPU pass-through (`BC1`/`BC2`/`BC3`) without CPU decompression.
    CompressedBc {
        format: BcFormat,
        width: u32,
        height: u32,
        blocks: Vec<u8>,
    },
}

#[derive(Debug, Clone, Copy)]
struct TexMipMeta {
    width: u32,
    height: u32,
    is_lz4: bool,
    expected_len: u64,
    payload_len: u64,
    payload_pos: u64,
}

fn tex_validate_raster_dims(w: u32, h: u32, offset: u64) -> Result<(), ParseError> {
    if w == 0 || h == 0 || w > TEX_MAX_DIM || h > TEX_MAX_DIM {
        return Err(parse_err(
            format!("invalid raster mipmap dimensions: {w}x{h}"),
            offset,
        ));
    }
    Ok(())
}

fn tex_account_bytes(total: &mut u64, n: u64, offset: u64) -> Result<(), ParseError> {
    if n > TEX_MAX_TOTAL_DECOMPRESSED - *total {
        return Err(parse_err(
            format!("total decompressed tex bytes exceed limit {TEX_MAX_TOTAL_DECOMPRESSED}"),
            offset,
        ));
    }
    *total += n;
    Ok(())
}

fn tex_checked_bytes(
    w: u32,
    h: u32,
    bytes_per_pixel: u64,
    limit: u64,
    offset: u64,
) -> Result<u64, ParseError> {
    tex_validate_raster_dims(w, h, offset)?;
    let wu = w as u64;
    let hu = h as u64;
    if bytes_per_pixel == 0 || hu == 0 || wu > limit / hu / bytes_per_pixel {
        return Err(parse_err("decoded tex image exceeds byte limit", offset));
    }
    Ok(wu * hu * bytes_per_pixel)
}

fn read_tex_mip_meta(data: &[u8], pos: &mut u64, version: u32) -> Result<TexMipMeta, ParseError> {
    if version == 1 {
        let w = read_u32_le(data, *pos)?;
        *pos += 4;
        let h = read_u32_le(data, *pos)?;
        *pos += 4;
        let n_i = read_i32_le(data, *pos)?;
        *pos += 4;
        if n_i < 0 {
            return Err(parse_err("negative mipmap byte count", *pos - 4));
        }
        let n = n_i as u64;
        if n > TEX_MAX_DECOMPRESSED {
            return Err(parse_err("mipmap byte count exceeds 64 MiB", *pos - 4));
        }
        return Ok(TexMipMeta {
            width: w,
            height: h,
            is_lz4: false,
            expected_len: n,
            payload_len: n,
            payload_pos: *pos,
        });
    }
    if version == 4 {
        let p1 = read_i32_le(data, *pos)?;
        *pos += 4;
        if p1 != 1 {
            return Err(parse_err(
                format!("TEXB0004 unexpected param1: {p1}"),
                *pos - 4,
            ));
        }
        let p2 = read_i32_le(data, *pos)?;
        *pos += 4;
        if p2 != 2 {
            return Err(parse_err(
                format!("TEXB0004 unexpected param2: {p2}"),
                *pos - 4,
            ));
        }
        let _cond_json = read_nul_str(data, pos, 4096)?;
        let p3 = read_i32_le(data, *pos)?;
        *pos += 4;
        if p3 != 1 {
            return Err(parse_err(
                format!("TEXB0004 unexpected param3: {p3}"),
                *pos - 4,
            ));
        }
        let w = read_u32_le(data, *pos)?;
        *pos += 4;
        let h = read_u32_le(data, *pos)?;
        *pos += 4;
        let is_lz4 = read_i32_le(data, *pos)? == 1;
        *pos += 4;
        let decomp_i = read_i32_le(data, *pos)?;
        *pos += 4;
        if decomp_i < 0 {
            return Err(parse_err("negative decompressed size", *pos - 4));
        }
        let expected_len = decomp_i as u64;
        let n_i = read_i32_le(data, *pos)?;
        *pos += 4;
        if n_i < 0 {
            return Err(parse_err("negative mipmap byte count", *pos - 4));
        }
        let n = n_i as u64;
        if n > TEX_MAX_DECOMPRESSED {
            return Err(parse_err("mipmap byte count exceeds 64 MiB", *pos - 4));
        }
        return Ok(TexMipMeta {
            width: w,
            height: h,
            is_lz4,
            expected_len,
            payload_len: n,
            payload_pos: *pos,
        });
    }
    let w = read_u32_le(data, *pos)?;
    *pos += 4;
    let h = read_u32_le(data, *pos)?;
    *pos += 4;
    let is_lz4 = read_i32_le(data, *pos)? == 1;
    *pos += 4;
    let decomp_i = read_i32_le(data, *pos)?;
    *pos += 4;
    if decomp_i < 0 {
        return Err(parse_err("negative decompressed size", *pos - 4));
    }
    let expected_len = decomp_i as u64;
    let n_i = read_i32_le(data, *pos)?;
    *pos += 4;
    if n_i < 0 {
        return Err(parse_err("negative mipmap byte count", *pos - 4));
    }
    let n = n_i as u64;
    if n > TEX_MAX_DECOMPRESSED {
        return Err(parse_err("mipmap byte count exceeds 64 MiB", *pos - 4));
    }
    Ok(TexMipMeta {
        width: w,
        height: h,
        is_lz4,
        expected_len,
        payload_len: n,
        payload_pos: *pos,
    })
}

fn preflight_tex_mipmaps(
    data: &[u8],
    pos: &mut u64,
    version: u32,
    image_format: i32,
    image_count: usize,
) -> Result<u64, ParseError> {
    let mut total: u64 = 0;
    for _ in 0..image_count {
        let mip_count_i = read_i32_le(data, *pos)?;
        *pos += 4;
        if mip_count_i < 0 {
            return Err(parse_err("negative mipmap count", *pos - 4));
        }
        let mip_count = mip_count_i as usize;
        if mip_count > TEX_MAX_MIPMAPS {
            return Err(parse_err(
                format!("mipmap count {mip_count} exceeds limit"),
                *pos - 4,
            ));
        }
        for _ in 0..mip_count {
            let meta = read_tex_mip_meta(data, pos, version)?;
            if version != 4 && image_format == FIF_UNKNOWN {
                tex_validate_raster_dims(meta.width, meta.height, meta.payload_pos)?;
            }
            if meta.is_lz4 && meta.expected_len > TEX_MAX_DECOMPRESSED {
                return Err(parse_err(
                    format!("decompressed size {} exceeds limit", meta.expected_len),
                    meta.payload_pos,
                ));
            }
            let accounted = if meta.is_lz4 {
                meta.expected_len
            } else {
                meta.payload_len
            };
            tex_account_bytes(&mut total, accounted, meta.payload_pos)?;
            let total_len = data.len() as u64;
            if meta.payload_pos > total_len || meta.payload_len > total_len - meta.payload_pos {
                return Err(parse_err("truncated mipmap payload", meta.payload_pos));
            }
            *pos = meta.payload_pos + meta.payload_len;
        }
    }
    Ok(total)
}

fn tex_payload_slice(data: &[u8], meta: TexMipMeta) -> Result<&[u8], ParseError> {
    let total_len = data.len() as u64;
    if meta.payload_pos > total_len || meta.payload_len > total_len - meta.payload_pos {
        return Err(parse_err("truncated mipmap payload", meta.payload_pos));
    }
    let start = usize::try_from(meta.payload_pos)
        .map_err(|_| parse_err("mipmap payload offset overflow", meta.payload_pos))?;
    let len = usize::try_from(meta.payload_len)
        .map_err(|_| parse_err("mipmap payload length overflow", meta.payload_pos))?;
    let end = start
        .checked_add(len)
        .ok_or_else(|| parse_err("mipmap payload span overflow", meta.payload_pos))?;
    data.get(start..end)
        .ok_or_else(|| parse_err("truncated mipmap payload", meta.payload_pos))
}

fn maybe_decompress_lz4(
    raw: &[u8],
    is_lz4: bool,
    expected_len: u64,
) -> Result<Vec<u8>, ParseError> {
    if !is_lz4 {
        return Ok(raw.to_vec());
    }
    if expected_len > TEX_MAX_DECOMPRESSED {
        return Err(parse_err(
            format!("decompressed size {expected_len} exceeds limit"),
            0,
        ));
    }
    let expected =
        usize::try_from(expected_len).map_err(|_| parse_err("decompressed size overflow", 0))?;
    let decoded = lz4_flex::block::decompress(raw, expected)
        .map_err(|e| parse_err(format!("LZ4 decompress failed: {e}"), 0))?;
    if decoded.len() as u64 != expected_len {
        return Err(parse_err(
            format!(
                "LZ4 output size mismatch: got {}, expected {expected_len}",
                decoded.len()
            ),
            0,
        ));
    }
    Ok(decoded)
}

/// Parse a Wallpaper Engine `.tex` binary buffer (`TEXV0005` / `TEXI0001` / `TEXB0001..0004`).
pub fn parse_tex(data: &[u8]) -> Result<TexFile, ParseError> {
    parse_tex_with_budget(data, MAX_TEX_FILE_BYTES as usize)
}

/// Parse `.tex` while enforcing a caller-supplied cumulative decoded-byte budget.
pub fn parse_tex_with_budget(data: &[u8], max_total_bytes: usize) -> Result<TexFile, ParseError> {
    let mut pos = 0u64;
    let magic1 = read_nul_str(data, &mut pos, 16)?;
    if magic1 != "TEXV0005" {
        return Err(parse_err(format!("unsupported tex magic1: {magic1}"), 0));
    }
    let magic2 = read_nul_str(data, &mut pos, 16)?;
    if magic2 != "TEXI0001" {
        return Err(parse_err(format!("unsupported tex magic2: {magic2}"), pos));
    }

    let fmt_i = read_i32_le(data, pos)?;
    pos += 4;
    let flags = read_u32_le(data, pos)?;
    pos += 4;
    let tex_w = read_u32_le(data, pos)?;
    pos += 4;
    let tex_h = read_u32_le(data, pos)?;
    pos += 4;
    let img_w = read_u32_le(data, pos)?;
    pos += 4;
    let img_h = read_u32_le(data, pos)?;
    pos += 4;
    let unk0 = read_u32_le(data, pos)?;
    pos += 4;
    let format = TexFormat::from_i32(fmt_i)?;

    let header = TexHeader {
        format,
        flags,
        texture_width: tex_w,
        texture_height: tex_h,
        image_width: img_w,
        image_height: img_h,
        unk0,
    };

    let container_pos = pos;
    let container_magic = read_nul_str(data, &mut pos, 16)?;
    let img_count_i = read_i32_le(data, pos)?;
    pos += 4;
    if img_count_i < 0 {
        return Err(parse_err("negative image count", pos - 4));
    }
    let img_count = img_count_i as usize;
    if img_count > TEX_MAX_IMAGES {
        return Err(parse_err(
            format!("image count {img_count} exceeds limit"),
            pos - 4,
        ));
    }

    let mut version: u32;
    let mut image_format: i32 = FIF_UNKNOWN;
    match container_magic.as_str() {
        "TEXB0001" => version = 1,
        "TEXB0002" => version = 2,
        "TEXB0003" => {
            version = 3;
            image_format = read_i32_le(data, pos)?;
            pos += 4;
        }
        "TEXB0004" => {
            version = 4;
            image_format = read_i32_le(data, pos)?;
            pos += 4;
            let is_mp4 = read_i32_le(data, pos)?;
            pos += 4;
            if image_format == FIF_UNKNOWN && is_mp4 == 1 {
                image_format = FIF_MP4;
            }
            if image_format != FIF_MP4 {
                version = 3;
            }
        }
        _ => {
            return Err(parse_err(
                format!("unsupported tex container magic: {container_magic}"),
                container_pos,
            ));
        }
    }

    let mipmaps_pos = pos;
    let mut preflight_pos = pos;
    let total_bytes =
        preflight_tex_mipmaps(data, &mut preflight_pos, version, image_format, img_count)?;
    if total_bytes > max_total_bytes as u64 {
        return Err(parse_err(
            format!("total decompressed tex bytes exceed caller budget {max_total_bytes}"),
            mipmaps_pos,
        ));
    }
    pos = mipmaps_pos;

    let mut images: Vec<TexImage> = Vec::with_capacity(img_count);
    for _ in 0..img_count {
        let mip_count_i = read_i32_le(data, pos)?;
        pos += 4;
        if mip_count_i < 0 {
            return Err(parse_err("negative mipmap count", pos - 4));
        }
        let mip_count = mip_count_i as usize;
        if mip_count > TEX_MAX_MIPMAPS {
            return Err(parse_err(
                format!("mipmap count {mip_count} exceeds limit"),
                pos - 4,
            ));
        }

        let mut mipmaps: Vec<TexMipmap> = Vec::with_capacity(mip_count);
        for _ in 0..mip_count {
            let meta = read_tex_mip_meta(data, &mut pos, version)?;
            let raw = tex_payload_slice(data, meta)?;
            pos = meta.payload_pos + meta.payload_len;
            let bytes = maybe_decompress_lz4(raw, meta.is_lz4, meta.expected_len)?;
            mipmaps.push(TexMipmap {
                width: meta.width,
                height: meta.height,
                was_lz4: meta.is_lz4,
                bytes,
            });
        }
        images.push(TexImage { mipmaps });
    }

    Ok(TexFile {
        container_version: version,
        image_format,
        header,
        images,
    })
}

/// Decode RGB565 into `(r, g, b)` 8-bit channels.
fn rgb565_to_rgb8(c: u16) -> (u8, u8, u8) {
    let r5 = ((c >> 11) & 0x1F) as u32;
    let g6 = ((c >> 5) & 0x3F) as u32;
    let b5 = (c & 0x1F) as u32;
    let r = ((r5 * 255 + 15) / 31) as u8;
    let g = ((g6 * 255 + 31) / 63) as u8;
    let b = ((b5 * 255 + 15) / 31) as u8;
    (r, g, b)
}

fn build_bc1_palette(c0: u16, c1: u16, allow_transparent: bool) -> [u8; 16] {
    let (r0, g0, b0) = rgb565_to_rgb8(c0);
    let (r1, g1, b1) = rgb565_to_rgb8(c1);
    let mut p: [u8; 16] = [r0, g0, b0, 255, r1, g1, b1, 255, 0, 0, 0, 255, 0, 0, 0, 255];
    if c0 > c1 || !allow_transparent {
        p[8] = ((2 * r0 as u32 + r1 as u32) / 3) as u8;
        p[9] = ((2 * g0 as u32 + g1 as u32) / 3) as u8;
        p[10] = ((2 * b0 as u32 + b1 as u32) / 3) as u8;
        p[11] = 255;
        p[12] = ((r0 as u32 + 2 * r1 as u32) / 3) as u8;
        p[13] = ((g0 as u32 + 2 * g1 as u32) / 3) as u8;
        p[14] = ((b0 as u32 + 2 * b1 as u32) / 3) as u8;
        p[15] = 255;
    } else {
        p[8] = ((r0 as u32 + r1 as u32) / 2) as u8;
        p[9] = ((g0 as u32 + g1 as u32) / 2) as u8;
        p[10] = ((b0 as u32 + b1 as u32) / 2) as u8;
        p[11] = 255;
        p[12] = 0;
        p[13] = 0;
        p[14] = 0;
        p[15] = 0;
    }
    p
}

fn build_bc3_alpha_palette(a0: u8, a1: u8) -> [u8; 8] {
    let mut a: [u8; 8] = [a0, a1, 0, 0, 0, 0, 0, 0];
    let x0 = a0 as u32;
    let x1 = a1 as u32;
    if a0 > a1 {
        a[2] = ((6 * x0 + x1) / 7) as u8;
        a[3] = ((5 * x0 + 2 * x1) / 7) as u8;
        a[4] = ((4 * x0 + 3 * x1) / 7) as u8;
        a[5] = ((3 * x0 + 4 * x1) / 7) as u8;
        a[6] = ((2 * x0 + 5 * x1) / 7) as u8;
        a[7] = ((x0 + 6 * x1) / 7) as u8;
    } else {
        a[2] = ((4 * x0 + x1) / 5) as u8;
        a[3] = ((3 * x0 + 2 * x1) / 5) as u8;
        a[4] = ((2 * x0 + 3 * x1) / 5) as u8;
        a[5] = ((x0 + 4 * x1) / 5) as u8;
        a[6] = 0;
        a[7] = 255;
    }
    a
}

fn decode_dxt_blocks_with_budget(
    src: &[u8],
    w: u32,
    h: u32,
    format: TexFormat,
    max_out_bytes: u64,
) -> Result<Vec<u8>, ParseError> {
    tex_validate_raster_dims(w, h, 0)?;
    let limit = max_out_bytes.min(TEX_MAX_DECOMPRESSED);
    let out_len = tex_checked_bytes(w, h, 4, limit, 0)?;
    let wu = w as u64;
    let hu = h as u64;
    let bw = wu.div_ceil(4);
    let bh = hu.div_ceil(4);
    let block_bytes: u64 = if format == TexFormat::Dxt1 { 8 } else { 16 };
    if bh == 0 || bw > TEX_MAX_DECOMPRESSED / bh / block_bytes {
        return Err(parse_err("DXT block payload exceeds limit", 0));
    }
    let need = bw * bh * block_bytes;
    if (src.len() as u64) < need {
        return Err(parse_err(
            format!("DXT payload truncated: need {need}, got {}", src.len()),
            0,
        ));
    }

    let mut out = vec![0u8; out_len as usize];

    for by in 0..bh {
        for bx in 0..bw {
            let base = ((by * bw + bx) * block_bytes) as usize;
            let color_off = if format == TexFormat::Dxt1 {
                base
            } else {
                base + 8
            };
            let color_src = src
                .get(color_off..color_off + 8)
                .ok_or_else(|| parse_err("DXT block out of bounds", 0))?;
            let c0 = u16::from_le_bytes([color_src[0], color_src[1]]);
            let c1 = u16::from_le_bytes([color_src[2], color_src[3]]);
            let bits = u32::from_le_bytes([color_src[4], color_src[5], color_src[6], color_src[7]]);
            let pal = build_bc1_palette(c0, c1, format == TexFormat::Dxt1);

            let mut alpha_pal: [u8; 8] = [255; 8];
            let mut alpha_bits: u64 = 0;
            if format == TexFormat::Dxt5 {
                let block = src
                    .get(base..base + 16)
                    .ok_or_else(|| parse_err("DXT5 block out of bounds", 0))?;
                alpha_pal = build_bc3_alpha_palette(block[0], block[1]);
                for k in 0..6usize {
                    alpha_bits |= (block[2 + k] as u64) << (k * 8);
                }
            } else if format == TexFormat::Dxt3 {
                src.get(base..base + 8)
                    .ok_or_else(|| parse_err("DXT3 alpha block out of bounds", 0))?;
            }

            for py in 0..4u64 {
                let y = by * 4 + py;
                if y >= hu {
                    continue;
                }
                for px in 0..4u64 {
                    let x = bx * 4 + px;
                    if x >= wu {
                        continue;
                    }
                    let p_idx = py * 4 + px;
                    let c_idx = (((bits >> (p_idx as u32 * 2)) & 3) as usize) * 4;
                    let mut alpha = pal[c_idx + 3];
                    if format == TexFormat::Dxt3 {
                        let a_byte = src[base + (p_idx / 2) as usize];
                        let nib = if (p_idx & 1) == 0 {
                            a_byte & 0x0F
                        } else {
                            (a_byte >> 4) & 0x0F
                        };
                        alpha = nib * 17;
                    } else if format == TexFormat::Dxt5 {
                        let a_idx = ((alpha_bits >> (p_idx * 3)) & 7) as usize;
                        alpha = alpha_pal[a_idx];
                    }
                    let dst = ((y * wu + x) * 4) as usize;
                    out[dst] = pal[c_idx];
                    out[dst + 1] = pal[c_idx + 1];
                    out[dst + 2] = pal[c_idx + 2];
                    out[dst + 3] = alpha;
                }
            }
        }
    }
    Ok(out)
}

/// Decompress a `BC1`/`BC2`/`BC3` block buffer into straight RGBA8 pixels on the CPU
/// while enforcing an explicit output byte cap (`<= TEX_MAX_DECOMPRESSED`) before allocation.
pub fn decompress_bc_to_rgba_with_budget(
    format: BcFormat,
    w: u32,
    h: u32,
    blocks: &[u8],
    max_out_bytes: u64,
) -> Result<Vec<u8>, ParseError> {
    let tex_format = match format {
        BcFormat::Bc1 => TexFormat::Dxt1,
        BcFormat::Bc2 => TexFormat::Dxt3,
        BcFormat::Bc3 => TexFormat::Dxt5,
    };
    decode_dxt_blocks_with_budget(blocks, w, h, tex_format, max_out_bytes)
}

/// Decompress a `BC1`/`BC2`/`BC3` block buffer into straight RGBA8 pixels on the CPU.
pub fn decompress_bc_to_rgba(
    format: BcFormat,
    w: u32,
    h: u32,
    blocks: &[u8],
) -> Result<Vec<u8>, ParseError> {
    decompress_bc_to_rgba_with_budget(format, w, h, blocks, TEX_MAX_DECOMPRESSED)
}

fn bc_format_for(format: TexFormat) -> Option<BcFormat> {
    match format {
        TexFormat::Dxt1 => Some(BcFormat::Bc1),
        TexFormat::Dxt3 => Some(BcFormat::Bc2),
        TexFormat::Dxt5 => Some(BcFormat::Bc3),
        _ => None,
    }
}

fn validate_bc_blocks(
    bc: BcFormat,
    w: u32,
    h: u32,
    blocks: &[u8],
    max_out_bytes: u64,
) -> Result<u64, ParseError> {
    tex_validate_raster_dims(w, h, 0)?;
    let limit = max_out_bytes.min(TEX_MAX_DECOMPRESSED);
    let wu = w as u64;
    let hu = h as u64;
    let bw = wu.div_ceil(4);
    let bh = hu.div_ceil(4);
    let block_bytes: u64 = if bc == BcFormat::Bc1 { 8 } else { 16 };
    if bh == 0 || bw > TEX_MAX_DECOMPRESSED / bh / block_bytes {
        return Err(parse_err("DXT block payload exceeds limit", 0));
    }
    // Keep the same decoded-RGBA limit as the CPU fallback without allocating pixels.
    tex_checked_bytes(w, h, 4, limit, 0)?;
    let need = bw * bh * block_bytes;
    if (blocks.len() as u64) < need {
        return Err(parse_err(
            format!("DXT payload truncated: need {need}, got {}", blocks.len()),
            0,
        ));
    }
    Ok(need)
}

/// Decode the primary image/mipmap of a parsed `TexFile` for direct GPU upload with a strict
/// decoded-output byte cap enforced before allocation.
pub fn decode_tex_primary_gpu_with_budget(
    tex: &TexFile,
    max_out_bytes: u64,
) -> Result<DecodedTex, ParseError> {
    let mip = tex
        .images
        .first()
        .and_then(|img| img.mipmaps.first())
        .ok_or_else(|| parse_err("tex file has no mipmaps", 0))?;
    if tex.image_format == FIF_UNKNOWN
        && let Some(bc) = bc_format_for(tex.header.format)
    {
        let need = validate_bc_blocks(bc, mip.width, mip.height, &mip.bytes, max_out_bytes)?;
        return Ok(DecodedTex::CompressedBc {
            format: bc,
            width: mip.width,
            height: mip.height,
            blocks: mip.bytes[..need as usize].to_vec(),
        });
    }
    decode_tex_primary_with_budget(tex, max_out_bytes)
}

/// Decode the primary image/mipmap of a parsed `TexFile` for direct GPU upload.
/// `Dxt1`/`Dxt3`/`Dxt5` return `DecodedTex::CompressedBc` (`BC1`/`BC2`/`BC3`)
/// without CPU decompression; other formats fall through to `decode_tex_primary`.
pub fn decode_tex_primary_gpu(tex: &TexFile) -> Result<DecodedTex, ParseError> {
    decode_tex_primary_gpu_with_budget(tex, TEX_MAX_DECOMPRESSED)
}

/// Decode the primary image/mipmap of a parsed `TexFile` into RGBA8, encoded image bytes, or MP4,
/// enforcing `max_out_bytes` (`<= TEX_MAX_DECOMPRESSED`) before allocating any decoded output buffer.
pub fn decode_tex_primary_with_budget(
    tex: &TexFile,
    max_out_bytes: u64,
) -> Result<DecodedTex, ParseError> {
    let mip = tex
        .images
        .first()
        .and_then(|img| img.mipmaps.first())
        .ok_or_else(|| parse_err("tex file has no mipmaps", 0))?;
    let mip_bytes = &mip.bytes;
    let w = mip.width;
    let h = mip.height;
    let limit = max_out_bytes.min(TEX_MAX_DECOMPRESSED);

    if tex.image_format == FIF_MP4 {
        if (mip_bytes.len() as u64) > limit {
            return Err(parse_err("tex MP4 payload exceeds decode budget", 0));
        }
        return Ok(DecodedTex::VideoMp4 {
            bytes: mip_bytes.clone(),
        });
    }
    if tex.image_format != FIF_UNKNOWN {
        if (mip_bytes.len() as u64) > limit {
            return Err(parse_err("tex encoded image exceeds decode budget", 0));
        }
        return Ok(DecodedTex::EncodedImage {
            image_format: tex.image_format,
            bytes: mip_bytes.clone(),
        });
    }

    let wu = w as u64;
    let hu = h as u64;
    let px_count = wu.checked_mul(hu).ok_or_else(|| parse_err("tex dimensions overflow", 0))?;
    match tex.header.format {
        TexFormat::Rgba8888 => {
            let need = tex_checked_bytes(w, h, 4, limit, 0)?;
            if (mip_bytes.len() as u64) < need {
                return Err(parse_err("RGBA8888 payload truncated", 0));
            }
            Ok(DecodedTex::Rgba {
                width: w,
                height: h,
                pixels: mip_bytes[..need as usize].to_vec(),
            })
        }
        TexFormat::Rg88 => {
            let out_len = tex_checked_bytes(w, h, 4, limit, 0)?;
            let need = tex_checked_bytes(w, h, 2, TEX_MAX_DECOMPRESSED, 0)?;
            if (mip_bytes.len() as u64) < need {
                return Err(parse_err("RG88 payload truncated", 0));
            }
            let mut out = Vec::with_capacity(out_len as usize);
            for i in 0..px_count {
                let base = (i * 2) as usize;
                out.push(mip_bytes[base]);
                out.push(mip_bytes[base + 1]);
                out.push(0);
                out.push(255);
            }
            Ok(DecodedTex::Rgba {
                width: w,
                height: h,
                pixels: out,
            })
        }
        TexFormat::R8 => {
            let out_len = tex_checked_bytes(w, h, 4, limit, 0)?;
            let need = tex_checked_bytes(w, h, 1, TEX_MAX_DECOMPRESSED, 0)?;
            if (mip_bytes.len() as u64) < need {
                return Err(parse_err("R8 payload truncated", 0));
            }
            let mut out = Vec::with_capacity(out_len as usize);
            for i in 0..px_count {
                let g = mip_bytes[i as usize];
                out.push(g);
                out.push(g);
                out.push(g);
                out.push(255);
            }
            Ok(DecodedTex::Rgba {
                width: w,
                height: h,
                pixels: out,
            })
        }
        TexFormat::Dxt1 | TexFormat::Dxt3 | TexFormat::Dxt5 => {
            let pixels =
                decode_dxt_blocks_with_budget(mip_bytes, w, h, tex.header.format, limit)?;
            Ok(DecodedTex::Rgba {
                width: w,
                height: h,
                pixels,
            })
        }
    }
}

/// Decode the primary image/mipmap of a parsed `TexFile` into RGBA8, encoded image bytes, or MP4.
pub fn decode_tex_primary(tex: &TexFile) -> Result<DecodedTex, ParseError> {
    decode_tex_primary_with_budget(tex, TEX_MAX_DECOMPRESSED)
}

/// Build a synthetic `.tex` file (used by unit tests and smoke tools).
pub fn build_tex_v2(
    format: TexFormat,
    w: u32,
    h: u32,
    payload: &[u8],
    compress_lz4: bool,
) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    push_nul_str(&mut out, "TEXV0005");
    push_nul_str(&mut out, "TEXI0001");
    push_i32_le(&mut out, format.to_i32());
    push_u32_le(&mut out, 0);
    push_u32_le(&mut out, w);
    push_u32_le(&mut out, h);
    push_u32_le(&mut out, w);
    push_u32_le(&mut out, h);
    push_u32_le(&mut out, 0);
    push_nul_str(&mut out, "TEXB0002");
    push_i32_le(&mut out, 1); // image_count
    push_i32_le(&mut out, 1); // mipmap_count
    push_u32_le(&mut out, w);
    push_u32_le(&mut out, h);
    let mut stored: Vec<u8> = Vec::new();
    let mut use_lz4 = false;
    if compress_lz4 {
        let comp = lz4_flex::block::compress(payload);
        if !comp.is_empty() {
            stored = comp;
            use_lz4 = true;
        }
    }
    if !use_lz4 {
        stored.extend_from_slice(payload);
    }
    push_i32_le(&mut out, if use_lz4 { 1 } else { 0 });
    push_i32_le(&mut out, payload.len() as i32);
    push_i32_le(&mut out, stored.len() as i32);
    out.extend_from_slice(&stored);
    out
}

/// Build a synthetic `TEXB0004` MP4 container (used by tests).
pub fn build_tex_v4_mp4(w: u32, h: u32, mp4_bytes: &[u8]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    push_nul_str(&mut out, "TEXV0005");
    push_nul_str(&mut out, "TEXI0001");
    push_i32_le(&mut out, TexFormat::Rgba8888.to_i32());
    push_u32_le(&mut out, TEX_FLAG_IS_VIDEO_TEXTURE);
    push_u32_le(&mut out, w);
    push_u32_le(&mut out, h);
    push_u32_le(&mut out, w);
    push_u32_le(&mut out, h);
    push_u32_le(&mut out, 0);
    push_nul_str(&mut out, "TEXB0004");
    push_i32_le(&mut out, 1); // image_count
    push_i32_le(&mut out, FIF_UNKNOWN);
    push_i32_le(&mut out, 1); // is_video_mp4
    push_i32_le(&mut out, 1); // mipmap_count
    push_i32_le(&mut out, 1); // param1
    push_i32_le(&mut out, 2); // param2
    push_nul_str(&mut out, ""); // condition_json
    push_i32_le(&mut out, 1); // param3
    push_u32_le(&mut out, w);
    push_u32_le(&mut out, h);
    push_i32_le(&mut out, 0); // uncompressed
    push_i32_le(&mut out, mp4_bytes.len() as i32);
    push_i32_le(&mut out, mp4_bytes.len() as i32);
    out.extend_from_slice(mp4_bytes);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::binary::{push_i32_str, push_u32_le};

    fn solid_rgba_bytes(w: usize, h: usize) -> Vec<u8> {
        let mut raw = Vec::with_capacity(w * h * 4);
        for i in 0..(w * h) {
            raw.push(((i * 3) % 256) as u8);
            raw.push(120);
            raw.push(240);
            raw.push(255);
        }
        raw
    }

    #[test]
    fn tex_rgba8888_lz4_roundtrip() {
        let raw = solid_rgba_bytes(8, 8);
        let bin = build_tex_v2(TexFormat::Rgba8888, 8, 8, &raw, true);
        let tex = parse_tex(&bin).expect("parse");
        assert_eq!(tex.header.format, TexFormat::Rgba8888);
        assert!(tex.images[0].mipmaps[0].was_lz4);
        match decode_tex_primary(&tex).expect("decode") {
            DecodedTex::Rgba {
                width,
                height,
                pixels,
            } => {
                assert_eq!(width, 8);
                assert_eq!(height, 8);
                assert_eq!(pixels.len(), 256);
                assert_eq!(&pixels[..4], &[0, 120, 240, 255]);
            }
            other => panic!("expected Rgba payload, got {other:?}"),
        }
    }

    #[test]
    fn parse_tex_with_budget_rejects_before_allocation() {
        let raw = solid_rgba_bytes(8, 8);
        let bin = build_tex_v2(TexFormat::Rgba8888, 8, 8, &raw, true);
        assert!(parse_tex_with_budget(&bin, raw.len() - 1).is_err());
        assert!(parse_tex_with_budget(&bin, raw.len()).is_ok());
        assert!(parse_tex(&bin).is_ok());
    }

    #[test]
    fn tex_dxt1_and_dxt5_decode_solid_block() {
        let dxt1: Vec<u8> = vec![0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0];
        let bin1 = build_tex_v2(TexFormat::Dxt1, 4, 4, &dxt1, false);
        let t1 = decode_tex_primary(&parse_tex(&bin1).expect("parse")).expect("decode");
        match t1 {
            DecodedTex::Rgba {
                width,
                height,
                pixels,
            } => {
                assert_eq!(width, 4);
                assert_eq!(height, 4);
                assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
            }
            other => panic!("expected Rgba from DXT1, got {other:?}"),
        }

        let dxt5: Vec<u8> = vec![128, 0, 0, 0, 0, 0, 0, 0, 0x1F, 0x00, 0x00, 0x00, 0, 0, 0, 0];
        let bin5 = build_tex_v2(TexFormat::Dxt5, 4, 4, &dxt5, false);
        let t5 = decode_tex_primary(&parse_tex(&bin5).expect("parse")).expect("decode");
        match t5 {
            DecodedTex::Rgba { pixels, .. } => {
                assert_eq!(&pixels[..4], &[0, 0, 255, 128]);
            }
            other => panic!("expected Rgba from DXT5, got {other:?}"),
        }
    }

    #[test]
    fn tex_dxt3_decodes_explicit_alpha_nibbles() {
        // alpha bytes: pixel 0 nibble = 0x0, pixel 1 nibble = 0x8 (136), pixel 2 = 0xF (255)
        let mut dxt3: Vec<u8> = vec![0x80, 0x0F, 0, 0, 0, 0, 0, 0];
        // pure red color block, index 0 for every pixel
        dxt3.extend_from_slice(&[0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0]);
        let bin = build_tex_v2(TexFormat::Dxt3, 4, 4, &dxt3, false);
        let tex = parse_tex(&bin).expect("parse");
        match decode_tex_primary(&tex).expect("decode") {
            DecodedTex::Rgba { pixels, .. } => {
                assert_eq!(pixels[0], 255);
                assert_eq!(pixels[1], 0);
                assert_eq!(pixels[2], 0);
                assert_eq!(pixels[3], 0);
                assert_eq!(pixels[7], 136);
                assert_eq!(pixels[11], 255);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tex_bc1_bc2_bc3_gpu_pass_through_matches_cpu() {
        let bc1 = vec![0x00, 0xF8, 0x00, 0x00, 0, 0, 0, 0];
        let bc2 = {
            let mut b = vec![0xFF; 8];
            b.extend_from_slice(&[0x1F, 0x00, 0x00, 0x00, 0, 0, 0, 0]);
            b
        };
        let bc3 = vec![128, 0, 0, 0, 0, 0, 0, 0, 0x1F, 0x00, 0x00, 0x00, 0, 0, 0, 0];

        for (tex_format, bc_format, payload) in [
            (TexFormat::Dxt1, BcFormat::Bc1, bc1),
            (TexFormat::Dxt3, BcFormat::Bc2, bc2),
            (TexFormat::Dxt5, BcFormat::Bc3, bc3),
        ] {
            let bin = build_tex_v2(tex_format, 4, 4, &payload, false);
            let tex = parse_tex(&bin).expect("parse");
            match decode_tex_primary_gpu(&tex).expect("gpu pass") {
                DecodedTex::CompressedBc {
                    format,
                    width,
                    height,
                    blocks,
                } => {
                    assert_eq!(format, bc_format);
                    assert_eq!(width, 4);
                    assert_eq!(height, 4);
                    assert_eq!(blocks, payload);
                }
                other => panic!("expected CompressedBc, got {other:?}"),
            }
            let cpu = decompress_bc_to_rgba(bc_format, 4, 4, &payload).expect("cpu decode");
            assert_eq!(cpu.len(), 4 * 4 * 4);
            let cpu_primary = decode_tex_primary(&tex).expect("primary");
            match cpu_primary {
                DecodedTex::Rgba { pixels, .. } => assert_eq!(pixels, cpu),
                other => panic!("expected Rgba, got {other:?}"),
            }
        }
    }

    #[test]
    fn tex_gpu_pass_through_validates_truncated_and_oversized_blocks() {
        let short = vec![0u8; 7];
        let tex = parse_tex(&build_tex_v2(TexFormat::Dxt1, 4, 4, &short, false)).expect("parse");
        assert!(decode_tex_primary_gpu(&tex).is_err());
        assert!(decompress_bc_to_rgba(BcFormat::Bc1, 4, 4, &short).is_err());

        let too_big = build_tex_v2(TexFormat::Dxt1, TEX_MAX_DIM + 1, 4, &[], false);
        assert!(parse_tex(&too_big).is_err());
        assert!(decompress_bc_to_rgba(BcFormat::Bc1, 0, 4, &[0u8; 8]).is_err());

        // Empty image list cannot be built via parser without image_count > 0; craft manually.
        let tex_empty = TexFile {
            container_version: 2,
            image_format: FIF_UNKNOWN,
            header: TexHeader {
                format: TexFormat::Dxt1,
                flags: 0,
                texture_width: 4,
                texture_height: 4,
                image_width: 4,
                image_height: 4,
                unk0: 0,
            },
            images: Vec::new(),
        };
        assert!(decode_tex_primary_gpu(&tex_empty).is_err());
        assert!(decode_tex_primary(&tex_empty).is_err());
    }

    #[test]
    fn tex_gpu_pass_through_falls_back_for_uncompressed_formats() {
        let raw = vec![1u8, 2, 3, 4];
        let bin = build_tex_v2(TexFormat::Rgba8888, 1, 1, &raw, false);
        let tex = parse_tex(&bin).expect("parse");
        match decode_tex_primary_gpu(&tex).expect("decode") {
            DecodedTex::Rgba { pixels, .. } => assert_eq!(pixels, raw),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tex_bc1_transparent_and_four_color_palette_modes() {
        // c0 <= c1 in BC1 selects the 3-color + transparent palette when allow_transparent.
        let dxt1: Vec<u8> = vec![0x00, 0x00, 0x00, 0xF8, 0xFF, 0xFF, 0xFF, 0xFF];
        let bin = build_tex_v2(TexFormat::Dxt1, 4, 4, &dxt1, false);
        let tex = parse_tex(&bin).expect("parse");
        match decode_tex_primary(&tex).expect("decode") {
            DecodedTex::Rgba { pixels, .. } => {
                // All indices = 3 -> transparent black.
                assert_eq!(&pixels[..4], &[0, 0, 0, 0]);
            }
            other => panic!("unexpected {other:?}"),
        }
        // DXT3 forces 4-color interpolation even when c0 <= c1.
        let mut dxt3 = vec![0xFF; 8];
        dxt3.extend_from_slice(&[0x00, 0x00, 0x00, 0xF8, 0xFF, 0xFF, 0xFF, 0xFF]);
        let rgba = decompress_bc_to_rgba(BcFormat::Bc2, 4, 4, &dxt3).expect("bc2");
        assert_eq!(rgba.len(), 64);
        assert_eq!(rgba[3], 255);
    }

    #[test]
    fn tex_bc3_alpha_palette_roundtrip_both_modes() {
        let pal_hi = build_bc3_alpha_palette(200, 100);
        assert_eq!(pal_hi[0], 200);
        assert_eq!(pal_hi[1], 100);
        assert_eq!(pal_hi[7], 114);
        let pal_lo = build_bc3_alpha_palette(100, 200);
        assert_eq!(pal_lo[6], 0);
        assert_eq!(pal_lo[7], 255);
        assert_eq!(pal_lo[2], 120);
    }

    #[test]
    fn tex_texb0004_mp4_detection() {
        let fake_mp4: Vec<u8> = vec![0, 0, 0, 0x18, b'f', b't', b'y', b'p'];
        let bin = build_tex_v4_mp4(1920, 1080, &fake_mp4);
        let tex = parse_tex(&bin).expect("parse");
        assert_eq!(tex.container_version, 4);
        assert_eq!(tex.image_format, FIF_MP4);
        match decode_tex_primary(&tex).expect("decode") {
            DecodedTex::VideoMp4 { bytes } => assert_eq!(bytes.len(), 8),
            other => panic!("expected VideoMp4, got {other:?}"),
        }
        match decode_tex_primary_gpu(&tex).expect("gpu") {
            DecodedTex::VideoMp4 { bytes } => assert_eq!(bytes.len(), 8),
            other => panic!("expected VideoMp4, got {other:?}"),
        }
    }

    #[test]
    fn tex_rejects_bad_magic_and_truncated_header() {
        let bad: Vec<u8> = b"BAD\0".to_vec();
        assert!(parse_tex(&bad).is_err());
        let mut truncated: Vec<u8> = Vec::new();
        push_nul_str(&mut truncated, "TEXV0005");
        push_nul_str(&mut truncated, "TEXI0001");
        assert!(parse_tex(&truncated).is_err());
    }

    #[test]
    fn tex_rejects_invalid_raster_dimensions_before_payload_allocation() {
        let empty: Vec<u8> = Vec::new();
        let zero_w = build_tex_v2(TexFormat::Rgba8888, 0, 4, &empty, false);
        assert!(parse_tex(&zero_w).is_err());
        let too_wide = build_tex_v2(TexFormat::Rgba8888, TEX_MAX_DIM + 1, 1, &empty, false);
        assert!(parse_tex(&too_wide).is_err());
    }

    #[test]
    fn tex_rejects_total_decompressed_budget_during_preflight() {
        let mut bin: Vec<u8> = Vec::new();
        push_nul_str(&mut bin, "TEXV0005");
        push_nul_str(&mut bin, "TEXI0001");
        push_i32_le(&mut bin, TexFormat::Rgba8888.to_i32());
        push_u32_le(&mut bin, 0);
        push_u32_le(&mut bin, 1);
        push_u32_le(&mut bin, 1);
        push_u32_le(&mut bin, 1);
        push_u32_le(&mut bin, 1);
        push_u32_le(&mut bin, 0);
        push_nul_str(&mut bin, "TEXB0002");
        push_i32_le(&mut bin, 1);
        push_i32_le(&mut bin, 5);
        for _ in 0..5 {
            push_u32_le(&mut bin, 1);
            push_u32_le(&mut bin, 1);
            push_i32_le(&mut bin, 1);
            push_i32_le(&mut bin, TEX_MAX_DECOMPRESSED as i32);
            push_i32_le(&mut bin, 1);
            bin.push(0);
        }
        assert!(parse_tex(&bin).is_err());
    }

    #[test]
    fn tex_rejects_excessive_mipmaps_images_and_lz4_size() {
        let mut many_mips: Vec<u8> = Vec::new();
        push_nul_str(&mut many_mips, "TEXV0005");
        push_nul_str(&mut many_mips, "TEXI0001");
        push_i32_le(&mut many_mips, 0);
        for _ in 0..5 {
            push_u32_le(&mut many_mips, 1);
        }
        push_nul_str(&mut many_mips, "TEXB0002");
        push_i32_le(&mut many_mips, 1);
        push_i32_le(&mut many_mips, (TEX_MAX_MIPMAPS + 1) as i32);
        assert!(parse_tex(&many_mips).is_err());

        let mut many_images: Vec<u8> = Vec::new();
        push_nul_str(&mut many_images, "TEXV0005");
        push_nul_str(&mut many_images, "TEXI0001");
        push_i32_le(&mut many_images, 0);
        for _ in 0..5 {
            push_u32_le(&mut many_images, 1);
        }
        push_nul_str(&mut many_images, "TEXB0002");
        push_i32_le(&mut many_images, (TEX_MAX_IMAGES + 1) as i32);
        assert!(parse_tex(&many_images).is_err());

        let mut lz4_too_big: Vec<u8> = Vec::new();
        push_nul_str(&mut lz4_too_big, "TEXV0005");
        push_nul_str(&mut lz4_too_big, "TEXI0001");
        push_i32_le(&mut lz4_too_big, 0);
        for _ in 0..5 {
            push_u32_le(&mut lz4_too_big, 1);
        }
        push_nul_str(&mut lz4_too_big, "TEXB0002");
        push_i32_le(&mut lz4_too_big, 1);
        push_i32_le(&mut lz4_too_big, 1);
        push_u32_le(&mut lz4_too_big, 1);
        push_u32_le(&mut lz4_too_big, 1);
        push_i32_le(&mut lz4_too_big, 1); // is_lz4
        push_i32_le(&mut lz4_too_big, (TEX_MAX_DECOMPRESSED + 1) as i32);
        push_i32_le(&mut lz4_too_big, 1);
        lz4_too_big.push(0);
        assert!(parse_tex(&lz4_too_big).is_err());
    }

    #[test]
    fn tex_decoders_reject_truncated_raster_and_dxt_blocks() {
        let short_rgba: Vec<u8> = vec![1, 2, 3];
        let rgba_bin = build_tex_v2(TexFormat::Rgba8888, 2, 2, &short_rgba, false);
        let rgba_tex = parse_tex(&rgba_bin).expect("parse");
        assert!(decode_tex_primary(&rgba_tex).is_err());

        let short_dxt: Vec<u8> = vec![0; 7];
        let dxt_bin = build_tex_v2(TexFormat::Dxt1, 4, 4, &short_dxt, false);
        let dxt_tex = parse_tex(&dxt_bin).expect("parse");
        assert!(decode_tex_primary(&dxt_tex).is_err());
        assert!(decode_tex_primary_gpu(&dxt_tex).is_err());
    }

    #[test]
    fn tex_rg88_and_r8_decode_to_rgba8() {
        let rg: Vec<u8> = vec![10, 20, 30, 40];
        let rg_bin = build_tex_v2(TexFormat::Rg88, 2, 1, &rg, false);
        match decode_tex_primary(&parse_tex(&rg_bin).expect("parse")).expect("decode") {
            DecodedTex::Rgba {
                width,
                height,
                pixels,
            } => {
                assert_eq!(width, 2);
                assert_eq!(height, 1);
                assert_eq!(&pixels[..4], &[10, 20, 0, 255]);
            }
            other => panic!("unexpected {other:?}"),
        }

        let r8: Vec<u8> = vec![77, 88];
        let r8_bin = build_tex_v2(TexFormat::R8, 2, 1, &r8, false);
        match decode_tex_primary(&parse_tex(&r8_bin).expect("parse")).expect("decode") {
            DecodedTex::Rgba { pixels, .. } => {
                assert_eq!(pixels[0], 77);
                assert_eq!(pixels[4], 88);
                assert_eq!(pixels[3], 255);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tex_mp4_metadata_is_not_treated_as_raster_dimensions() {
        let fake: Vec<u8> = vec![0, 0, 0, 0];
        let bin = build_tex_v4_mp4(0, 0, &fake);
        let tex = parse_tex(&bin).expect("parse");
        match decode_tex_primary(&tex).expect("decode") {
            DecodedTex::VideoMp4 { bytes } => assert_eq!(bytes.len(), 4),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn tex_texb0001_and_texb0003_containers_parse() {
        // TEXB0001 with a single 1x1 R8 mipmap.
        let mut v1: Vec<u8> = Vec::new();
        push_nul_str(&mut v1, "TEXV0005");
        push_nul_str(&mut v1, "TEXI0001");
        push_i32_le(&mut v1, TexFormat::R8.to_i32());
        push_u32_le(&mut v1, 0);
        push_u32_le(&mut v1, 1);
        push_u32_le(&mut v1, 1);
        push_u32_le(&mut v1, 1);
        push_u32_le(&mut v1, 1);
        push_u32_le(&mut v1, 0);
        push_nul_str(&mut v1, "TEXB0001");
        push_i32_le(&mut v1, 1);
        push_i32_le(&mut v1, 1);
        push_u32_le(&mut v1, 1);
        push_u32_le(&mut v1, 1);
        push_i32_le(&mut v1, 1);
        v1.push(200);
        let parsed_v1 = parse_tex(&v1).expect("TEXB0001");
        assert_eq!(parsed_v1.container_version, 1);
        assert_eq!(parsed_v1.images[0].mipmaps[0].bytes, vec![200]);

        // TEXB0003 carrying an encoded PNG payload.
        let png_payload = b"not-really-png";
        let mut v3: Vec<u8> = Vec::new();
        push_nul_str(&mut v3, "TEXV0005");
        push_nul_str(&mut v3, "TEXI0001");
        push_i32_le(&mut v3, TexFormat::Rgba8888.to_i32());
        push_u32_le(&mut v3, 0);
        push_u32_le(&mut v3, 0);
        push_u32_le(&mut v3, 0);
        push_u32_le(&mut v3, 0);
        push_u32_le(&mut v3, 0);
        push_u32_le(&mut v3, 0);
        push_nul_str(&mut v3, "TEXB0003");
        push_i32_le(&mut v3, 1);
        push_i32_le(&mut v3, FIF_PNG);
        push_i32_le(&mut v3, 1);
        push_u32_le(&mut v3, 0);
        push_u32_le(&mut v3, 0);
        push_i32_le(&mut v3, 0);
        push_i32_le(&mut v3, png_payload.len() as i32);
        push_i32_le(&mut v3, png_payload.len() as i32);
        v3.extend_from_slice(png_payload);
        let parsed_v3 = parse_tex(&v3).expect("TEXB0003");
        assert_eq!(parsed_v3.container_version, 3);
        assert_eq!(parsed_v3.image_format, FIF_PNG);
        match decode_tex_primary(&parsed_v3).expect("decode") {
            DecodedTex::EncodedImage {
                image_format,
                bytes,
            } => {
                assert_eq!(image_format, FIF_PNG);
                assert_eq!(bytes, png_payload.to_vec());
            }
            other => panic!("unexpected {other:?}"),
        }
        // TEXB0003 encoded images skip raster dimension validation.
        assert!(decode_tex_primary_gpu(&parsed_v3).is_ok());
    }

    #[test]
    fn tex_rejects_unknown_container_and_format_ids() {
        let mut bad_container: Vec<u8> = Vec::new();
        push_nul_str(&mut bad_container, "TEXV0005");
        push_nul_str(&mut bad_container, "TEXI0001");
        push_i32_le(&mut bad_container, 0);
        for _ in 0..5 {
            push_u32_le(&mut bad_container, 1);
        }
        push_nul_str(&mut bad_container, "TEXB9999");
        push_i32_le(&mut bad_container, 0);
        assert!(parse_tex(&bad_container).is_err());

        let bad_fmt = build_tex_v2(TexFormat::Rgba8888, 1, 1, &[0, 0, 0, 0], false);
        let mut copy = bad_fmt.clone();
        copy[18..22].copy_from_slice(&99i32.to_le_bytes());
        assert!(parse_tex(&copy).is_err());
        let mut trunc = Vec::new();
        push_i32_str(&mut trunc, "TEXV0005");
        assert!(parse_tex(&trunc).is_err());
    }

    #[test]
    fn tex_corrupt_lz4_payload_is_rejected() {
        let mut bin: Vec<u8> = Vec::new();
        push_nul_str(&mut bin, "TEXV0005");
        push_nul_str(&mut bin, "TEXI0001");
        push_i32_le(&mut bin, TexFormat::Rgba8888.to_i32());
        push_u32_le(&mut bin, 0);
        push_u32_le(&mut bin, 2);
        push_u32_le(&mut bin, 2);
        push_u32_le(&mut bin, 2);
        push_u32_le(&mut bin, 2);
        push_u32_le(&mut bin, 0);
        push_nul_str(&mut bin, "TEXB0002");
        push_i32_le(&mut bin, 1);
        push_i32_le(&mut bin, 1);
        push_u32_le(&mut bin, 2);
        push_u32_le(&mut bin, 2);
        push_i32_le(&mut bin, 1);
        push_i32_le(&mut bin, 16);
        push_i32_le(&mut bin, 4);
        bin.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
        let err = parse_tex(&bin).expect_err("corrupt lz4 must fail");
        assert!(err.msg.contains("LZ4") || err.msg.contains("size mismatch"));
    }

    #[test]
    fn tex_decode_with_budget_blocks_r8_rg88_and_dxt_rgba_expansion() {
        // 64x64 RGBA8 = 16384 bytes; R8 payload is only 4096 bytes, RG88 is 8192, DXT1 is 2048.
        let r8 = parse_tex(&build_tex_v2(TexFormat::R8, 64, 64, &vec![128u8; 64 * 64], false))
            .expect("parse r8");
        assert!(decode_tex_primary_with_budget(&r8, 16383).is_err());
        assert!(decode_tex_primary_with_budget(&r8, 16384).is_ok());

        let rg88 = parse_tex(&build_tex_v2(
            TexFormat::Rg88,
            64,
            64,
            &vec![128u8; 64 * 64 * 2],
            false,
        ))
        .expect("parse rg88");
        assert!(decode_tex_primary_with_budget(&rg88, 16383).is_err());
        assert!(decode_tex_primary_with_budget(&rg88, 16384).is_ok());

        let dxt1 = parse_tex(&build_tex_v2(
            TexFormat::Dxt1,
            64,
            64,
            &vec![0u8; 16 * 16 * 8],
            false,
        ))
        .expect("parse dxt1");
        assert!(decode_tex_primary_with_budget(&dxt1, 16383).is_err());
        assert!(decode_tex_primary_gpu_with_budget(&dxt1, 16383).is_err());
        assert!(decode_tex_primary_with_budget(&dxt1, 16384).is_ok());
        assert!(decode_tex_primary_gpu_with_budget(&dxt1, 16384).is_ok());
    }
}
