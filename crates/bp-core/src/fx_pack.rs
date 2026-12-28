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

/// True if `src` contains standalone WGSL identifier token `needle` outside comments.
pub(crate) fn wgsl_contains_ident(src: &str, needle: &str) -> bool {
    let masked = mask_wgsl_comments(src);
    let mut found = false;
    scan_ident_tokens(&masked, |tok| {
        if tok == needle {
            found = true;
        }
    });
    found
}

fn rewind_leading_attrs(masked: &[u8], mut start: usize) -> usize {
    loop {
        let mut i = start;
        while i > 0 && masked[i - 1].is_ascii_whitespace() {
            i -= 1;
        }
        if i == 0 {
            return start;
        }
        // Handle `@attr(...)`
        if masked[i - 1] == b')' {
            let mut paren_depth = 1usize;
            i -= 1;
            while i > 0 && paren_depth > 0 {
                i -= 1;
                if masked[i] == b')' {
                    paren_depth += 1;
                } else if masked[i] == b'(' {
                    paren_depth -= 1;
                }
            }
            if paren_depth != 0 {
                return start;
            }
            while i > 0 && masked[i - 1].is_ascii_whitespace() {
                i -= 1;
            }
        }
        // Expect `@ident`
        let ident_end = i;
        while i > 0 && is_wgsl_ident_cont(masked[i - 1]) {
            i -= 1;
        }
        if i == ident_end || i == 0 || masked[i - 1] != b'@' {
            return start;
        }
        start = i - 1;
    }
}

fn extend_trailing_line_end(raw: &[u8], mut end: usize, consume_semi: bool) -> usize {
    while end < raw.len() && (raw[end] == b' ' || raw[end] == b'\t') {
        end += 1;
    }
    if consume_semi && end < raw.len() && raw[end] == b';' {
        end += 1;
        while end < raw.len() && (raw[end] == b' ' || raw[end] == b'\t') {
            end += 1;
        }
    }
    if end < raw.len() && raw[end] == b'\r' {
        end += 1;
    }
    if end < raw.len() && raw[end] == b'\n' {
        end += 1;
    }
    end
}

struct StdItemSpan<'a> {
    name: &'a str,
    start: usize,
    end: usize,
    body_start: usize,
    body_end: usize,
}

fn parse_top_level_items<'a>(src: &'a str, masked: &[u8], keyword: &[u8]) -> Vec<StdItemSpan<'a>> {
    let raw = src.as_bytes();
    let mut items = Vec::new();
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
                if &masked[tok_start..i] != keyword {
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
                let mut item_depth = 1usize;
                j += 1;
                while j < masked.len() && item_depth > 0 {
                    if masked[j] == b'{' {
                        item_depth += 1;
                    } else if masked[j] == b'}' {
                        item_depth -= 1;
                    }
                    j += 1;
                }
                if item_depth != 0 {
                    break;
                }
                let body_end = j;
                let start = rewind_leading_attrs(masked, tok_start);
                let end = extend_trailing_line_end(raw, body_end, true);
                items.push(StdItemSpan {
                    name,
                    start,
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
    items
}

struct StdDeclSpan<'a> {
    name: &'a str,
    start: usize,
    end: usize,
    stmt_start: usize,
    stmt_end: usize,
}

fn parse_top_level_decls<'a>(src: &'a str, masked: &[u8], keyword: &[u8]) -> Vec<StdDeclSpan<'a>> {
    let raw = src.as_bytes();
    let mut decls = Vec::new();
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
                if &masked[tok_start..i] != keyword {
                    continue;
                }
                let mut j = i;
                while j < masked.len() && masked[j].is_ascii_whitespace() {
                    j += 1;
                }
                // Skip optional address-space template `var<uniform>` / `var<private>`.
                if keyword == b"var" && j < masked.len() && masked[j] == b'<' {
                    let mut angle = 1usize;
                    j += 1;
                    while j < masked.len() && angle > 0 {
                        if masked[j] == b'<' {
                            angle += 1;
                        } else if masked[j] == b'>' {
                            angle -= 1;
                        }
                        j += 1;
                    }
                    while j < masked.len() && masked[j].is_ascii_whitespace() {
                        j += 1;
                    }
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
                while j < masked.len() && masked[j] != b';' {
                    j += 1;
                }
                if j >= masked.len() {
                    break;
                }
                let stmt_end = j + 1;
                let start = rewind_leading_attrs(masked, tok_start);
                let end = extend_trailing_line_end(raw, stmt_end, false);
                decls.push(StdDeclSpan {
                    name,
                    start,
                    end,
                    stmt_start: start,
                    stmt_end,
                });
                i = end;
            }
            _ => {
                i += 1;
            }
        }
    }
    decls
}

/// Transitively tree-shake unreachable top-level `fn`, `struct`, `const`, and optional
/// `depth_tex` declarations from `helpers_wgsl` given entry/root WGSL chunks in `roots_wgsl`.
///
/// Used by BOTH the 69 modular FX modes (`fx_std.wgsl`) and the 30 single-mode legacy FX
/// shaders (`effects.rs`) because `naga`'s MSL/HLSL backends emit every module function
/// without dead-code elimination.
pub fn prune_wgsl_helpers(helpers_wgsl: &str, roots_wgsl: &[&str]) -> String {
    let masked_helpers = mask_wgsl_comments(helpers_wgsl);
    let masked_roots: Vec<Vec<u8>> = roots_wgsl.iter().map(|s| mask_wgsl_comments(s)).collect();
    let fns = parse_top_level_items(helpers_wgsl, &masked_helpers, b"fn");
    let structs = parse_top_level_items(helpers_wgsl, &masked_helpers, b"struct");
    let consts = parse_top_level_decls(helpers_wgsl, &masked_helpers, b"const");
    let vars = parse_top_level_decls(helpers_wgsl, &masked_helpers, b"var");

    let mut fn_index: BTreeMap<&str, usize> = BTreeMap::new();
    for (idx, f) in fns.iter().enumerate() {
        fn_index.insert(f.name, idx);
    }

    let mut reachable_fns: HashSet<usize> = HashSet::new();
    let mut fn_queue: Vec<usize> = Vec::new();
    for root_masked in &masked_roots {
        scan_ident_tokens(root_masked, |tok| {
            if let Some(&idx) = fn_index.get(tok)
                && reachable_fns.insert(idx)
            {
                fn_queue.push(idx);
            }
        });
    }
    while let Some(idx) = fn_queue.pop() {
        let f = &fns[idx];
        // Scan signature + body so helper calls and types in both are discovered.
        scan_ident_tokens(&masked_helpers[f.start..f.body_end], |tok| {
            if let Some(&dep) = fn_index.get(tok)
                && reachable_fns.insert(dep)
            {
                fn_queue.push(dep);
            }
        });
    }

    let mut live_idents: HashSet<String> = HashSet::new();
    for root_masked in &masked_roots {
        scan_ident_tokens(root_masked, |tok| {
            live_idents.insert(tok.to_owned());
        });
    }
    for &idx in &reachable_fns {
        let f = &fns[idx];
        scan_ident_tokens(&masked_helpers[f.start..f.body_end], |tok| {
            live_idents.insert(tok.to_owned());
        });
    }

    let depth_tex_used = live_idents.contains("depth_tex");
    let mut kept_vars: HashSet<usize> = HashSet::new();
    for (idx, v) in vars.iter().enumerate() {
        if v.name == "depth_tex" && !depth_tex_used {
            continue;
        }
        kept_vars.insert(idx);
        scan_ident_tokens(&masked_helpers[v.stmt_start..v.stmt_end], |tok| {
            live_idents.insert(tok.to_owned());
        });
    }

    // Fixed-point reachability over top-level `struct` and `const` declarations so
    // chained `const A = B + 1.0;` and struct-typed constants/globals stay intact.
    let mut reachable_structs: HashSet<usize> = HashSet::new();
    let mut reachable_consts: HashSet<usize> = HashSet::new();
    loop {
        let mut changed = false;
        for (idx, st) in structs.iter().enumerate() {
            if !reachable_structs.contains(&idx) && live_idents.contains(st.name) {
                reachable_structs.insert(idx);
                changed = true;
                scan_ident_tokens(&masked_helpers[st.body_start..st.body_end], |tok| {
                    if live_idents.insert(tok.to_owned()) {
                        changed = true;
                    }
                });
            }
        }
        for (idx, c) in consts.iter().enumerate() {
            if !reachable_consts.contains(&idx) && live_idents.contains(c.name) {
                reachable_consts.insert(idx);
                changed = true;
                scan_ident_tokens(&masked_helpers[c.stmt_start..c.stmt_end], |tok| {
                    if live_idents.insert(tok.to_owned()) {
                        changed = true;
                    }
                });
            }
        }
        if !changed {
            break;
        }
    }

    // Merge unreachable fn, struct, const, and optional var spans into sorted non-overlapping drop ranges.
    let mut drop_ranges: Vec<(usize, usize)> = Vec::new();
    for (idx, f) in fns.iter().enumerate() {
        if !reachable_fns.contains(&idx) {
            drop_ranges.push((f.start, f.end));
        }
    }
    for (idx, st) in structs.iter().enumerate() {
        if !reachable_structs.contains(&idx) {
            drop_ranges.push((st.start, st.end));
        }
    }
    for (idx, c) in consts.iter().enumerate() {
        if !reachable_consts.contains(&idx) {
            drop_ranges.push((c.start, c.end));
        }
    }
    for (idx, v) in vars.iter().enumerate() {
        if !kept_vars.contains(&idx) {
            drop_ranges.push((v.start, v.end));
        }
    }
    drop_ranges.sort_unstable_by_key(|r| r.0);

    let mut pruned = String::with_capacity(helpers_wgsl.len());
    let mut cursor = 0usize;
    for (start, end) in drop_ranges {
        if start >= cursor {
            pruned.push_str(&helpers_wgsl[cursor..start]);
            cursor = end;
        } else if end > cursor {
            cursor = end;
        }
    }
    pruned.push_str(&helpers_wgsl[cursor..]);
    pruned
}

/// Tree-shake unreachable `fn`/`struct`/`const`/optional `depth_tex` definitions from `std_wgsl`
/// and specialize `FX_MODE_NEEDS_CTX_RGB`.
fn prune_std_wgsl(std_wgsl: &str, mode_wgsl: &str, post_wgsl: &str) -> String {
    let mut pruned = prune_wgsl_helpers(std_wgsl, &[mode_wgsl, post_wgsl]);
    if !mode_uses_ctx_rgb(mode_wgsl) {
        pruned = pruned.replacen(
            "const FX_MODE_NEEDS_CTX_RGB: bool = true;",
            "const FX_MODE_NEEDS_CTX_RGB: bool = false;",
            1,
        );
    }
    pruned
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

    #[test]
    fn prune_wgsl_helpers_strips_unused_structs_and_depth_tex_transitively() {
        let helpers = r#"
struct Frame { resolution: vec2<f32>, };
struct FxParams { c0: vec4<f32>, };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(1) var<uniform> fx: FxParams;
struct UnusedStruct { a: f32, };
struct UsedInner { x: f32, };
struct UsedOuter { inner: UsedInner, };
@group(0) @binding(4) var depth_tex: texture_2d<f32>;

fn use_outer() -> UsedOuter { return UsedOuter(UsedInner(1.0)); }
fn use_depth(uv: vec2<f32>) -> f32 { return textureSampleLevel(depth_tex, source_samp, uv, 0.0).r; }
fn dead_fn(u: UnusedStruct) -> f32 { return u.a; }
"#;
        let root_no_depth = "fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> { let o = use_outer(); return vec3<f32>(o.inner.x); }";
        let pruned_no = prune_wgsl_helpers(helpers, &[root_no_depth]);
        assert!(pruned_no.contains("struct Frame"));
        assert!(pruned_no.contains("struct FxParams"));
        assert!(pruned_no.contains("struct UsedOuter"));
        assert!(pruned_no.contains("struct UsedInner"));
        assert!(!pruned_no.contains("struct UnusedStruct"));
        assert!(!pruned_no.contains("var depth_tex"));
        assert!(!pruned_no.contains("fn use_depth"));
        assert!(!pruned_no.contains("fn dead_fn"));

        let root_with_depth = "fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(use_depth(uv)); }";
        let pruned_yes = prune_wgsl_helpers(helpers, &[root_with_depth]);
        assert!(pruned_yes.contains("var depth_tex"));
        assert!(pruned_yes.contains("fn use_depth"));
        assert!(!pruned_yes.contains("fn use_outer"));
        assert!(!pruned_yes.contains("struct UsedOuter"));
    }

    #[test]
    fn prune_wgsl_helpers_handles_attrs_trailing_comments_chained_consts_and_global_structs() {
        let helpers = r#"
struct Frame { resolution: vec2<f32>, };
struct ExtraUniform { v: f32, };
@group(0) @binding(0) var<uniform> frame: Frame;
@group(0) @binding(5) var<uniform> extra: ExtraUniform;
const BASE_K: f32 = 2.0;
const DERIVED_K: f32 =
    BASE_K * 3.0;
const DEAD_MULTI: f32 =
    99.0 + 1.0;
/* comment containing const FAKE_IN_COMMENT: f32 = 1.0; */
@must_use
fn dead_decorated() -> f32 { return 1.0; } /* trailing block
comment preserved */
fn live_fn() -> f32 { return DERIVED_K; }
"#;
        let root = "fn fx_fs_main(uv: vec2<f32>) -> vec3<f32> { return vec3<f32>(live_fn()); }";
        let pruned = prune_wgsl_helpers(helpers, &[root]);
        assert!(pruned.contains("struct Frame"));
        assert!(pruned.contains("struct ExtraUniform"));
        assert!(pruned.contains("const BASE_K"));
        assert!(pruned.contains("const DERIVED_K"));
        assert!(!pruned.contains("DEAD_MULTI"));
        assert!(!pruned.contains("99.0 + 1.0"));
        assert!(!pruned.contains("dead_decorated"));
        assert!(!pruned.contains("@must_use"));
        assert!(pruned.contains("/* trailing block\ncomment preserved */"));
        assert!(pruned.contains("FAKE_IN_COMMENT"));
    }
}
