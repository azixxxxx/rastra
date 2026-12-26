use std::env;
use std::fs;
use std::path::{Path, PathBuf};

fn discover_sources(dir: &Path, ext: &str, excluded: &[&str]) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()))
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.is_file()
                && path.extension().and_then(|s| s.to_str()) == Some(ext)
                && path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .is_some_and(|name| {
                        !excluded.contains(&name)
                            && !name.ends_with(&format!("_test.{ext}"))
                            && !name.ends_with(&format!("_tests.{ext}"))
                    })
        })
        .collect();
    files.sort();
    files
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/bp-host must be two levels below workspace root");
    let native_dir = repo_root.join("host").join("native");

    println!(
        "cargo:rerun-if-changed={}",
        native_dir.join("bp_host.h").display()
    );

    println!(
        "cargo:rerun-if-changed={}",
        native_dir.join("windows/bp_win_http_policy.h").display()
    );

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os == "macos" {
        let mac_dir = native_dir.join("macos");
        println!("cargo:rerun-if-changed={}", mac_dir.display());
        let headers = discover_sources(&mac_dir, "h", &[]);
        for h in &headers {
            println!("cargo:rerun-if-changed={}", h.display());
        }

        let sources = discover_sources(&mac_dir, "m", &[]);

        let mut build = cc::Build::new();
        build
            .include(&native_dir)
            .include(&mac_dir)
            .flag("-std=c23")
            .flag("-fobjc-arc")
            .warnings(false);

        for p in &sources {
            println!("cargo:rerun-if-changed={}", p.display());
            build.file(p);
        }

        // Preserve Objective-C category translation units (e.g. bp_mac_metal_source.m) in staticlib.
        build.link_lib_modifier("+whole-archive");
        build.compile("bp_host_native");

        let mut frameworks = vec![
            "AppKit",
            "CoreGraphics",
            "CoreMedia",
            "CoreVideo",
            "Foundation",
            "ImageIO",
            "IOKit",
            "IOSurface",
            "Metal",
            "QuartzCore",
            "Security",
            "UniformTypeIdentifiers",
        ];

        // Link AVFoundation / WebKit only when native macOS sources directly import them.
        // Once MB2's lazy `dlopen` + `NSClassFromString` backend lands, neither is eagerly linked.
        let mut needs_avf = false;
        let mut needs_webkit = false;
        let mut scan_files = sources.clone();
        scan_files.extend(headers);
        for path in &scan_files {
            if let Ok(text) = fs::read_to_string(path) {
                if text.contains("<AVFoundation/") || text.contains("@import AVFoundation") {
                    needs_avf = true;
                }
                if text.contains("<WebKit/") || text.contains("@import WebKit") {
                    needs_webkit = true;
                }
            }
        }
        if needs_avf {
            frameworks.push("AVFoundation");
        }
        if needs_webkit {
            frameworks.push("WebKit");
        }

        for fw in frameworks {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    } else if target_os == "windows" {
        let win_dir = native_dir.join("windows");
        println!("cargo:rerun-if-changed={}", win_dir.display());
        for hp in discover_sources(&win_dir, "h", &[]) {
            println!("cargo:rerun-if-changed={}", hp.display());
        }
        // Every Windows `.c` file is compiled as its own clean translation unit (no unity `.c` includes).
        let sources = discover_sources(&win_dir, "c", &[]);

        let mut build = cc::Build::new();
        build
            .include(&native_dir)
            .include(&win_dir)
            .define("WIN32_LEAN_AND_MEAN", None)
            .define("NOMINMAX", None)
            .define("UNICODE", None)
            .define("_UNICODE", None)
            .define("COBJMACROS", None)
            .define("_CRT_SECURE_NO_WARNINGS", None)
            .warnings(false);

        let compiler = build.get_compiler();
        if compiler.is_like_msvc() {
            build.flag("/std:c11");
            build.flag("/experimental:c11atomics");
        } else {
            build.flag("-std=c23");
        }

        for p in &sources {
            println!("cargo:rerun-if-changed={}", p.display());
            build.file(p);
        }

        // Preserve Objective-C category translation units (e.g. bp_mac_metal_source.m) in staticlib.
        // (Removed from Windows branch; only macOS ObjC categories need +whole-archive.)
        build.compile("bp_host_native");

        let libs = [
            "user32",
            "gdi32",
            "d3d11",
            "dxgi",
            "dxguid",
            "d3dcompiler",
            "dcomp",
            "mfplat",
            "mfuuid",
            "ole32",
            "oleaut32",
            "uuid",
            "shell32",
            "dwmapi",
            "shcore",
            "kernel32",
            "advapi32",
            "bcrypt",
            "windowscodecs",
            "psapi",
            "winhttp",
            "ws2_32",
            "powrprof",
        ];
        for lib in libs {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
