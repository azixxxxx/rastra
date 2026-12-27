//! Embedded build-time LZ4 archive (`OUT_DIR/fx_pack.lz4`) for Rastra v2.3.0 modular FX WGSL.

use std::collections::BTreeMap;
use std::sync::OnceLock;

const FX_PACK_MAGIC: &[u8; 4] = b"RFXP";
const FX_PACK_VERSION: u8 = 1;

/// Deterministic LZ4 archive produced by `crates/bp-core/build.rs`.
pub const EMBEDDED_FX_PACK_LZ4: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fx_pack.lz4"));

struct UnpackedFxPack {
    std_wgsl: String,
    post_wgsl: String,
    modes: BTreeMap<String, String>,
}

static FX_PACK_CACHE: OnceLock<UnpackedFxPack> = OnceLock::new();

fn decode_fx_pack(bytes: &[u8]) -> Result<UnpackedFxPack, String> {
    let raw = lz4_flex::decompress_size_prepended(bytes)
        .map_err(|e| format!("fx_pack lz4 decompress failed: {e}"))?;
    if raw.len() < 7 || &raw[0..4] != FX_PACK_MAGIC || raw[4] != FX_PACK_VERSION {
        return Err("invalid RFXP fx_pack header".to_owned());
    }
    let count = u16::from_le_bytes([raw[5], raw[6]]) as usize;
    let mut off = 7usize;
    let mut std_wgsl = None;
    let mut post_wgsl = None;
    let mut modes = BTreeMap::new();

    for _ in 0..count {
        if off + 2 > raw.len() {
            return Err("truncated fx_pack key length".to_owned());
        }
        let klen = u16::from_le_bytes([raw[off], raw[off + 1]]) as usize;
        off += 2;
        if off + klen + 4 > raw.len() {
            return Err("truncated fx_pack key or body length".to_owned());
        }
        let key = std::str::from_utf8(&raw[off..off + klen])
            .map_err(|e| format!("invalid utf-8 fx_pack key: {e}"))?
            .to_owned();
        off += klen;
        let blen = u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]) as usize;
        off += 4;
        if off + blen > raw.len() {
            return Err("truncated fx_pack body".to_owned());
        }
        let body = std::str::from_utf8(&raw[off..off + blen])
            .map_err(|e| format!("invalid utf-8 fx_pack body for {key}: {e}"))?
            .to_owned();
        off += blen;
        match key.as_str() {
            "common/fx_std" => std_wgsl = Some(body),
            "common/fx_post" => post_wgsl = Some(body),
            _ => {
                modes.insert(key, body);
            }
        }
    }

    Ok(UnpackedFxPack {
        std_wgsl: std_wgsl.ok_or_else(|| "missing common/fx_std in fx_pack".to_owned())?,
        post_wgsl: post_wgsl.ok_or_else(|| "missing common/fx_post in fx_pack".to_owned())?,
        modes,
    })
}

fn unpacked() -> &'static UnpackedFxPack {
    FX_PACK_CACHE.get_or_init(|| {
        decode_fx_pack(EMBEDDED_FX_PACK_LZ4).expect("embedded OUT_DIR/fx_pack.lz4 must be valid")
    })
}

/// Return the unpacked shared `shaders/fx/common/fx_std.wgsl` prelude.
pub fn fx_std_wgsl() -> &'static str {
    &unpacked().std_wgsl
}

/// Return the unpacked shared `shaders/fx/common/fx_post.wgsl` wrapper.
pub fn fx_post_wgsl() -> &'static str {
    &unpacked().post_wgsl
}

/// Return the unpacked WGSL body for modular mode `slug` (e.g. `"lego"`, `"oil_paint"`).
pub fn fx_mode_wgsl(slug: &str) -> Option<&'static str> {
    unpacked().modes.get(slug).map(String::as_str)
}

/// Return the total count of packed modular FX modes.
pub fn fx_mode_count() -> usize {
    unpacked().modes.len()
}

/// Assemble a complete standalone WGSL module from `std + mode + post`.
pub fn assemble_modular_fx_from_parts(std_wgsl: &str, mode_wgsl: &str, post_wgsl: &str) -> String {
    let mut out = String::with_capacity(std_wgsl.len() + mode_wgsl.len() + post_wgsl.len() + 8);
    out.push_str(std_wgsl);
    out.push('\n');
    out.push_str(mode_wgsl);
    out.push('\n');
    out.push_str(post_wgsl);
    out
}

/// Assemble the standalone WGSL source for a packed modular mode slug (`fx_std + modes/<slug> + fx_post`).
pub fn assemble_modular_fx_wgsl(slug: &str) -> Option<String> {
    let mode_wgsl = fx_mode_wgsl(slug)?;
    Some(assemble_modular_fx_from_parts(
        fx_std_wgsl(),
        mode_wgsl,
        fx_post_wgsl(),
    ))
}
