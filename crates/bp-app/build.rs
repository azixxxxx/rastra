use std::env;
use std::path::PathBuf;
use std::process::Command;

fn resource_compiler(tool: &cc::Tool) -> Command {
    let mut command = tool.to_command();
    command.arg("/nologo").arg("/fo");
    command
}

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .expect("crates/bp-app must sit two levels under workspace root");
    let assets_dir = repo_root.join("assets");
    let icon_rc = assets_dir.join("icon.rc");
    let icon_ico = assets_dir.join("icon.ico");
    let app_manifest = assets_dir.join("rastra.manifest");

    println!("cargo:rerun-if-changed={}", icon_rc.display());
    println!("cargo:rerun-if-changed={}", icon_ico.display());
    println!("cargo:rerun-if-changed={}", app_manifest.display());

    if !icon_rc.exists() || !icon_ico.exists() || !app_manifest.exists() {
        panic!(
            "missing Windows resources: {} / {} / {}",
            icon_rc.display(),
            icon_ico.display(),
            app_manifest.display()
        );
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_out = out_dir.join("rastra_icon.res");
    let target = env::var("TARGET").expect("TARGET");
    let status = if let Some(tool) = cc::windows_registry::find_tool(&target, "rc.exe") {
        resource_compiler(&tool)
            .arg(&res_out)
            .arg(&icon_rc)
            .current_dir(&assets_dir)
            .status()
            .expect("failed to execute Windows resource compiler")
    } else if let Ok(tool) = env::var("RC") {
        Command::new(tool)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_out)
            .arg(&icon_rc)
            .current_dir(&assets_dir)
            .status()
            .expect("failed to execute RC for assets/icon.rc")
    } else if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("gnu") {
        Command::new("windres")
            .arg("--input-format=rc")
            .arg("--output-format=coff")
            .arg("-o")
            .arg(&res_out)
            .arg(&icon_rc)
            .current_dir(&assets_dir)
            .status()
            .expect("failed to execute windres for assets/icon.rc")
    } else {
        panic!("no Windows resource compiler found; install rc.exe/llvm-rc or set RC");
    };

    assert!(
        status.success(),
        "Windows resource compiler failed for assets/icon.rc (exit: {status})"
    );
    println!("cargo:rustc-link-arg-bin=rastra={}", res_out.display());

    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        println!("cargo:rustc-link-lib=delayimp");
        for dll in [
            "d3d11.dll",
            "dxgi.dll",
            "mfplat.dll",
            "winhttp.dll",
            "ws2_32.dll",
            "bcrypt.dll",
            "dwrite.dll",
            "shell32.dll",
            "oleaut32.dll",
            "dwmapi.dll",
        ] {
            println!("cargo:rustc-link-arg-bin=rastra=/DELAYLOAD:{dll}");
        }
    }
}
