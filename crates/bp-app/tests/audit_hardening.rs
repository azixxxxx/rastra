#![cfg(any(target_os = "macos", windows))]

use bp_host::{LiveHost, WallpaperHost};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

struct Fixture(PathBuf, Option<Child>);

impl Fixture {
    fn new(tag: &str) -> Self {
        let root = std::env::temp_dir().join(format!("rastra-mt5-{tag}-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        Self(root, None)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(child) = &mut self.1 {
            if let Err(e) = child.kill() {
                eprintln!("daemon cleanup: {e}");
            }
            if let Err(e) = child.wait() {
                eprintln!("daemon wait: {e}");
            }
        }
        if let Err(e) = fs::remove_dir_all(&self.0) {
            eprintln!("fixture cleanup: {e}");
        }
    }
}

#[cfg(unix)]
#[test]
fn decoded_png_refuses_symlink_destination() {
    use bp_core::pkg::{PkgInput, build_pkg};
    use bp_core::tex::{TexFormat, build_tex_v2};
    let fixture = Fixture::new("pkg");
    let pkg = fixture.0.join("scene.pkg");
    let out = fixture.0.join("out");
    let external = fixture.0.join("external");
    fs::create_dir(&out).unwrap();
    fs::write(&external, b"unchanged").unwrap();
    std::os::unix::fs::symlink(&external, out.join("wall.png")).unwrap();
    let input = PkgInput {
        path: "wall.tex".into(),
        data: build_tex_v2(TexFormat::Rgba8888, 1, 1, &[255; 4], false),
    };
    fs::write(&pkg, build_pkg("PKGV0002", &[input]).unwrap()).unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_rastra"))
        .arg("unpack")
        .arg(pkg)
        .arg(&out)
        .arg("--decode-tex")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(out.join("wall.tex").exists());
    assert_eq!(fs::read(external).unwrap(), b"unchanged");
}

fn request(socket: &str, mut fields: Value) -> Value {
    fields["v"] = json!(1);
    fields["id"] = json!(1);
    let response = LiveHost
        .ipc_request(socket, &format!("{fields}\n"))
        .unwrap();
    serde_json::from_str(&response).unwrap()
}

// Requires an interactive desktop and exclusive ownership of the per-user daemon lock.
#[test]
#[ignore = "run on an idle desktop with cargo test -p bp-app --test audit_hardening -- --ignored"]
fn live_restore_rollback_and_frame_progress() {
    let mut fixture = Fixture::new("ipc");
    let home = fixture.0.clone();
    let socket = if cfg!(windows) {
        format!("rastra-mt5-{}", std::process::id())
    } else {
        home.join("ctl.sock").to_str().unwrap().to_owned()
    };
    let config = if cfg!(windows) {
        home.join("Rastra/config.json")
    } else {
        home.join(".config/rastra/config.json")
    };
    fs::create_dir_all(config.parent().unwrap()).unwrap();
    let first = home.join("first.png");
    let second = home.join("second.png");
    for (path, color) in [(&first, [255, 0, 0, 255]), (&second, [0, 0, 255, 255])] {
        image::RgbaImage::from_pixel(8, 8, image::Rgba(color))
            .save(path)
            .unwrap();
    }
    fs::write(&config, json!({"active_id":first}).to_string()).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_rastra"));
    cmd.env("HOME", &home).env("APPDATA", &home).args([
        "daemon",
        "--foreground",
        "--duration",
        "12",
        "--socket",
        &socket,
    ]);
    let child = cmd.spawn().unwrap();
    let pid = child.id();
    fixture.1 = Some(child);
    let status = || request(&socket, json!({"cmd":"status"}))["data"].clone();
    let metrics = || request(&socket, json!({"cmd":"metrics"}))["data"].clone();
    let start = Instant::now();
    loop {
        if LiveHost
            .ipc_request(&socket, "{\"v\":1,\"id\":1,\"cmd\":\"status\"}\n")
            .is_ok()
            && status()["target"] == json!(first)
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "restore timed out"
        );
        sleep(Duration::from_millis(50));
    }
    assert_eq!(status()["pid"], pid);
    fs::write(&config, json!({"active_id":second}).to_string()).unwrap();
    let contender = cmd.output().unwrap();
    assert!(!contender.status.success());
    assert!(String::from_utf8_lossy(&contender.stderr).contains("-8"));
    assert_eq!(status()["target"], json!(first));

    let before = metrics()["active_displays"].clone();
    assert!(before.as_u64().unwrap() > 0);
    for bad in [
        #[cfg(windows)]
        json!({"cmd":"apply","display":"missing","target":second,"render_scale":0.5}),
        json!({"cmd":"apply","target":home.join("missing.png")}),
        json!({"cmd":"apply","fx_hlsl":"bad","packed_fx":vec![0;64]}),
        json!({"cmd":"apply","target":second,"packed_params":[256],
            "fx_hlsl":"bad","packed_fx":vec![0;64]}),
    ] {
        assert_eq!(request(&socket, bad)["ok"], false);
        assert_eq!(status()["target"], json!(first));
        assert_eq!(metrics()["active_displays"], before);
    }

    #[cfg(windows)]
    for bad in [
        json!({"cmd":"apply","target":second,"mode":"video"}),
        json!({"cmd":"apply","target":second,"display":false}),
        json!({"cmd":"apply","target":second,"fps":0}),
        json!({"cmd":"apply","target":second,"volume":101}),
        json!({"cmd":"apply","target":second,"params":[]}),
        json!({"cmd":"apply","target":second,"render_scale":1.1}),
        json!({"cmd":"apply","target":second,"scale":"bad","tray":false}),
        json!({"cmd":"apply","target":second,"hlsl":"invalid","render_scale":0.5}),
        json!({"cmd":"apply","target":second,"fx_hlsl":"bad","packed_fx":vec![0;64]}),
    ] {
        let old = status();
        assert_eq!(request(&socket, bad)["ok"], false);
        let current = status();
        for key in ["target", "display", "render_scale", "tray", "transition"] {
            assert_eq!(old[key], current[key]);
        }
        assert_eq!(metrics()["active_displays"], before);
    }

    let apply = json!({"cmd":"apply","target":second,"render_scale":0.5,"pause_fs":false,
        "pause_bat":false,"transition":"dew","transition_ms":350,"pause_flywheel_ms":0});
    assert_eq!(request(&socket, apply)["ok"], true);
    assert_eq!(status()["render_scale"], 0.5);
    assert_eq!(status()["target"], json!(second));
    #[cfg(windows)]
    {
        sleep(Duration::from_millis(700));
        let frames = || metrics()["frame_count"].as_u64().unwrap();
        let initial = frames();
        assert_eq!(
            request(
                &socket,
                json!({"cmd":"apply","target":first,"render_scale":0.5,
            "pause_fs":false,"pause_bat":false})
            )["ok"],
            true
        );
        sleep(Duration::from_millis(750));
        let settled = frames();
        assert!(settled > initial);
        if status()["reduced_motion"] == false {
            assert!(settled > initial + before.as_u64().unwrap());
        }
        sleep(Duration::from_millis(200));
        assert_eq!(frames(), settled);
    }
    #[cfg(target_os = "macos")]
    {
        use std::io::{Read, Write};
        let mut stalled = std::os::unix::net::UnixStream::connect(&socket).unwrap();
        stalled
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let began = Instant::now();
        stalled.write_all(b"{").unwrap();
        sleep(Duration::from_millis(1200));
        stalled.write_all(b" ").unwrap();
        assert_eq!(status()["pid"], pid);
        assert_eq!(stalled.read(&mut [0]).unwrap(), 0);
        assert!(began.elapsed() < Duration::from_secs(3));
        assert_eq!(status()["pid"], pid);
    }
    assert_eq!(request(&socket, json!({"cmd":"stop"}))["ok"], true);
    assert!(fixture.1.as_mut().unwrap().wait().unwrap().success());
    fixture.1 = None;
}
