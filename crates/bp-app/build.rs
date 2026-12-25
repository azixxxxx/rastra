use std::env;
use std::path::PathBuf;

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

    println!("cargo:rerun-if-changed={}", icon_rc.display());
    println!("cargo:rerun-if-changed={}", icon_ico.display());

    if !icon_rc.exists() || !icon_ico.exists() {
        panic!(
            "missing Windows icon resources: {} / {}",
            icon_rc.display(),
            icon_ico.display()
        );
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let res_out = out_dir.join("bloodpaper_icon.res");
    let target = env::var("TARGET").expect("TARGET");

    let mut cmd = if let Some(rc_tool) = cc::windows_registry::find_tool(&target, "rc.exe") {
        let mut c = rc_tool.to_command();
        c.arg("/nologo")
            .arg("/fo")
            .arg(&res_out)
            .arg(&icon_rc);
        c
    } else {
        let mut c = std::process::Command::new("rc.exe");
        c.arg("/nologo")
            .arg("/fo")
            .arg(&res_out)
            .arg(&icon_rc);
        c
    };

    cmd.current_dir(&assets_dir);
    let status = cmd
        .status()
        .expect("failed to execute rc.exe for assets/icon.rc");
    assert!(
        status.success(),
        "rc.exe failed to compile assets/icon.rc (exit: {status})"
    );
    println!("cargo:rustc-link-arg-bin=bloodpaper={}", res_out.display());
}
