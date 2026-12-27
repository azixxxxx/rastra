//! LZ4-compressed WGSL shader prelude + 39 kernel archive and lazy `&'static str` assembly cache.

use std::fmt::Write as _;
use std::sync::OnceLock;

use super::shader_catalog::{SHADER_COUNT, SHADER_SPECS, ShaderSpec};

/// Ordered filenames for the 39 hand-crafted WGSL kernels under `shaders/kernels/`.
pub const KERNEL_FILES: [&str; 39] = [
    "k01_silk_ribbon.wgsl",
    "k02_plaster_folds.wgsl",
    "k03_curl_drape.wgsl",
    "k05_blueprint_isolines.wgsl",
    "k06_iso_cad_grid.wgsl",
    "k07_cyanotype_waves.wgsl",
    "k08_swiss_drafting.wgsl",
    "k09_aurora_curtain.wgsl",
    "k10_deep_nebula.wgsl",
    "k11_solar_eclipse.wgsl",
    "k12_orbital_astrometry.wgsl",
    "k13_kinetic_lattice.wgsl",
    "k14_bauhaus_planes.wgsl",
    "k15_pendulum_arcs.wgsl",
    "k16_op_moire_prism.wgsl",
    "k17_interference_ripple.wgsl",
    "k18_voronoi_caustics.wgsl",
    "k19_fluted_prism.wgsl",
    "k20_dew_lensing.wgsl",
    "k21_desert_dunes.wgsl",
    "k22_contour_topo.wgsl",
    "k23_geologic_strata.wgsl",
    "k24_canyon_relief.wgsl",
    "k25_monolith_beam.wgsl",
    "k26_brutalist_atrium.wgsl",
    "k27_cathedral_slits.wgsl",
    "k28_turrell_aperture.wgsl",
    "k29_alpine_ridges.wgsl",
    "k30_fjord_mirror.wgsl",
    "k31_dawn_horizon.wgsl",
    "k32_coastal_fog.wgsl",
    "k33_travertine_mineral.wgsl",
    "k34_terrazzo_stone.wgsl",
    "k35_sumi_ink.wgsl",
    "k36_swiss_risograph.wgsl",
    "k37_voronoi_silk.wgsl",
    "k38_kelp_drift.wgsl",
    "k39_coral_currents.wgsl",
    "k40_zen_sand_garden.wgsl",
];

const PACK_MAGIC: &[u8; 4] = b"RSHP";
const PACK_VERSION: u8 = 1;
const PACK_ENTRY_COUNT: usize = 1 + KERNEL_FILES.len();
/// Hard upper bound on decompressed shader pack size to prevent LZ4 length-prefix OOM bombs.
const PACK_MAX_DECOMPRESSED_BYTES: usize = 4 * 1024 * 1024;

// Compile-time guarantee that every catalog entry points to an in-bounds kernel index.
const _: () = {
    let mut i = 0usize;
    while i < SHADER_COUNT {
        assert!((SHADER_SPECS[i].kernel_idx as usize) < KERNEL_FILES.len());
        i += 1;
    }
};

/// Embedded LZ4-compressed archive of `shaders/rastra_std.wgsl` + all 39 kernel modules.
pub const EMBEDDED_PACK_LZ4: &[u8] = include_bytes!("../../../shaders/pack.lz4");

const WGSL_EPILOGUE: &str = r#"
@vertex
fn shader_vs(@builtin(vertex_index) vid: u32) -> @builtin(position) vec4<f32> {
    let x = f32((vid << 1u) & 2u);
    let y = f32(vid & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn shader_fs(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = pos.xy / max(frame.resolution, vec2<f32>(1.0, 1.0));
    let t = frame.time * max(params.speed, 0.0);
    return vec4<f32>(shade(uv, t), 1.0);
}
"#;

struct UnpackedPack {
    prelude: String,
    kernels: Vec<String>,
}

static PACK_CACHE: OnceLock<UnpackedPack> = OnceLock::new();
static WGSL_CACHE: [OnceLock<String>; SHADER_COUNT] = [const { OnceLock::new() }; SHADER_COUNT];

/// Pack `rastra_std.wgsl` and all 39 kernel WGSL texts into a deterministic LZ4 archive.
pub fn encode_shader_pack(prelude: &str, kernels: &[&str]) -> Vec<u8> {
    assert_eq!(
        kernels.len(),
        KERNEL_FILES.len(),
        "expected exactly {} kernel sources",
        KERNEL_FILES.len()
    );
    let total_entries = u16::try_from(1 + kernels.len()).expect("entry count fits in u16");
    let prelude_len = u32::try_from(prelude.len()).expect("prelude length fits in u32");
    let cap = 7
        + 4
        + prelude.len()
        + kernels.iter().map(|k| 4 + k.len()).sum::<usize>();
    let mut raw = Vec::with_capacity(cap);
    raw.extend_from_slice(PACK_MAGIC);
    raw.push(PACK_VERSION);
    raw.extend_from_slice(&total_entries.to_le_bytes());

    raw.extend_from_slice(&prelude_len.to_le_bytes());
    raw.extend_from_slice(prelude.as_bytes());
    for k in kernels {
        let k_len = u32::try_from(k.len()).expect("kernel length fits in u32");
        raw.extend_from_slice(&k_len.to_le_bytes());
        raw.extend_from_slice(k.as_bytes());
    }
    lz4_flex::compress_prepend_size(&raw)
}

fn decode_shader_pack(bytes: &[u8]) -> Result<UnpackedPack, String> {
    if bytes.len() < 4 {
        return Err("truncated lz4 size prefix".to_owned());
    }
    let expected_len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if expected_len == 0 || expected_len > PACK_MAX_DECOMPRESSED_BYTES {
        return Err(format!(
            "invalid shader pack uncompressed size: {expected_len} (max {PACK_MAX_DECOMPRESSED_BYTES})"
        ));
    }
    let raw = lz4_flex::decompress(&bytes[4..], expected_len)
        .map_err(|e| format!("lz4 decompress failed: {e}"))?;
    if raw.len() != expected_len {
        return Err(format!(
            "decompressed size mismatch: got {}, expected {expected_len}",
            raw.len()
        ));
    }
    if raw.len() < 7 || &raw[0..4] != PACK_MAGIC || raw[4] != PACK_VERSION {
        return Err("invalid RSHP shader pack header".to_owned());
    }
    let count = u16::from_le_bytes([raw[5], raw[6]]) as usize;
    if count != PACK_ENTRY_COUNT {
        return Err(format!("unexpected shader pack entry count: {count}"));
    }
    let mut off = 7usize;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        if raw.len() - off < 4 {
            return Err("truncated shader pack entry length".to_owned());
        }
        let len = u32::from_le_bytes([raw[off], raw[off + 1], raw[off + 2], raw[off + 3]]) as usize;
        off += 4;
        if len == 0 {
            return Err("empty shader pack entry".to_owned());
        }
        if len > raw.len() - off {
            return Err("truncated shader pack entry body".to_owned());
        }
        let text = std::str::from_utf8(&raw[off..off + len])
            .map_err(|e| format!("invalid utf-8 in shader pack: {e}"))?
            .to_owned();
        off += len;
        entries.push(text);
    }
    if off != raw.len() {
        return Err(format!(
            "unexpected trailing bytes in shader pack: {}",
            raw.len() - off
        ));
    }
    let mut it = entries.into_iter();
    let prelude = it.next().ok_or_else(|| "missing prelude".to_owned())?;
    let kernels: Vec<String> = it.collect();
    Ok(UnpackedPack { prelude, kernels })
}

fn unpacked_pack() -> &'static UnpackedPack {
    PACK_CACHE.get_or_init(|| {
        decode_shader_pack(EMBEDDED_PACK_LZ4).expect("embedded shaders/pack.lz4 must be valid")
    })
}

/// Return the unpacked shared `rastra_std.wgsl` prelude (used by sync QA tests).
pub fn embedded_prelude() -> &'static str {
    &unpacked_pack().prelude
}

/// Return the unpacked kernel source for `kernel_idx` (`0..39`, used by sync QA tests).
pub fn embedded_kernel(kernel_idx: usize) -> Option<&'static str> {
    unpacked_pack().kernels.get(kernel_idx).map(String::as_str)
}

fn format_spec_consts(spec: &ShaderSpec) -> String {
    let mut out = String::with_capacity(384);
    let _ = writeln!(out, "// Rastra Gallery Shader: {} ({})", spec.meta.name, spec.meta.school);
    let _ = writeln!(
        out,
        "const K_C0: vec3<f32> = vec3<f32>({:.5}, {:.5}, {:.5});",
        spec.c0[0], spec.c0[1], spec.c0[2]
    );
    let _ = writeln!(
        out,
        "const K_C1: vec3<f32> = vec3<f32>({:.5}, {:.5}, {:.5});",
        spec.c1[0], spec.c1[1], spec.c1[2]
    );
    let _ = writeln!(
        out,
        "const K_C2: vec3<f32> = vec3<f32>({:.5}, {:.5}, {:.5});",
        spec.c2[0], spec.c2[1], spec.c2[2]
    );
    let _ = writeln!(
        out,
        "const K_CA: vec3<f32> = vec3<f32>({:.5}, {:.5}, {:.5});",
        spec.ca[0], spec.ca[1], spec.ca[2]
    );
    let _ = writeln!(
        out,
        "const K_P0: vec4<f32> = vec4<f32>({:.5}, {:.5}, {:.5}, {:.5});",
        spec.p0[0], spec.p0[1], spec.p0[2], spec.p0[3]
    );
    let _ = writeln!(
        out,
        "const K_P1: vec4<f32> = vec4<f32>({:.5}, {:.5}, {:.5}, {:.5});",
        spec.p1[0], spec.p1[1], spec.p1[2], spec.p1[3]
    );
    let _ = writeln!(out, "const K_MODE: i32 = {};", spec.mode);
    out
}

/// Lazily assemble and cache the complete standalone WGSL source for shader index `0..95`.
pub(crate) fn assembled_wgsl_by_index(index: usize) -> &'static str {
    let Some(slot) = WGSL_CACHE.get(index) else {
        return "";
    };
    slot.get_or_init(|| {
        let spec = &SHADER_SPECS[index];
        let pack = unpacked_pack();
        let kernel = &pack.kernels[spec.kernel_idx as usize];
        let consts = format_spec_consts(spec);
        let mut full = String::with_capacity(
            pack.prelude.len() + consts.len() + kernel.len() + WGSL_EPILOGUE.len() + 8,
        );
        full.push_str(&pack.prelude);
        full.push('\n');
        full.push_str(&consts);
        full.push('\n');
        full.push_str(kernel);
        full.push_str(WGSL_EPILOGUE);
        full
    })
    .as_str()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decode_shader_pack_rejects_lz4_bomb_and_corrupt_payloads() {
        // 4-byte uncompressed size claiming ~2 GiB must be rejected before allocation.
        let bomb = [0xFFu8, 0xFF, 0xFF, 0x7F, 0x00];
        assert!(decode_shader_pack(&bomb).is_err());

        // Zero size prefix or truncated prefix.
        assert!(decode_shader_pack(&[]).is_err());
        assert!(decode_shader_pack(&[0, 0, 0, 0]).is_err());

        // Trailing bytes appended to a valid raw archive must be rejected.
        let mut raw = Vec::new();
        raw.extend_from_slice(PACK_MAGIC);
        raw.push(PACK_VERSION);
        raw.extend_from_slice(&(PACK_ENTRY_COUNT as u16).to_le_bytes());
        for _ in 0..PACK_ENTRY_COUNT {
            raw.extend_from_slice(&1u32.to_le_bytes());
            raw.push(b'x');
        }
        let valid_lz4 = lz4_flex::compress_prepend_size(&raw);
        assert!(decode_shader_pack(&valid_lz4).is_ok());

        let mut trailing = raw.clone();
        trailing.push(0x42);
        let trailing_lz4 = lz4_flex::compress_prepend_size(&trailing);
        assert!(decode_shader_pack(&trailing_lz4).is_err());

        // Empty entry must be rejected.
        let mut empty_entry = Vec::new();
        empty_entry.extend_from_slice(PACK_MAGIC);
        empty_entry.push(PACK_VERSION);
        empty_entry.extend_from_slice(&(PACK_ENTRY_COUNT as u16).to_le_bytes());
        empty_entry.extend_from_slice(&0u32.to_le_bytes());
        for _ in 1..PACK_ENTRY_COUNT {
            empty_entry.extend_from_slice(&1u32.to_le_bytes());
            empty_entry.push(b'x');
        }
        let empty_lz4 = lz4_flex::compress_prepend_size(&empty_entry);
        assert!(decode_shader_pack(&empty_lz4).is_err());
    }
}
