//! Build-time deterministic LZ4 packer for modular FX WGSL shaders (`shaders/fx/`).
//!
//! Writes `OUT_DIR/fx_pack.lz4` (magic `RFXP`, version `1`) containing `common/fx_std.wgsl`,
//! `common/fx_post.wgsl`, and every `modes/<slug>.wgsl` sorted lexicographically by slug.
//! Keeping the archive in `OUT_DIR` guarantees zero binary merge conflicts across parallel
//! per-effect worktree branches.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const FX_PACK_MAGIC: &[u8; 4] = b"RFXP";
const FX_PACK_VERSION: u8 = 1;

fn read_wgsl_utf8(path: &Path) -> String {
    println!("cargo:rerun-if-changed={}", path.display());
    fs::read_to_string(path).unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()))
}

fn push_entry(raw: &mut Vec<u8>, key: &str, body: &str) {
    let key_bytes = key.as_bytes();
    let body_bytes = body.as_bytes();
    assert!(
        key_bytes.len() <= u16::MAX as usize,
        "FX key too long: {key}"
    );
    assert!(
        body_bytes.len() <= u32::MAX as usize,
        "FX body too long: {key}"
    );
    raw.extend_from_slice(&(key_bytes.len() as u16).to_le_bytes());
    raw.extend_from_slice(key_bytes);
    raw.extend_from_slice(&(body_bytes.len() as u32).to_le_bytes());
    raw.extend_from_slice(body_bytes);
}

fn main() {
    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set"),
    );
    let fx_root = manifest_dir.join("../../shaders/fx");
    let common_dir = fx_root.join("common");
    let modes_dir = fx_root.join("modes");

    println!("cargo:rerun-if-changed={}", common_dir.display());
    println!("cargo:rerun-if-changed={}", modes_dir.display());

    let std_src = read_wgsl_utf8(&common_dir.join("fx_std.wgsl"));
    let post_src = read_wgsl_utf8(&common_dir.join("fx_post.wgsl"));

    let mut mode_files: Vec<(String, PathBuf)> = Vec::new();
    let entries = fs::read_dir(&modes_dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", modes_dir.display()));
    for entry in entries {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        if path.extension().and_then(|s| s.to_str()) != Some("wgsl") {
            continue;
        }
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .expect("UTF-8 mode stem")
            .to_owned();
        mode_files.push((stem, path));
    }
    mode_files.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(
        !mode_files.is_empty(),
        "expected modular FX WGSL files in {}",
        modes_dir.display()
    );

    let mut entries_data: Vec<(String, String)> = Vec::with_capacity(mode_files.len() + 2);
    entries_data.push(("common/fx_std".to_owned(), std_src));
    entries_data.push(("common/fx_post".to_owned(), post_src));
    for (slug, path) in mode_files {
        let body = read_wgsl_utf8(&path);
        entries_data.push((slug, body));
    }

    let total_entries = entries_data.len();
    assert!(
        total_entries <= u16::MAX as usize,
        "too many FX pack entries: {total_entries}"
    );
    let est_cap = 7
        + entries_data
            .iter()
            .map(|(k, v)| 6 + k.len() + v.len())
            .sum::<usize>();
    let mut raw = Vec::with_capacity(est_cap);
    raw.extend_from_slice(FX_PACK_MAGIC);
    raw.push(FX_PACK_VERSION);
    raw.extend_from_slice(&(total_entries as u16).to_le_bytes());
    for (key, body) in &entries_data {
        push_entry(&mut raw, key, body);
    }

    let compressed = lz4_flex::compress_prepend_size(&raw);
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let out_path = out_dir.join("fx_pack.lz4");
    fs::write(&out_path, &compressed)
        .unwrap_or_else(|e| panic!("failed to write {}: {e}", out_path.display()));
}
