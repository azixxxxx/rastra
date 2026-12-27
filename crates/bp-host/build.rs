use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

// The built-ins are plain adjacent C string literals. Keep a single source
// for runtime compilation on machines without the Windows SDK compiler.
fn build_windows_dxbc(win: &Path, out: &Path) -> bool {
    let Some(fxc) = find_fxc() else { return false };
    let mut header = String::new();
    for (file, symbol, name, prefix) in [
        ("bp_win_d3d11.c", "bp_win_k_image_hlsl", "image", "shader_"),
        (
            "bp_win_transition.c",
            "bp_transition_hlsl",
            "transition",
            "",
        ),
    ] {
        let c = fs::read_to_string(win.join(file)).expect("read built-in HLSL");
        let marker = format!("const char {symbol}[] =");
        let (_, body) = c.split_once(&marker).expect("missing built-in shader");
        let (body, _) = body.split_once("\";").expect("unterminated shader");
        let hlsl = body
            .lines()
            .map(|line| line.trim().trim_matches('"'))
            .collect::<String>()
            .replace("\\n", "\n");
        let path = out.join(format!("{name}.hlsl"));
        fs::write(&path, hlsl).expect("write built-in shader");
        for (stage, profile) in [("vs", "vs_5_0"), ("fs", "ps_5_0")] {
            let var = format!("bp_{name}_{stage}");
            let obj = out.join(format!("{var}.cso"));
            let ok = Command::new(&fxc)
                .args(["/nologo", "/O2", "/T", profile, "/E"])
                .arg(format!("{prefix}{stage}"))
                .arg("/Fo")
                .arg(&obj)
                .arg(&path)
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                return false;
            }
            let bytes = fs::read(obj).expect("read compiled shader");
            if !bytes.starts_with(b"DXBC") {
                return false;
            }
            header.push_str(&format!("static const unsigned char {var}[] = {{\n"));
            for chunk in bytes.chunks(16) {
                for b in chunk {
                    header.push_str(&format!("0x{b:02x},"));
                }
                header.push('\n');
            }
            header.push_str("};\n");
        }
    }
    fs::write(out.join("bp_win_dxbc_gen.h"), header).expect("write DXBC header");
    true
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
            .extra_warnings(false);

        let out = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR"));
        if build_windows_dxbc(&win_dir, &out) {
            build.include(&out).define("BP_WIN_HAS_DXBC", None);
        } else {
            println!("cargo:warning=FXC unavailable or failed, using runtime HLSL compilation");
        }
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

        // `dcomp.dll` is loaded on-demand via `LoadLibraryExW(..., LOAD_LIBRARY_SEARCH_SYSTEM32)`
        // in `bp_win_dcomp.c` so STATIC_DIB never imports it; `powrprof` is unused.
        let libs = [
            "user32",
            "gdi32",
            "d3d11",
            "dxgi",
            "dxguid",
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
        ];
        for lib in libs {
            println!("cargo:rustc-link-lib={lib}");
        }
        // Provide `delayimp.lib` so final MSVC binaries (`bp-app`) can pass `/DELAYLOAD:*`.
        if compiler.is_like_msvc() {
            println!("cargo:rustc-link-lib=delayimp");
        }
    }
}
