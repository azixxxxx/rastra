use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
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
            let mut mbuild = cc::Build::new();
            mbuild.include(&ui_dir);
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
        println!("cargo:rerun-if-changed={}", d3d_c.display());
        println!("cargo:rerun-if-changed={}", win_window.display());
        println!("cargo:rerun-if-changed={}", d3d_preview.display());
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
            build.file(&d3d_c);
            build.file(&win_window);
            build.file(&d3d_preview);
            build.define("UNICODE", None);
            build.define("_UNICODE", None);
            build.define("COBJMACROS", None);
            println!("cargo:rustc-cfg=bp_ui_has_presenter");
            for lib in [
                "d3d11",
                "dxgi",
                "dxguid",
                "d3dcompiler",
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
