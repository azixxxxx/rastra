//! Embedded build-time LZ4 archive (`OUT_DIR/fx_pack.lz4`) for Rastra v2.3.0 modular FX WGSL.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

const FX_PACK_MAGIC: &[u8; 4] = b"RFXP";
const FX_PACK_VERSION: u8 = 1;
const MAX_FX_PACK_UNCOMPRESSED_BYTES: usize = 16 * 1024 * 1024;

/// Deterministic LZ4 archive produced by `crates/bp-core/build.rs`.
pub const EMBEDDED_FX_PACK_LZ4: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/fx_pack.lz4"));

struct UnpackedFxPack {
    std_wgsl: String,
    post_wgsl: String,
    modes: BTreeMap<String, String>,
}

static FX_PACK_CACHE: OnceLock<UnpackedFxPack> = OnceLock::new();

fn decode_fx_pack(bytes: &[u8]) -> Result<UnpackedFxPack, String> {
    if bytes.len() < 4 {
        return Err("truncated fx_pack lz4 size prefix".to_owned());
    }
    let declared_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if declared_len > MAX_FX_PACK_UNCOMPRESSED_BYTES {
        return Err(format!(
            "fx_pack uncompressed size {declared_len} exceeds limit {MAX_FX_PACK_UNCOMPRESSED_BYTES}"
        ));
    }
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
        let klen_end = off
            .checked_add(2)
            .ok_or_else(|| "fx_pack offset overflow".to_owned())?;
        if klen_end > raw.len() {
            return Err("truncated fx_pack key length".to_owned());
        }
        let klen = u16::from_le_bytes([raw[off], raw[off + 1]]) as usize;
        off = klen_end;
        let key_end = off
            .checked_add(klen)
            .ok_or_else(|| "fx_pack key offset overflow".to_owned())?;
        let blen_end = key_end
            .checked_add(4)
            .ok_or_else(|| "fx_pack body length offset overflow".to_owned())?;
        if blen_end > raw.len() {
            return Err("truncated fx_pack key or body length".to_owned());
        }
        let key = std::str::from_utf8(&raw[off..key_end])
            .map_err(|e| format!("invalid utf-8 fx_pack key: {e}"))?
            .to_owned();
        off = key_end;
        let blen = u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]) as usize;
        off = blen_end;
        let body_end = off
            .checked_add(blen)
            .ok_or_else(|| "fx_pack body offset overflow".to_owned())?;
        if body_end > raw.len() {
            return Err("truncated fx_pack body".to_owned());
        }
        let body = std::str::from_utf8(&raw[off..body_end])
            .map_err(|e| format!("invalid utf-8 fx_pack body for {key}: {e}"))?
            .to_owned();
        off = body_end;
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

fn is_wgsl_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_wgsl_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Replace `//` line comments and nested `/* ... */` block comments with ASCII spaces
/// (preserving `\n`), keeping exact 1:1 byte offsets with `src`.
fn mask_wgsl_comments(src: &str) -> Vec<u8> {
    let bytes = src.as_bytes();
    let mut out = bytes.to_vec();
    let mut i = 0usize;
    let mut block_depth = 0usize;
    let mut in_line = false;
    while i < bytes.len() {
        if in_line {
            if bytes[i] == b'\n' {
                in_line = false;
            } else {
                out[i] = b' ';
            }
            i += 1;
            continue;
        }
        if block_depth > 0 {
            if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                out[i] = b' ';
                out[i + 1] = b' ';
                block_depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                out[i] = b' ';
                out[i + 1] = b' ';
                block_depth -= 1;
                i += 2;
            } else {
                if bytes[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            out[i] = b' ';
            out[i + 1] = b' ';
            in_line = true;
            i += 2;
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            out[i] = b' ';
            out[i + 1] = b' ';
            block_depth = 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

fn scan_ident_tokens<'a>(masked: &'a [u8], mut f: impl FnMut(&'a str)) {
    let mut i = 0usize;
    while i < masked.len() {
        if is_wgsl_ident_start(masked[i]) {
            let start = i;
            i += 1;
            while i < masked.len() && is_wgsl_ident_cont(masked[i]) {
                i += 1;
            }
            if let Ok(tok) = std::str::from_utf8(&masked[start..i]) {
                f(tok);
            }
        } else {
            i += 1;
        }
    }
}

fn mode_uses_ctx_rgb(mode_wgsl: &str) -> bool {
    let masked = mask_wgsl_comments(mode_wgsl);
    let compact: String = masked
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .map(char::from)
        .collect();
    if compact.contains("ctx.rgb") || compact.contains("ctx.luma") {
        return true;
    }
    // Conservative guard: if a helper also receives `FxContext` under another param name, keep sampling.
    compact.matches("FxContext").count() > 1
}

struct StdFnSpan<'a> {
    name: &'a str,
    start: usize,
    end: usize,
    body_start: usize,
    body_end: usize,
}

fn parse_top_level_fns<'a>(src: &'a str, masked: &[u8]) -> Vec<StdFnSpan<'a>> {
    let mut fns = Vec::new();
    let mut i = 0usize;
    let mut depth = 0usize;
    while i < masked.len() {
        match masked[i] {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b if depth == 0 && is_wgsl_ident_start(b) => {
                let tok_start = i;
                i += 1;
                while i < masked.len() && is_wgsl_ident_cont(masked[i]) {
                    i += 1;
                }
                if &masked[tok_start..i] != b"fn" {
                    continue;
                }
                let mut j = i;
                while j < masked.len() && masked[j].is_ascii_whitespace() {
                    j += 1;
                }
                if j >= masked.len() || !is_wgsl_ident_start(masked[j]) {
                    continue;
                }
                let name_start = j;
                j += 1;
                while j < masked.len() && is_wgsl_ident_cont(masked[j]) {
                    j += 1;
                }
                let name = &src[name_start..j];
                while j < masked.len() && masked[j] != b'{' {
                    j += 1;
                }
                if j >= masked.len() {
                    break;
                }
                let body_start = j;
                let mut fn_depth = 1usize;
                j += 1;
                while j < masked.len() && fn_depth > 0 {
                    if masked[j] == b'{' {
                        fn_depth += 1;
                    } else if masked[j] == b'}' {
                        fn_depth -= 1;
                    }
                    j += 1;
                }
                if fn_depth != 0 {
                    break;
                }
                let body_end = j;
                let mut end = body_end;
                if end < masked.len() && masked[end] == b'\r' {
                    end += 1;
                }
                if end < masked.len() && masked[end] == b'\n' {
                    end += 1;
                }
                fns.push(StdFnSpan {
                    name,
                    start: tok_start,
                    end,
                    body_start,
                    body_end,
                });
                i = end;
            }
            _ => {
                i += 1;
            }
        }
    }
    fns
}

/// Tree-shake unreachable `fn` definitions from `std_wgsl` (naga's MSL/HLSL backends emit
/// every function in a module without DCE) and specialize `FX_MODE_NEEDS_CTX_RGB`.
fn prune_std_wgsl(std_wgsl: &str, mode_wgsl: &str, post_wgsl: &str) -> String {
    let masked_std = mask_wgsl_comments(std_wgsl);
    let masked_mode = mask_wgsl_comments(mode_wgsl);
    let masked_post = mask_wgsl_comments(post_wgsl);
    let fns = parse_top_level_fns(std_wgsl, &masked_std);

    let mut fn_index: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, f) in fns.iter().enumerate() {
        fn_index.insert(f.name, idx);
    }

    let mut reachable: HashSet<usize> = HashSet::new();
    let mut queue: Vec<usize> = Vec::new();
    for src_masked in [&masked_mode, &masked_post] {
        scan_ident_tokens(src_masked, |tok| {
            if let Some(&idx) = fn_index.get(tok)
                && reachable.insert(idx)
            {
                queue.push(idx);
            }
        });
    }
    while let Some(idx) = queue.pop() {
        let f = &fns[idx];
        scan_ident_tokens(&masked_std[f.body_start..f.body_end], |tok| {
            if let Some(&dep) = fn_index.get(tok)
                && reachable.insert(dep)
            {
                queue.push(dep);
            }
        });
    }

    let mut pruned = String::with_capacity(std_wgsl.len());
    let mut cursor = 0usize;
    for (idx, f) in fns.iter().enumerate() {
        if !reachable.contains(&idx) {
            pruned.push_str(&std_wgsl[cursor..f.start]);
            cursor = f.end;
        }
    }
    pruned.push_str(&std_wgsl[cursor..]);

    if !mode_uses_ctx_rgb(mode_wgsl) {
        pruned = pruned.replacen(
            "const FX_MODE_NEEDS_CTX_RGB: bool = true;",
            "const FX_MODE_NEEDS_CTX_RGB: bool = false;",
            1,
        );
    }

    // Prune unused top-level `const` declarations in `std_wgsl` so strict `xcrun metal -Wall -Werror`
    // never trips `-Wunused-const-variable` after dead functions are stripped.
    let mut live_idents: HashSet<String> = HashSet::new();
    for src_masked in [&masked_mode, &masked_post] {
        scan_ident_tokens(src_masked, |tok| {
            live_idents.insert(tok.to_owned());
        });
    }
    for &idx in &reachable {
        let f = &fns[idx];
        scan_ident_tokens(&masked_std[f.body_start..f.body_end], |tok| {
            live_idents.insert(tok.to_owned());
        });
    }

    let mut final_std = String::with_capacity(pruned.len());
    for line in pruned.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("const ") {
            let name_end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let const_name = &rest[..name_end];
            if !const_name.is_empty() && !live_idents.contains(const_name) {
                continue;
            }
        }
        final_std.push_str(line);
    }
    final_std
}

/// Replace standalone WGSL identifier tokens (outside comments) with literal values.
/// Used to inline `FX_PI`/`FX_TAU` so naga constant-folding (e.g. `FX_PI * 0.25`) never
/// leaves an unused `constant float` that trips `xcrun metal -Wall -Werror`.
fn inline_wgsl_const_tokens(src: &str) -> String {
    let masked = mask_wgsl_comments(src);
    let mut out = String::with_capacity(src.len() + 64);
    let mut i = 0usize;
    let mut last = 0usize;
    while i < masked.len() {
        if is_wgsl_ident_start(masked[i]) {
            let start = i;
            i += 1;
            while i < masked.len() && is_wgsl_ident_cont(masked[i]) {
                i += 1;
            }
            let repl = match &masked[start..i] {
                b"FX_PI" => Some("3.14159265359"),
                b"FX_TAU" => Some("6.28318530718"),
                _ => None,
            };
            if let Some(lit) = repl {
                out.push_str(&src[last..start]);
                out.push_str(lit);
                last = i;
            }
        } else {
            i += 1;
        }
    }
    out.push_str(&src[last..]);
    out
}

/// Assemble a complete standalone WGSL module from `std + mode + post`,
/// pruning unreachable `fx_std` helper functions to keep MSL/HLSL compact.
pub fn assemble_modular_fx_from_parts(std_wgsl: &str, mode_wgsl: &str, post_wgsl: &str) -> String {
    let mode_inlined = inline_wgsl_const_tokens(mode_wgsl);
    let post_inlined = inline_wgsl_const_tokens(post_wgsl);
    let pruned_std = prune_std_wgsl(std_wgsl, &mode_inlined, &post_inlined);
    // Drop `const FX_PI` / `const FX_TAU` declarations and inline any remaining uses in std fns.
    let mut std_no_pi = String::with_capacity(pruned_std.len());
    for line in pruned_std.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("const FX_PI:") || trimmed.starts_with("const FX_TAU:") {
            continue;
        }
        std_no_pi.push_str(line);
    }
    let std_inlined = inline_wgsl_const_tokens(&std_no_pi);
    let mut out =
        String::with_capacity(std_inlined.len() + mode_inlined.len() + post_inlined.len() + 8);
    out.push_str(&std_inlined);
    out.push('\n');
    out.push_str(&mode_inlined);
    out.push('\n');
    out.push_str(&post_inlined);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_fx_pack_rejects_oversized_and_truncated_headers() {
        assert!(decode_fx_pack(&[]).is_err());
        assert!(decode_fx_pack(&[1, 2, 3]).is_err());
        let bomb_prefix = ((MAX_FX_PACK_UNCOMPRESSED_BYTES as u32) + 1).to_le_bytes();
        let err = decode_fx_pack(&bomb_prefix).err().expect("must reject bomb");
        assert!(err.contains("exceeds limit"));
    }

    #[test]
    fn assemble_prunes_dead_std_functions_and_specializes_ctx_rgb() {
        let std_src = r#"
const FX_MODE_NEEDS_CTX_RGB: bool = true;
const FX_UNUSED_CONST: f32 = 3.14;
fn helper_used_leaf(x: f32) -> f32 { return x + 1.0; }
fn helper_used(x: f32) -> f32 { return helper_used_leaf(x); }
fn helper_dead(x: f32) -> f32 { return x * 2.0; }
"#;
        let mode_no_rgb = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return vec3<f32>(helper_used(ctx.uv.x)); }";
        let mode_with_rgb = "fn fx_apply(ctx: FxContext) -> vec3<f32> { return ctx.rgb * helper_used(ctx.uv.x); }";
        let post = "fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> { return fx_apply(fx_make_ctx_ex(uv, 0.0, FX_MODE_NEEDS_CTX_RGB)); }";

        let assembled_no = assemble_modular_fx_from_parts(std_src, mode_no_rgb, post);
        assert!(assembled_no.contains("fn helper_used_leaf"));
        assert!(assembled_no.contains("fn helper_used("));
        assert!(!assembled_no.contains("fn helper_dead("));
        assert!(!assembled_no.contains("FX_UNUSED_CONST"));
        assert!(assembled_no.contains("const FX_MODE_NEEDS_CTX_RGB: bool = false;"));

        let assembled_yes = assemble_modular_fx_from_parts(std_src, mode_with_rgb, post);
        assert!(assembled_yes.contains("const FX_MODE_NEEDS_CTX_RGB: bool = true;"));
    }
}
