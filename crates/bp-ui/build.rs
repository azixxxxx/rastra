use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extract a concatenated C string literal as raw bytes from a header (`static const char *<ident> = ...;`).
fn extract_c_string_literal(header_path: &Path, ident: &str) -> Option<Vec<u8>> {
    let text = fs::read_to_string(header_path).ok()?;
    let start_idx = text.find(ident)?;
    let rest = &text[start_idx..];
    let eq_idx = rest.find('=')?;
    let bytes = &rest.as_bytes()[eq_idx + 1..];
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b';' => break,
            b'"' => {
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        match bytes[i] {
                            b'n' => out.push(b'\n'),
                            b't' => out.push(b'\t'),
                            b'r' => out.push(b'\r'),
                            b'\\' => out.push(b'\\'),
                            b'"' => out.push(b'"'),
                            other => out.push(other),
                        }
                        i += 1;
                    } else if bytes[i] == b'"' {
                        i += 1;
                        break;
                    } else {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            _ => i += 1,
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

fn write_byte_array(out: &mut String, name: &str, data: &[u8]) {
    out.push_str(&format!("static const uint8_t {name}[] = {{\n"));
    for chunk in data.chunks(16) {
        out.push_str("  ");
        for b in chunk {
            out.push_str(&format!("0x{b:02x},"));
        }
        out.push('\n');
    }
    out.push_str("};\n");
}

fn write_if_changed(path: &Path, content: &str) {
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return;
    }
    let _ = fs::write(path, content);
}

fn build_macos_metallib(ui_dir: &Path, out_dir: &Path) {
    let gen_header = out_dir.join("bp_ui_metallib_gen.h");
    let fallback = "#ifndef BP_UI_METALLIB_GEN_H\n#define BP_UI_METALLIB_GEN_H\n#define BP_UI_HAS_METALLIB 0\n#endif\n";
    let Some(msl) = extract_c_string_literal(&ui_dir.join("bp_ui_metal_shaders.h"), "bp_ui_metal_msl")
    else {
        write_if_changed(&gen_header, fallback);
        return;
    };
    let metal_src = out_dir.join("bp_ui_metal_ui.metal");
    let air_path = out_dir.join("bp_ui_metal_ui.air");
    let lib_path = out_dir.join("bp_ui_metal_ui.metallib");
    if fs::write(&metal_src, &msl).is_err() {
        write_if_changed(&gen_header, fallback);
        return;
    }
    let air_ok = Command::new("xcrun")
        .args(["-sdk", "macosx", "metal", "-O2", "-c"])
        .arg(&metal_src)
        .arg("-o")
        .arg(&air_path)
        .status()
        .is_ok_and(|s| s.success());
    let lib_ok = air_ok
        && Command::new("xcrun")
            .args(["-sdk", "macosx", "metallib"])
            .arg(&air_path)
            .arg("-o")
            .arg(&lib_path)
            .status()
            .is_ok_and(|s| s.success());
    let data = if lib_ok { fs::read(&lib_path).ok() } else { None };
    let Some(bytes) = data.filter(|b| !b.is_empty()) else {
        write_if_changed(&gen_header, fallback);
        return;
    };
    let mut header = String::from(
        "#ifndef BP_UI_METALLIB_GEN_H\n#define BP_UI_METALLIB_GEN_H\n#include <stdint.h>\n#define BP_UI_HAS_METALLIB 1\n",
    );
    write_byte_array(&mut header, "bp_ui_metal_metallib", &bytes);
    header.push_str("#endif\n");
    write_if_changed(&gen_header, &header);
}

fn find_fxc() -> Option<PathBuf> {
    if Command::new("fxc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("fxc.exe"));
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates: Vec<PathBuf> = fs::read_dir(kits_bin)
        .ok()?
        .filter_map(|e| e.ok().map(|v| v.path().join("x64").join("fxc.exe")))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop()
}

fn build_windows_dxbc(ui_dir: &Path, out_dir: &Path) {
    let gen_header = out_dir.join("bp_ui_d3d11_dxbc_gen.h");
    let fallback = "#ifndef BP_UI_D3D11_DXBC_GEN_H\n#define BP_UI_D3D11_DXBC_GEN_H\n#define BP_UI_HAS_UI_DXBC 0\n#endif\n";
    let Some(fxc) = find_fxc() else {
        write_if_changed(&gen_header, fallback);
        return;
    };
    let Some(hlsl) =
        extract_c_string_literal(&ui_dir.join("bp_ui_d3d11_shaders.h"), "bp_ui_d3d11_hlsl")
    else {
        write_if_changed(&gen_header, fallback);
        return;
    };
    let hlsl_path = out_dir.join("bp_ui_d3d11.hlsl");
    if fs::write(&hlsl_path, &hlsl).is_err() {
        write_if_changed(&gen_header, fallback);
        return;
    }
    let specs = [
        ("bp_ui_dxbc_ui_vs", "ui_vs", "vs_5_0"),
        ("bp_ui_dxbc_blur_vs", "blur_vs", "vs_5_0"),
        ("bp_ui_dxbc_ui_ps", "ui_fs", "ps_5_0"),
        ("bp_ui_dxbc_blur_ps", "blur_fs", "ps_5_0"),
    ];
    let mut header = String::from(
        "#ifndef BP_UI_D3D11_DXBC_GEN_H\n#define BP_UI_D3D11_DXBC_GEN_H\n#include <stdint.h>\n#define BP_UI_HAS_UI_DXBC 1\n",
    );
    for (sym, entry, profile) in specs {
        let out_cso = out_dir.join(format!("{sym}.cso"));
        let ok = Command::new(&fxc)
            .args(["/nologo", "/O2", "/T", profile, "/E", entry, "/Fo"])
            .arg(&out_cso)
            .arg(&hlsl_path)
            .status()
            .is_ok_and(|s| s.success());
        let data = if ok { fs::read(&out_cso).ok() } else { None };
        let Some(bytes) = data.filter(|b| !b.is_empty()) else {
            write_if_changed(&gen_header, fallback);
            return;
        };
        write_byte_array(&mut header, sym, &bytes);
    }
    header.push_str("#endif\n");
    write_if_changed(&gen_header, &header);
}

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let ui_dir = manifest_dir.join("../../host/native/ui");
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    println!("cargo:rerun-if-env-changed=BP_UI_NO_NATIVE_PRESENTER");
    println!(
        "cargo:rerun-if-changed={}",
        ui_dir.join("bp_ui.h").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        ui_dir.join("../bp_host.h").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        ui_dir.join("bp_ui_assets.h").display()
    );
    println!(
        "cargo:rerun-if-changed={}",
        ui_dir.join("bp_ui_clay.c").display()
    );
    println!("cargo:rerun-if-changed={}", ui_dir.join("clay.h").display());

    let no_presenter = std::env::var("BP_UI_NO_NATIVE_PRESENTER").is_ok();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let mut build = cc::Build::new();
    build.include(&ui_dir);
    build.include(&out_dir);
    build.file(ui_dir.join("bp_ui_clay.c"));
    if target_env == "msvc" {
        build.std("c11");
        build.flag("/utf-8");
    } else {
        build.std("c11");
    }

    if target_os == "macos" {
        let metal_m = ui_dir.join("bp_ui_metal.m");
        let mac_window = ui_dir.join("bp_ui_mac_window.m");
        println!("cargo:rerun-if-changed={}", metal_m.display());
        println!("cargo:rerun-if-changed={}", mac_window.display());
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_metal_shaders.h").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_metal_preview.m").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_metal_preview.h").display()
        );
        if !no_presenter {
            assert!(
                metal_m.exists(),
                "missing required macOS presenter: {}",
                metal_m.display()
            );
            build_macos_metallib(&ui_dir, &out_dir);
            let mut mbuild = cc::Build::new();
            mbuild.include(&ui_dir);
            mbuild.include(&out_dir);
            mbuild.file(&metal_m);
            mbuild.file(&mac_window);
            mbuild.file(ui_dir.join("bp_ui_metal_preview.m"));
            mbuild.flag("-fobjc-arc");
            mbuild.flag("-Wall");
            mbuild.flag("-Wextra");
            mbuild.flag("-Wno-deprecated-declarations");
            mbuild.compile("bp_ui_metal");
            println!("cargo:rustc-cfg=bp_ui_has_presenter");
            for fw in [
                "AppKit",
                "CoreFoundation",
                "CoreGraphics",
                "CoreText",
                "Foundation",
                "ImageIO",
                "Metal",
                "QuartzCore",
                "UniformTypeIdentifiers",
            ] {
                println!("cargo:rustc-link-lib=framework={fw}");
            }
        }
    } else if target_os == "windows" {
        let d3d_c = ui_dir.join("bp_ui_d3d11.c");
        let win_window = ui_dir.join("bp_ui_win_window.c");
        let d3d_preview = ui_dir.join("bp_ui_d3d11_preview.c");
        let d3d_compiler = ui_dir.join("bp_ui_d3d11_compiler.c");
        println!("cargo:rerun-if-changed={}", d3d_c.display());
        println!("cargo:rerun-if-changed={}", win_window.display());
        println!("cargo:rerun-if-changed={}", d3d_preview.display());
        println!("cargo:rerun-if-changed={}", d3d_compiler.display());
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_d3d11_compiler.h").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_d3d11_preview.h").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_d3d11_shaders.h").display()
        );
        println!(
            "cargo:rerun-if-changed={}",
            ui_dir.join("bp_ui_dwrite_c.h").display()
        );
        if !no_presenter {
            assert!(
                d3d_c.exists(),
                "missing required Windows presenter: {}",
                d3d_c.display()
            );
            build_windows_dxbc(&ui_dir, &out_dir);
            build.file(&d3d_c);
            build.file(&win_window);
            build.file(&d3d_preview);
            build.file(&d3d_compiler);
            build.define("UNICODE", None);
            build.define("_UNICODE", None);
            build.define("COBJMACROS", None);
            println!("cargo:rustc-cfg=bp_ui_has_presenter");
            // Note: `d3dcompiler` is intentionally NOT statically linked (Track O3.1).
            // `d3dcompiler_47.dll` is loaded on-demand via `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_SYSTEM32)`
            // in `bp_ui_d3d11_compiler.c` and unloaded after idle so the background daemon never maps it.
            for lib in [
                "d3d11",
                "dxgi",
                "dxguid",
                "dwrite",
                "windowscodecs",
                "ole32",
                "uuid",
                "user32",
                "gdi32",
                "shell32",
                "shcore",
            ] {
                println!("cargo:rustc-link-lib={lib}");
            }
        }
    }

    build.compile("bp_ui_clay");
    println!("cargo:rustc-check-cfg=cfg(bp_ui_has_presenter)");
}
