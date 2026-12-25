use std::env;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/bp-host must be two levels below workspace root");
    let native_dir = repo_root.join("host").join("native");

    println!("cargo:rerun-if-changed={}", native_dir.join("bp_host.h").display());

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os == "macos" {
        let mac_dir = native_dir.join("macos");
        println!("cargo:rerun-if-changed={}", mac_dir.join("bp_mac_internal.h").display());

        let sources = [
            "bp_mac_query.m",
            "bp_mac_process.m",
            "bp_mac_ipc.m",
            "bp_mac_ipc_client.m",
            "bp_mac_metal_pso.m",
            "bp_mac_metal.m",
            "bp_mac_fx.m",
            "bp_mac_media.m",
            "bp_mac_media_fx.m",
            "bp_mac_scene.m",
            "bp_mac_web.m",
            "bp_mac_legacy.m",
            "bp_mac_daemon.m",
            "bp_mac_daemon_cmd.m",
        ];

        let mut build = cc::Build::new();
        build
            .include(&native_dir)
            .include(&mac_dir)
            .flag("-std=c23")
            .flag("-fobjc-arc")
            .warnings(false);

        for src in sources {
            let p = mac_dir.join(src);
            println!("cargo:rerun-if-changed={}", p.display());
            build.file(p);
        }

        build.compile("bp_host_native");

        let frameworks = [
            "AppKit",
            "AVFoundation",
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
            "WebKit",
        ];
        for fw in frameworks {
            println!("cargo:rustc-link-lib=framework={fw}");
        }
    } else if target_os == "windows" {
        let win_dir = native_dir.join("windows");
        for hdr in ["bp_win_internal.h", "bp_win_web_com.h", "bp_win_web_util.h"] {
            println!("cargo:rerun-if-changed={}", win_dir.join(hdr).display());
        }
        // Included translation units (must trigger rebuild without double compilation)
        for inc_c in [
            "bp_win_fx.c",
            "bp_win_image_backend.c",
            "bp_win_scene.c",
            "bp_win_json_util.c",
            "bp_win_web.c",
        ] {
            println!("cargo:rerun-if-changed={}", win_dir.join(inc_c).display());
        }

        let sources = [
            "bp_win_query.c",
            "bp_win_process.c",
            "bp_win_image.c",
            "bp_win_dcomp.c",
            "bp_win_d3d11.c",
            "bp_win_media.c",
            "bp_win_ipc.c",
            "bp_win_ipc_client.c",
            "bp_win_json.c",
            "bp_win_daemon.c",
            "bp_win_legacy.c",
        ];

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

        for src in sources {
            let p = win_dir.join(src);
            println!("cargo:rerun-if-changed={}", p.display());
            build.file(p);
        }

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
        ];
        for lib in libs {
            println!("cargo:rustc-link-lib={lib}");
        }
    }
}
