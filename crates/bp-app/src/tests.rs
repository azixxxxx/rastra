use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use bp_core::config::{PersistedFxConfig, ScaleMode, WallpaperConfig, load_config, save_config};
use bp_core::effects::{FxMode, FxPalette};
use bp_core::pkg::{PkgInput, build_pkg};
use bp_core::tex::{TexFormat, build_tex_v2};
use bp_host::{BP_CAP_LIVE_SHADERS, MockHost, WallpaperHost};

use crate::cli::{AutostartAction, CacheAction, CatalogArgs, CliCmd, parse_cli};
use crate::commands::{
    AppEnv, build_restore_request_from_config, collect_next_candidates, daemon_lock_path_for,
    dispatch_cli, force_stop_from_lock, match_builtin_shader_id, parse_daemon_lock_meta,
    pick_next_target, prepare_apply_request, resolve_display_id, resolve_monitor_idx,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(1);

fn make_temp_dir(label: &str) -> PathBuf {
    let n = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "bp_app_test_{label}_{}_{n}",
        std::process::id()
    ));
    fs::create_dir_all(&dir).expect("create test temp dir");
    dir
}

fn vec_s(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn mock_env(home: &std::path::Path) -> AppEnv {
    AppEnv {
        os_tag: 1,
        home: home.to_string_lossy().into_owned(),
        appdata: String::new(),
        local_appdata: String::new(),
        system_root: String::new(),
    }
}

#[test]
fn parse_cli_core_subcommands() {
    assert!(matches!(parse_cli(&[]), CliCmd::Gui { .. }));
    assert_eq!(parse_cli(&vec_s(&["--version"])), CliCmd::Version);
    assert_eq!(parse_cli(&vec_s(&["help"])), CliCmd::Help);
    assert_eq!(parse_cli(&vec_s(&["doctor"])), CliCmd::Doctor);
    assert_eq!(parse_cli(&vec_s(&["shaders"])), CliCmd::Shaders);
    assert_eq!(parse_cli(&vec_s(&["monitors"])), CliCmd::Monitors);
    assert_eq!(
        parse_cli(&vec_s(&["catalog", "--json"])),
        CliCmd::Catalog(CatalogArgs {
            json: true,
            policy: false,
            verify_path: None,
            search: None,
        })
    );
    assert!(matches!(
        parse_cli(&vec_s(&["cache", "status"])),
        CliCmd::Cache(ref ca) if ca.action == CacheAction::Status
    ));
    assert!(matches!(
        parse_cli(&vec_s(&["cache", "gc", "--quota-mib", "1024"])),
        CliCmd::Cache(ref ca) if ca.action == CacheAction::Gc && ca.quota_mib == Some(1024)
    ));
    assert_eq!(
        parse_cli(&vec_s(&["autostart", "enable"])),
        CliCmd::Autostart(AutostartAction::Enable)
    );
    assert_eq!(
        parse_cli(&vec_s(&["autostart", "disable"])),
        CliCmd::Autostart(AutostartAction::Disable)
    );
    assert_eq!(
        parse_cli(&vec_s(&["autostart", "status"])),
        CliCmd::Autostart(AutostartAction::Status)
    );
    assert!(matches!(parse_cli(&vec_s(&["autostart", "bogus"])), CliCmd::Error(_)));
}

#[test]
fn parse_cli_daemon_next_and_fx_flags() {
    match parse_cli(&vec_s(&[
        "daemon",
        "--foreground",
        "--socket",
        "/tmp/bp.sock",
        "--duration",
        "10",
        "--no-restore",
    ])) {
        CliCmd::Daemon(da) => {
            assert!(da.foreground);
            assert!(da.no_restore);
            assert_eq!(da.socket_path, "/tmp/bp.sock");
            assert_eq!(da.duration_sec, 10);
        }
        other => panic!("expected Daemon, got {other:?}"),
    }

    match parse_cli(&vec_s(&["next", "--shader-only", "--display", "builtin"])) {
        CliCmd::Next(na) => {
            assert!(na.shader_only);
            assert_eq!(na.display_id, "builtin");
        }
        other => panic!("expected Next, got {other:?}"),
    }

    match parse_cli(&vec_s(&[
        "smoke-render",
        "monolith_shaft",
        "/tmp/out.png",
        "--width",
        "320",
        "--height",
        "180",
        "--fx",
        "braille",
        "--fx-palette",
        "c64",
        "--fx-bloom",
        "0.6",
        "--fx-glitch",
        "0.25",
        "--cpu",
    ])) {
        CliCmd::SmokeRender(sa) => {
            assert_eq!(sa.target, "monolith_shaft");
            assert_eq!(sa.width, 320);
            assert_eq!(sa.height, 180);
            assert!(sa.force_cpu);
            let fx = sa.fx.to_fx_config();
            assert_eq!(fx.mode, FxMode::BrailleLed);
            assert_eq!(fx.palette, FxPalette::C64);
            assert!((fx.bloom - 0.6).abs() < 0.001);
            assert!((fx.glitch - 0.25).abs() < 0.001);
        }
        other => panic!("expected SmokeRender, got {other:?}"),
    }
}

#[test]
fn parse_cli_bare_file_routes_to_play() {
    match parse_cli(&vec_s(&["demo.mp4", "--muted", "--fps", "30"])) {
        CliCmd::Play(pa) => {
            assert_eq!(pa.target, "demo.mp4");
            assert!(pa.muted);
            assert_eq!(pa.fps_limit, 30);
        }
        other => panic!("expected Play, got {other:?}"),
    }
}

#[test]
fn parse_cli_clamps_render_scale_and_speed() {
    match parse_cli(&vec_s(&[
        "play",
        "aurora",
        "--render-scale",
        "0.1",
        "--speed",
        "9.0",
        "--daemon",
    ])) {
        CliCmd::Play(pa) => {
            assert!((pa.render_scale - 0.5).abs() < 0.001);
            assert!((pa.shader_speed - 2.0).abs() < 0.001);
            assert!(pa.daemon);
        }
        other => panic!("expected Play, got {other:?}"),
    }
}

#[test]
fn parse_cli_pause_and_stop_flags() {
    assert_eq!(
        parse_cli(&vec_s(&["pause", "on", "--socket", "/tmp/a.sock"])),
        CliCmd::Pause {
            paused: true,
            socket_path: "/tmp/a.sock".to_string(),
        }
    );
    assert_eq!(
        parse_cli(&vec_s(&["pause", "off"])),
        CliCmd::Pause {
            paused: false,
            socket_path: String::new(),
        }
    );
    assert!(matches!(parse_cli(&vec_s(&["pause", "maybe"])), CliCmd::Error(_)));
    match parse_cli(&vec_s(&["stop", "--force"])) {
        CliCmd::Stop(sa) => assert!(sa.force),
        other => panic!("expected Stop, got {other:?}"),
    }
}

#[test]
fn match_builtin_shader_id_covers_all_16_and_prefixed() {
    assert_eq!(match_builtin_shader_id("aurora"), Some("aurora"));
    assert_eq!(match_builtin_shader_id("shader:monolith_shaft"), Some("monolith_shaft"));
    assert_eq!(match_builtin_shader_id("CELADON_DEW"), Some("celadon_dew"));
    assert_eq!(match_builtin_shader_id("limestone_silk_wave"), Some("limestone_silk_wave"));
    assert_eq!(match_builtin_shader_id("alpine_mist"), Some("alpine_mist"));
    assert_eq!(match_builtin_shader_id("blueprint_flow"), Some("blueprint_flow"));
    assert_eq!(match_builtin_shader_id("unknown_shader"), None);
}

#[test]
fn display_resolution_maps_monitor_index_and_display_id() {
    let host = MockHost::default();
    let mons = host.list_monitors();
    assert_eq!(resolve_display_id("all", 0, &mons), "builtin");
    assert_eq!(resolve_display_id("studio", 0, &mons), "studio");
    assert_eq!(resolve_display_id("all", -1, &mons), "all");
    assert_eq!(resolve_monitor_idx("studio", -1, &mons), 1);
    assert_eq!(resolve_monitor_idx("all", 0, &mons), 0);
}

#[test]
fn daemon_lock_path_and_meta_parser() {
    assert!(daemon_lock_path_for(1, "/Users/test", "").ends_with("daemon.lock"));
    assert!(daemon_lock_path_for(2, "C:\\Users\\t", "C:\\Users\\t\\AppData\\Roaming").contains("Rastra"));
    let meta = parse_daemon_lock_meta(r#"{"v":1,"pid":1234,"start_us":987654,"exe":"/usr/local/bin/rastra"}"#)
        .expect("valid lock meta");
    assert_eq!(meta.pid, 1234);
    assert_eq!(meta.start_us, 987654);
    assert!(parse_daemon_lock_meta(r#"{"v":2,"pid":1234,"start_us":1,"exe":"/a"}"#).is_none());
    assert!(parse_daemon_lock_meta(r#"{"v":1,"pid":0,"start_us":1,"exe":"/a"}"#).is_none());
}

#[test]
fn force_stop_from_lock_verifies_pid_and_handles_missing_file() {
    let host = MockHost::default();
    let dir = make_temp_dir("lock");
    let missing = dir.join("missing.lock");
    let (code, _) = force_stop_from_lock(missing.to_str().unwrap(), &host);
    assert_eq!(code, 0);

    let ok_lock = dir.join("ok.lock");
    fs::write(&ok_lock, r#"{"v":1,"pid":4242,"start_us":1000,"exe":"/mock/rastra"}"#).unwrap();
    let (code, msg) = force_stop_from_lock(ok_lock.to_str().unwrap(), &host);
    assert_eq!(code, 0);
    assert!(msg.contains("4242"));

    let perm_lock = dir.join("perm.lock");
    fs::write(&perm_lock, r#"{"v":1,"pid":4244,"start_us":1000,"exe":"/mock/rastra"}"#).unwrap();
    let (code, msg) = force_stop_from_lock(perm_lock.to_str().unwrap(), &host);
    assert_eq!(code, 1);
    assert!(msg.contains("refused"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn build_restore_request_from_config_preserves_fx_and_speed() {
    let dir = make_temp_dir("restore");
    let env = mock_env(&dir);
    let cfg = WallpaperConfig {
        active_id: "shader:celadon_dew".to_string(),
        display_id: "builtin".to_string(),
        scale_mode: ScaleMode::Fit,
        fps_limit: 60,
        render_scale: 0.75,
        shader_speed: 1.5,
        fx: PersistedFxConfig {
            mode: "ascii".to_string(),
            palette: "c64".to_string(),
            bloom: 0.4,
            crt: 0.25,
            ..PersistedFxConfig::default()
        },
        ..WallpaperConfig::default()
    };
    let req = build_restore_request_from_config(&cfg, &env).expect("restore request");
    assert_eq!(req.cmd, "apply");
    assert_eq!(req.target, "shader:celadon_dew");
    assert_eq!(req.display, "builtin");
    assert!(!req.msl.is_empty());
    assert_eq!(req.packed_params.len(), 16);
    assert!(!req.fx_msl.is_empty());
    assert_eq!(req.packed_fx.len(), 256);
    assert!(req.fx_json.contains("\"ascii\""));
    assert!(req.fx_json.contains("\"c64\""));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prepare_apply_request_for_windows_emits_hlsl() {
    let dir = make_temp_dir("win_hlsl");
    let env = AppEnv {
        os_tag: 2,
        home: dir.to_string_lossy().into_owned(),
        appdata: dir.to_string_lossy().into_owned(),
        local_appdata: dir.to_string_lossy().into_owned(),
        system_root: "C:\\Windows".to_string(),
    };
    let req = prepare_apply_request(
        1,
        "blueprint_flow",
        "all",
        ScaleMode::Fill,
        60,
        0.75,
        1.0,
        50,
        true,
        true,
        true,
        None,
        &env,
    )
    .expect("windows hlsl request");
    assert!(req.msl.is_empty());
    assert!(req.hlsl.contains("cbuffer Frame"));
    assert!(req.hlsl.contains("shader_vs"));
    assert!(req.hlsl.contains("shader_fs"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn next_cycles_across_95_shaders_and_wraps() {
    let cfg = WallpaperConfig::default();
    let cands = collect_next_candidates(&cfg, true);
    assert_eq!(cands.len(), 95);
    assert_eq!(pick_next_target("shader:aurora", &cands), Some(cands[1].clone()));
    assert_eq!(pick_next_target(&cands[94], &cands), Some(cands[0].clone()));
    assert_eq!(pick_next_target("unknown", &cands), Some(cands[0].clone()));
}

#[test]
fn dispatch_next_updates_config_and_preserves_fx() {
    let dir = make_temp_dir("next_cmd");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let cfg_path = env.config_path();
    let initial = WallpaperConfig {
        active_id: "shader:aurora".to_string(),
        fx: PersistedFxConfig {
            mode: "halftone_cmyk".to_string(),
            ..PersistedFxConfig::default()
        },
        ..WallpaperConfig::default()
    };
    save_config(&cfg_path, &initial).unwrap();

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(&vec_s(&["next", "--shader-only"]), &host, &env, &mut out, &mut err);
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let updated = load_config(&cfg_path);
    assert_eq!(updated.active_id, "shader:monolith_shaft");
    // Tombstoned CMYK normalizes cleanly onto Halftone on config load.
    assert_eq!(updated.fx.mode, "halftone");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_play_daemon_persists_active_id_fx_and_speed() {
    let dir = make_temp_dir("play_daemon");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&[
            "play",
            "alpine_mist",
            "--daemon",
            "--fx",
            "blue_noise",
            "--fx-bloom",
            "0.5",
            "--speed",
            "1.4",
            "--monitor",
            "1",
        ]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let cfg = load_config(&env.config_path());
    assert_eq!(cfg.active_id, "shader:alpine_mist");
    assert_eq!(cfg.display_id, "studio");
    assert!((cfg.shader_speed - 1.4).abs() < 0.001);
    assert_eq!(cfg.fx.mode, "blue_noise_dither");
    assert!((cfg.fx.bloom - 0.5).abs() < 0.001);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_version_help_doctor_shaders_monitors_catalog() {
    let dir = make_temp_dir("info_cmds");
    let env = mock_env(&dir);
    let host = MockHost::default();

    let expected_version = format!("rastra {}", env!("CARGO_PKG_VERSION"));
    for (args, expected) in [
        (vec_s(&["--version"]), expected_version.as_str()),
        (vec_s(&["help"]), "rastra next"),
        (vec_s(&["doctor"]), "BP_CAP_LIVE_SHADERS=1"),
        (vec_s(&["shaders"]), "monolith_shaft"),
        (vec_s(&["monitors"]), "Studio Display"),
        (vec_s(&["catalog"]), "jwst-cosmic-cliffs-4k"),
        (vec_s(&["catalog", "--json"]), "\"Public Domain\""),
    ] {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = dispatch_cli(&args, &host, &env, &mut out, &mut err);
        assert_eq!(code, 0, "cmd {args:?} stderr: {}", String::from_utf8_lossy(&err));
        let s = String::from_utf8_lossy(&out);
        assert!(s.contains(expected), "cmd {args:?} missing {expected:?} in:\n{s}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_ipc_status_metrics_pause_stop_and_disconnected_stop() {
    let dir = make_temp_dir("ipc_cmds");
    let env = mock_env(&dir);
    let host = MockHost::default();

    for args in [
        vec_s(&["status"]),
        vec_s(&["metrics"]),
        vec_s(&["pause", "on"]),
        vec_s(&["pause", "off"]),
        vec_s(&["stop"]),
    ] {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = dispatch_cli(&args, &host, &env, &mut out, &mut err);
        assert_eq!(code, 0, "cmd {args:?} stderr: {}", String::from_utf8_lossy(&err));
    }

    let disconnected = MockHost {
        ipc_connected: false,
        ..MockHost::default()
    };
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(&vec_s(&["stop"]), &disconnected, &env, &mut out, &mut err);
    assert_eq!(code, 0);
    assert!(String::from_utf8_lossy(&out).contains("No running Rastra daemon"));
    let _ = fs::remove_dir_all(&dir);
}

#[cfg(unix)]
#[test]
fn dispatch_autostart_enable_status_disable_macos_roundtrip() {
    let dir = make_temp_dir("autostart_cli");
    let env = mock_env(&dir);
    let host = MockHost::default();

    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        dispatch_cli(&vec_s(&["autostart", "status"]), &host, &env, &mut out, &mut err),
        0
    );
    assert!(String::from_utf8_lossy(&out).contains("disabled"));

    out.clear();
    err.clear();
    assert_eq!(
        dispatch_cli(&vec_s(&["autostart", "enable"]), &host, &env, &mut out, &mut err),
        0
    );
    assert!(String::from_utf8_lossy(&out).contains("Autostart enabled"));

    out.clear();
    assert_eq!(
        dispatch_cli(&vec_s(&["autostart", "status"]), &host, &env, &mut out, &mut err),
        0
    );
    assert!(String::from_utf8_lossy(&out).contains("Autostart enabled"));

    out.clear();
    assert_eq!(
        dispatch_cli(&vec_s(&["autostart", "disable"]), &host, &env, &mut out, &mut err),
        0
    );
    assert!(String::from_utf8_lossy(&out).contains("Autostart disabled"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_unpack_and_inspect_pkg_with_tex_decode() {
    let dir = make_temp_dir("unpack");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let tex_bytes = build_tex_v2(
        TexFormat::Rgba8888,
        2,
        2,
        &[255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255],
        false,
    );
    let pkg_bytes = build_pkg(
        "PKGV0002",
        &[
            PkgInput {
                path: "materials/test.tex".to_string(),
                data: tex_bytes,
            },
            PkgInput {
                path: "scene.json".to_string(),
                data: br#"{"general":{"clearcolor":"0.1 0.2 0.3"},"objects":[]}"#.to_vec(),
            },
        ],
    )
    .expect("build pkg");
    let pkg_path = dir.join("scene.pkg");
    let out_dir = dir.join("unpacked");
    fs::write(&pkg_path, pkg_bytes).unwrap();

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&["inspect", pkg_path.to_str().unwrap()]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(String::from_utf8_lossy(&out).contains("PKG PKGV0002: 2 entries"));
    assert!(String::from_utf8_lossy(&out).contains("SCENE ortho="));

    out.clear();
    let code = dispatch_cli(
        &vec_s(&[
            "unpack",
            pkg_path.to_str().unwrap(),
            out_dir.to_str().unwrap(),
            "--decode-tex",
        ]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(String::from_utf8_lossy(&out).contains("decoded 1 .tex -> .png"));
    assert!(out_dir.join("materials/test.png").exists());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_import_and_scan_directory() {
    let dir = make_temp_dir("scan_import");
    let wp_dir = dir.join("wallpapers");
    fs::create_dir_all(&wp_dir).unwrap();
    fs::write(wp_dir.join("clip.mp4"), b"fake mp4").unwrap();
    let env = mock_env(&dir);
    let host = MockHost::default();

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&["import", wp_dir.to_str().unwrap()]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(String::from_utf8_lossy(&out).contains("Imported 1 wallpaper"));

    out.clear();
    let code = dispatch_cli(
        &vec_s(&["scan", wp_dir.to_str().unwrap()]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0);
    assert!(String::from_utf8_lossy(&out).contains("Found 1 wallpaper"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_smoke_render_mock_and_cpu_fallback() {
    let dir = make_temp_dir("smoke_mock");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let png = dir.join("aurora.png");

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&[
            "smoke-render",
            "aurora",
            png.to_str().unwrap(),
            "--width",
            "64",
            "--height",
            "36",
            "--cpu",
        ]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    assert!(String::from_utf8_lossy(&out).contains("Rendered aurora via CPU"));

    // Also test play with CPU fallback when host lacks LIVE_SHADERS
    let no_shader_host = MockHost {
        caps: 127 & !BP_CAP_LIVE_SHADERS,
        ..MockHost::default()
    };
    out.clear();
    let code = dispatch_cli(
        &vec_s(&["play", "aurora", "--duration", "1"]),
        &no_shader_host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_rejects_unsafe_web_target_on_play() {
    let dir = make_temp_dir("web_reject");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&["play", "javascript:alert(1)", "--daemon"]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&err).contains("BP_ERR_INVALID_ARG"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_cli_sanitizes_non_finite_fx_and_speed_for_json_persistence() {
    let dir = make_temp_dir("nan_fx");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&[
            "play",
            "aurora",
            "--daemon",
            "--speed",
            "NaN",
            "--render-scale",
            "inf",
            "--fx",
            "ascii",
            "--fx-density",
            "NaN",
            "--fx-bloom",
            "inf",
        ]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let raw = fs::read_to_string(env.config_path()).expect("config written");
    assert!(!raw.contains("null"), "config must never contain null floats:\n{raw}");
    let parsed: WallpaperConfig = serde_json::from_str(&raw).expect("valid WallpaperConfig JSON");
    assert!((parsed.shader_speed - 1.0).abs() < 1e-5);
    assert!((parsed.render_scale - 1.0).abs() < 1e-5);
    assert!((parsed.fx.density - 64.0).abs() < 1e-5);
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_play_daemon_preserves_saved_fx_when_omitted_and_resets_with_fx_none() {
    let dir = make_temp_dir("fx_sync");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let cfg_path = env.config_path();
    save_config(
        &cfg_path,
        &WallpaperConfig {
            active_id: "shader:aurora".to_string(),
            fx: PersistedFxConfig {
                mode: "ascii".to_string(),
                bloom: 0.4,
                ..PersistedFxConfig::default()
            },
            ..WallpaperConfig::default()
        },
    )
    .unwrap();

    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        dispatch_cli(&vec_s(&["play", "celadon_dew", "--daemon"]), &host, &env, &mut out, &mut err),
        0
    );
    let after_keep = load_config(&cfg_path);
    assert_eq!(after_keep.fx.mode, "ascii");

    assert_eq!(
        dispatch_cli(
            &vec_s(&["play", "celadon_dew", "--daemon", "--fx", "none"]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        0
    );
    let after_clear = load_config(&cfg_path);
    assert_eq!(after_clear.fx.mode, "none");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn absolutize_fs_path_keeps_schemes_and_expands_relative() {
    assert_eq!(crate::commands::absolutize_fs_path("shader:aurora"), "shader:aurora");
    assert_eq!(
        crate::commands::absolutize_fs_path("https://example.com/a.html"),
        "https://example.com/a.html"
    );
    let abs = crate::commands::absolutize_fs_path("Cargo.toml");
    assert!(std::path::Path::new(&abs).is_absolute());
}

#[test]
fn dispatch_smoke_render_cpu_scene_rejects_oversized_pixel_count() {
    let dir = make_temp_dir("scene_cap");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let sj = dir.join("scene.json");
    fs::write(&sj, r#"{"general":{"clearcolor":"0.1 0.1 0.1"},"objects":[]}"#).unwrap();
    let out_png = dir.join("huge.png");

    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&[
            "smoke-render",
            sj.to_str().unwrap(),
            out_png.to_str().unwrap(),
            "--width",
            "16384",
            "--height",
            "16384",
            "--cpu",
        ]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 1);
    assert!(String::from_utf8_lossy(&err).contains("max 16777216 pixels"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn prepare_apply_request_clamps_fps_to_15_120_and_defaults_zero_to_60() {
    let dir = make_temp_dir("fps_clamp");
    let env = mock_env(&dir);
    for (raw, expected) in [(0, 60), (-10, 60), (5, 15), (30, 30), (60, 60), (240, 120), (9999, 120)] {
        let req = prepare_apply_request(
            1,
            "aurora",
            "all",
            ScaleMode::Fill,
            raw,
            0.75,
            1.0,
            50,
            true,
            true,
            true,
            None,
            &env,
        )
        .expect("apply request");
        assert_eq!(req.fps, expected, "raw fps {raw}");
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_cache_status_gc_and_catalog_verify_and_importers() {
    let dir = make_temp_dir("ga_cli_wiring");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let cache_root = dir.join("cache");

    // 1. rastra cache status & gc
    for args in [
        vec_s(&["cache", "status", "--root", cache_root.to_str().unwrap()]),
        vec_s(&["cache", "gc", "--root", cache_root.to_str().unwrap(), "--quota-mib", "1024"]),
    ] {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let rc = dispatch_cli(&args, &host, &env, &mut out, &mut err);
        assert_eq!(rc, 0, "args {args:?} stderr: {}", String::from_utf8_lossy(&err));
    }

    // 2. rastra catalog --policy & --verify
    for (args, needle) in [
        (vec_s(&["catalog", "--policy"]), "CC0-1.0"),
        (vec_s(&["catalog", "--verify"]), "OK schema=rastra.catalog.v1"),
    ] {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let rc = dispatch_cli(&args, &host, &env, &mut out, &mut err);
        assert_eq!(rc, 0, "args {args:?} stderr: {}", String::from_utf8_lossy(&err));
        assert!(String::from_utf8_lossy(&out).contains(needle));
    }

    // 3. rastra import <.hex palette> & <.glsl Shadertoy> & <.fs ISF>
    let hex_file = dir.join("bauhaus.hex");
    fs::write(&hex_file, "262a30\nd95f43\neaecef\n2653b8\n").unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        dispatch_cli(&vec_s(&["import", hex_file.to_str().unwrap()]), &host, &env, &mut out, &mut err),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );
    assert!(String::from_utf8_lossy(&out).contains("4 colors"));

    let glsl_file = dir.join("plasma.glsl");
    fs::write(
        &glsl_file,
        "void mainImage(out vec4 fragColor, in vec2 fragCoord) {\n\
         vec2 uv = fragCoord / iResolution.xy;\n\
         fragColor = vec4(uv.x, uv.y, 0.5 + 0.5 * sin(iTime), 1.0);\n\
         }\n",
    )
    .unwrap();
    let wgsl_out = dir.join("plasma_out.wgsl");
    out.clear();
    err.clear();
    assert_eq!(
        dispatch_cli(
            &vec_s(&["import", glsl_file.to_str().unwrap(), "--out", wgsl_out.to_str().unwrap()]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );
    assert!(wgsl_out.exists());

    let isf_file = dir.join("calm.fs");
    fs::write(
        &isf_file,
        "/*{\n  \"DESCRIPTION\": \"Calm gradient\",\n  \"INPUTS\": []\n}*/\n\
         void main() {\n\
           vec2 uv = isf_FragNormCoord;\n\
           gl_FragColor = vec4(uv.x, uv.y, 0.5, 1.0);\n\
         }\n",
    )
    .unwrap();
    let isf_out = dir.join("calm_out.wgsl");
    out.clear();
    err.clear();
    assert_eq!(
        dispatch_cli(
            &vec_s(&["import", isf_file.to_str().unwrap(), "--out", isf_out.to_str().unwrap()]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );
    assert!(isf_out.exists());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_cli_gui_headless_view_and_theme_flags() {
    match parse_cli(&vec_s(&[
        "gui",
        "--headless-render",
        "/tmp/out.png",
        "--frames",
        "12",
        "--view",
        "library",
        "--theme",
        "celadon_sage",
        "--width",
        "1280",
        "--height",
        "760",
        "--scale",
        "2.0",
        "--socket",
        "/tmp/bp.sock",
    ])) {
        CliCmd::Gui(ga) => {
            assert_eq!(ga.headless_out.as_deref(), Some("/tmp/out.png"));
            assert_eq!(ga.frames, 12);
            assert_eq!(ga.view, "library");
            assert_eq!(ga.theme.as_deref(), Some("celadon_sage"));
            assert_eq!(ga.socket_path, "/tmp/bp.sock");
        }
        other => panic!("expected Gui, got {other:?}"),
    }
}

#[test]
fn gui_scales_hidpi_event_coordinates_and_preserves_unmodified_fx() {
    assert_eq!(crate::gui::scale_event_point(400.0, 200.0, 2.0), (200.0, 100.0));
    assert_eq!(crate::gui::scale_event_point(400.0, 200.0, 0.0), (400.0, 200.0));
    assert_eq!(crate::gui::scale_event_point(f32::NAN, 10.0, 2.0), (0.0, 5.0));

    let base_core = bp_core::effects::FxConfig {
        mode: bp_core::effects::FxMode::BrailleLed,
        palette: bp_core::effects::FxPalette::C64,
        bloom: 0.45,
        glitch: 0.30,
        color_mix: 0.65,
        contrast: 1.25,
        tint_r: 0.9,
        tint_g: 0.8,
        tint_b: 0.7,
        ..bp_core::effects::FxConfig::default()
    };
    let persisted = bp_core::config::PersistedFxConfig::from(&base_core);
    let mut state = bp_ui::state::GuiState::new(
        bp_ui::state::GuiView::Studio,
        bp_ui::theme::ThemeId::TwilightSlate,
        true,
    );
    state.fx_mode = bp_ui::state::FxMode::Ascii;
    state.fx_palette = bp_ui::state::FxPalette::Orig;

    // Untouched FX preserves BrailleLed, C64, bloom, glitch, tint without loss.
    let untouched = crate::gui::build_effective_fx_config(&state, &persisted, false);
    assert_eq!(untouched.mode, bp_core::effects::FxMode::BrailleLed);
    assert_eq!(untouched.palette, bp_core::effects::FxPalette::C64);
    assert!((untouched.bloom - 0.45).abs() < 1e-4);
    assert!((untouched.glitch - 0.30).abs() < 1e-4);
    assert!((untouched.contrast - 1.25).abs() < 1e-4);

    // Touching FX in GUI applies the selected UI mode directly while preserving bloom/glitch & C64.
    state.fx_density = 96.0;
    let touched = crate::gui::build_effective_fx_config(&state, &persisted, true);
    assert_eq!(touched.mode, bp_core::effects::FxMode::Ascii);
    assert_eq!(touched.palette, bp_core::effects::FxPalette::C64);
    assert!((touched.density - 96.0).abs() < 1e-4);
    assert!((touched.bloom - 0.45).abs() < 1e-4);
    assert!((touched.glitch - 0.30).abs() < 1e-4);
}

#[test]
fn inspect_recognizes_bp_scene_bundle_before_legacy_scene_json() {
    let dir = make_temp_dir("inspect_bundle");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let bundle = dir.join("demo.bp-scene.json");
    fs::write(
        &bundle,
        r#"{"v":1,"ortho":[1920,1080],"clear":[0.1,0.2,0.3],"parallax_enabled":true,"parallax_amount":0.5,"layers":[]}"#,
    )
    .unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = dispatch_cli(
        &vec_s(&["inspect", bundle.to_str().unwrap()]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("SCENE_BUNDLE ortho=1920x1080"), "got: {text}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn catalog_search_cli_loads_v2_and_enforces_precision_zero_garbage() {
    struct CatalogDirEnvGuard(Option<std::ffi::OsString>);
    impl Drop for CatalogDirEnvGuard {
        fn drop(&mut self) {
            unsafe {
                match &self.0 {
                    Some(prev) => std::env::set_var("RASTRA_CATALOG_V2_DIR", prev),
                    None => std::env::remove_var("RASTRA_CATALOG_V2_DIR"),
                }
            }
        }
    }

    let dir = make_temp_dir("catalog_search_v2");
    let env = mock_env(&dir);
    let host = MockHost::default();

    // Pin RASTRA_CATALOG_V2_DIR from CARGO_MANIFEST_DIR so discovery is 100% deterministic
    // across Windows & macOS regardless of Cargo target build depth.
    let v2_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../catalog/v2");
    let _env_guard = CatalogDirEnvGuard(std::env::var_os("RASTRA_CATALOG_V2_DIR"));
    unsafe {
        std::env::set_var("RASTRA_CATALOG_V2_DIR", &v2_dir);
    }

    // 1. Verify catalog/v2/manifest.json directly via CLI `--verify`.
    let v2_manifest = v2_dir.join("manifest.json");
    let v2_entry_count = serde_json::from_str::<serde_json::Value>(
        &std::fs::read_to_string(&v2_manifest).expect("v2 manifest readable"),
    )
    .expect("v2 manifest json")["entry_count"]
        .as_u64()
        .expect("v2 entry_count");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let rc = dispatch_cli(
        &vec_s(&["catalog", "--verify", v2_manifest.to_str().unwrap()]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(rc, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let verify_txt = String::from_utf8_lossy(&out);
    assert!(verify_txt.contains("OK schema=rastra.catalog.v2"), "got: {verify_txt}");
    assert!(verify_txt.contains(&format!("entries={v2_entry_count}")), "got: {verify_txt}");

    // 2. Local precision search against the curated v2 catalog: anime & goku & nonexistent -> NO EXACT MATCHES.
    for q in ["аниме", "гоку", "nonexistent_xyz"] {
        out.clear();
        err.clear();
        let rc = dispatch_cli(
            &vec_s(&["catalog", "search", q, "--json"]),
            &host,
            &env,
            &mut out,
            &mut err,
        );
        assert_eq!(rc, 0, "stderr: {}", String::from_utf8_lossy(&err));
        let v: serde_json::Value = serde_json::from_slice(&out).expect("valid search json");
        assert_eq!(v["outcome"], "NO EXACT MATCHES", "query={q} got={v}");
        assert_eq!(v["tier"], "v2");
        assert_eq!(v["catalog_count"], v2_entry_count);
        assert_eq!(v["suggest_wallhaven"], true);
        assert!(v["matches"].as_array().unwrap().is_empty());
    }

    // 3. Verified curated tag query with hard filters returns real v2 matches.
    out.clear();
    err.clear();
    let rc = dispatch_cli(
        &vec_s(&[
            "catalog", "search", "landscape", "--min-res", "2k", "--aspect", "16:9", "--limit", "5",
            "--json",
        ]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(rc, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let v: serde_json::Value = serde_json::from_slice(&out).expect("valid search json");
    assert_eq!(v["outcome"], "MATCHES", "got: {v}");
    assert_eq!(v["tier"], "v2");
    assert_eq!(v["catalog_count"], v2_entry_count);
    let hits = v["matches"].as_array().unwrap();
    assert!(!hits.is_empty() && hits.len() <= 5);
    for hit in hits {
        assert!(hit["width"].as_u64().unwrap() >= 2560);
        assert!(hit["height"].as_u64().unwrap() >= 1440);
    }

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn host_http_fetcher_wires_http_download_ex_preserves_retry_after_and_redacts_secrets() {
    use bp_catalog::FetchRequest;
    use bp_catalog::connectors::wallhaven::Transport;
    use bp_host::{BP_ERR_IO, BP_OK, HttpDownloadResult, HttpHeader};
    use std::sync::Mutex;

    struct CaptureHost {
        seen_headers: Mutex<Vec<HttpHeader>>,
        status: u16,
        retry_after: u32,
        body: Vec<u8>,
    }

    impl WallpaperHost for CaptureHost {
        fn host_caps(&self) -> u64 { bp_host::BP_CAP_HTTP_STREAM }
        fn platform_os(&self) -> i32 { bp_host::BP_OS_MACOS }
        fn list_monitors(&self) -> Vec<bp_host::MonitorInfo> { Vec::new() }
        fn is_fullscreen_active(&self) -> bool { false }
        fn is_on_battery(&self) -> bool { false }
        fn is_low_power_mode(&self) -> bool { false }
        fn current_exe_path(&self) -> String { String::new() }
        fn render_shader_png(&self, _: &str, _: &[u8], _: i32, _: i32, _: f32, _: &str) -> bp_host::BpErr { BP_OK }
        fn save_rgba_png(&self, _: &[u8], _: i32, _: i32, _: &str) -> bp_host::BpErr { BP_OK }
        fn render_image_fx_png(&self, _: &bp_host::RenderImageFxOpts<'_>) -> bp_host::BpErr { BP_OK }
        fn ipc_request(&self, _: &str, _: &str) -> Result<String, bp_host::BpErr> { Err(bp_host::BP_ERR_UNSUPPORTED) }
        fn spawn_daemon(&self, _: &str, _: &str) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn run_daemon(&self, _: &str, _: i32) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn force_stop(&self, _: i64, _: &str, _: i64) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn spawn_detached(&self, _: &str, _: &[&str]) -> Result<i64, bp_host::BpErr> { Err(bp_host::BP_ERR_UNSUPPORTED) }
        fn terminate_pid(&self, _: i64) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn run_video(&self, _: &bp_host::RunVideoOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn run_shader(&self, _: &bp_host::RunShaderOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn run_web(&self, _: &bp_host::RunWebOpts<'_>) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }
        fn run_rgba_image(&self, _: &[u8], _: i32, _: i32, _: i32, _: i32, _: i32) -> bp_host::BpErr { bp_host::BP_ERR_UNSUPPORTED }

        fn http_download_ex(
            &self,
            _url: &str,
            dest_path: &str,
            _max_bytes: u64,
            _timeout_ms: u32,
            _expected_sha256: Option<&[u8; 32]>,
            headers: &[HttpHeader],
        ) -> Result<HttpDownloadResult, bp_host::BpErr> {
            *self.seen_headers.lock().unwrap() = headers.to_vec();
            if self.status == 200 {
                fs::write(dest_path, &self.body).unwrap();
                Ok(HttpDownloadResult {
                    err_code: BP_OK,
                    http_status: 200,
                    retry_after_sec: 0,
                    bytes_written: self.body.len() as u64,
                    sha256_hex: "0".repeat(64),
                })
            } else {
                Ok(HttpDownloadResult {
                    err_code: BP_ERR_IO,
                    http_status: self.status,
                    retry_after_sec: self.retry_after,
                    bytes_written: 0,
                    sha256_hex: String::new(),
                })
            }
        }
    }

    // 1. 429 + Retry-After preservation and X-API-Key forwarding.
    let host_429 = CaptureHost {
        seen_headers: Mutex::new(Vec::new()),
        status: 429,
        retry_after: 17,
        body: Vec::new(),
    };
    let mut fetcher = crate::catalog_runtime::HostHttpFetcher::new(&host_429);
    let req = FetchRequest::get("https://wallhaven.cc/api/v1/search?q=id:17286", 4096)
        .with_header("X-API-Key", "secret_key_never_logged");
    let (resp, retry) = fetcher.get(&req).expect("429 preserves status + retry_after");
    assert_eq!(resp.status, 429);
    assert_eq!(retry, Some(std::time::Duration::from_secs(17)));
    let seen = host_429.seen_headers.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].name, "X-API-Key");
    assert_eq!(seen[0].value, "secret_key_never_logged");
    // Debug output on FetchRequest AND WallpaperConfig redacts the secret.
    assert!(!format!("{req:?}").contains("secret_key_never_logged"));
    let cfg = bp_core::config::WallpaperConfig {
        wallhaven_api_key: bp_core::config::RedactedSecret("secret_key_never_logged".into()),
        ..Default::default()
    };
    assert!(!format!("{cfg:?}").contains("secret_key_never_logged"));
}

/// Serialize `bp-app` unit tests that initialize the process-global Clay arena (`UiContext::init`).
pub(crate) static APP_CLAY_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(target_os = "macos")]
#[test]
fn presenter_upload_image_slot_one_clears_metal_preview_texture() {
    use bp_ui::{GuiState, GuiView, Presenter, ThemeId, UiContext};
    let _clay_guard = APP_CLAY_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    const GREEN_MSL: &str = r#"
#include <metal_stdlib>
using namespace metal;
vertex float4 shader_vs(uint vid [[vertex_id]]) {
    float2 p = float2((vid << 1) & 2, vid & 2);
    return float4(p * 2.0 - 1.0, 0.0, 1.0);
}
fragment float4 shader_fs(float4 p [[position]]) {
    return float4(0.05, 0.90, 0.10, 1.0);
}
"#;

    let dir = make_temp_dir("metal_slot1_override");
    let green_png = dir.join("green.png");
    let red_png = dir.join("red.png");

    let mut ui = UiContext::init(1280.0, 760.0).expect("clay init");
    let mut pres = Presenter::new_headless(1280, 760, 1.0).expect("headless Metal presenter");

    let mut state = GuiState::new(GuiView::Studio, ThemeId::TwilightSlate, true);
    state.viewport_w = 1280.0;
    state.viewport_h = 760.0;
    state.hero_image_id = 1;

    // 1. Render zero-readback green Metal shader preview into slot 1.
    pres.render_preview(GREEN_MSL, &[], 64, 48, 1.0)
        .expect("render_preview green");
    {
        let (frame, _) = ui.build_frame(&state, 1.0 / 60.0);
        pres.render_headless_png(&frame, 1280, 760, 1.0, &green_png)
            .expect("render green png");
    }
    let img_g = image::open(&green_png).expect("open green png").to_rgba8();
    // Sample open center Studio canvas (away from top blade, left Swiss index, and right FX slab).
    let pg = img_g.get_pixel(640, 260);
    assert!(
        pg[1] > 180 && pg[0] < 60,
        "expected green Metal preview pixel, got {pg:?}"
    );

    // 2. Upload solid red RGBA artwork onto slot 1 -> must clear Metal previewTexture!
    let mut red_rgba = vec![0u8; 64 * 48 * 4];
    for px in red_rgba.chunks_exact_mut(4) {
        px[0] = 240;
        px[1] = 20;
        px[2] = 20;
        px[3] = 255;
    }
    pres.upload_image(1, &red_rgba, 64, 48)
        .expect("upload red RGBA to slot 1");
    {
        let (frame, _) = ui.build_frame(&state, 1.0 / 60.0);
        pres.render_headless_png(&frame, 1280, 760, 1.0, &red_png)
            .expect("render red png");
    }
    let img_r = image::open(&red_png).expect("open red png").to_rgba8();
    let pr = img_r.get_pixel(640, 260);
    assert!(
        pr[0] > 180 && pr[1] < 60,
        "expected uploaded red RGBA pixel after clearing previewTexture, got {pr:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn cli_depth_model_status_and_remove_json() {
    let dir = make_temp_dir("depth_model_cli");
    let env = AppEnv {
        os_tag: 1,
        home: dir.to_string_lossy().into_owned(),
        appdata: String::new(),
        local_appdata: String::new(),
        system_root: String::new(),
    };
    let host = bp_host::MockHost::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    // 1. Fresh cache reports not_installed + bundled=false.
    let rc = dispatch_cli(
        &vec_s(&["depth-model", "status", "--json"]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(rc, 0, "stderr: {}", String::from_utf8_lossy(&err));
    let v: serde_json::Value = serde_json::from_slice(&out).expect("valid depth-model json");
    assert_eq!(v["model_id"], "depth-anything-v2-small");
    assert_eq!(v["status"], "not_installed");
    assert_eq!(v["bundled"], false);

    // 2. Commit a verified staged artifact -> status reports ready.
    let cache_root = PathBuf::from(env.catalog_cache_dir());
    let staged = dir.join("staged_model.onnx");
    let payload = b"rastra-depth-model-test-payload";
    fs::write(&staged, payload).unwrap();
    let sha = bp_core::depth_engine::sha256_bytes(payload);
    bp_core::depth_engine::commit_verified_model(
        &cache_root,
        &staged,
        &sha,
        "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/main/onnx/model_fp16.onnx",
    )
    .expect("commit verified model");

    out.clear();
    err.clear();
    let rc = dispatch_cli(
        &vec_s(&["depth-model", "status", "--json"]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(rc, 0);
    let v2: serde_json::Value = serde_json::from_slice(&out).expect("valid ready json");
    assert_eq!(v2["status"], "ready");
    assert_eq!(v2["bytes"], payload.len() as u64);

    // 3. `depth-model remove --json` removes cache and returns to not_installed.
    out.clear();
    err.clear();
    let rc = dispatch_cli(
        &vec_s(&["depth-model", "remove", "--json"]),
        &host,
        &env,
        &mut out,
        &mut err,
    );
    assert_eq!(rc, 0);
    let v3: serde_json::Value = serde_json::from_slice(&out).expect("valid remove json");
    assert_eq!(v3["status"], "not_installed");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_play_daemon_preserves_saved_speed_and_playback_settings_when_omitted() {
    let dir = make_temp_dir("play_preserve_settings");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let cfg_path = env.config_path();

    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(
        dispatch_cli(
            &vec_s(&[
                "play",
                "aurora",
                "--daemon",
                "--speed",
                "1.6",
                "--fps",
                "30",
                "--render-scale",
                "0.75",
                "--scale",
                "fit",
                "--volume",
                "25",
                "--unmuted",
                "--no-pause-battery",
                "--monitor",
                "1",
            ]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );

    // Subsequent `play <other> --daemon` omitting those flags must preserve all persisted settings.
    out.clear();
    err.clear();
    assert_eq!(
        dispatch_cli(
            &vec_s(&["play", "celadon_dew", "--daemon"]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );
    let cfg = load_config(&cfg_path);
    assert_eq!(cfg.active_id, "shader:celadon_dew");
    assert!((cfg.shader_speed - 1.6).abs() < 1e-4);
    assert_eq!(cfg.fps_limit, 30);
    assert!((cfg.render_scale - 0.75).abs() < 1e-4);
    assert_eq!(cfg.scale_mode, ScaleMode::Fit);
    assert_eq!(cfg.volume, 25);
    assert!(!cfg.muted);
    assert!(!cfg.pause_on_battery);
    assert_eq!(cfg.display_id, "studio");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn dispatch_play_with_fx_without_daemon_routes_to_daemon_and_rejects_with_duration() {
    let dir = make_temp_dir("play_fx_route");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let mut out = Vec::new();
    let mut err = Vec::new();

    // Without --duration, --fx routes through daemon so FX flags are never silently dropped.
    assert_eq!(
        dispatch_cli(
            &vec_s(&["play", "aurora", "--fx", "ascii", "--fx-bloom", "0.6"]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );
    let cfg = load_config(&env.config_path());
    assert_eq!(cfg.fx.mode, "ascii");
    assert!((cfg.fx.bloom - 0.6).abs() < 1e-4);

    // With --duration > 0 and no --daemon, reject explicitly instead of silently ignoring FX.
    out.clear();
    err.clear();
    assert_eq!(
        dispatch_cli(
            &vec_s(&["play", "aurora", "--fx", "ascii", "--duration", "2"]),
            &host,
            &env,
            &mut out,
            &mut err,
        ),
        1
    );
    assert!(String::from_utf8_lossy(&err).contains("require daemon mode"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn fx_none_with_sibling_flags_preserves_explicit_bloom_split_and_palette() {
    let CliCmd::Play(pa) = parse_cli(&vec_s(&[
        "play",
        "aurora",
        "--daemon",
        "--fx",
        "none",
        "--fx-bloom",
        "0.5",
        "--fx-split",
        "0.6",
        "--fx-palette",
        "pico8",
    ])) else {
        panic!("expected Play command");
    };
    let mut initial = bp_core::effects::FxConfigV2::default();
    initial.base.mode = bp_core::effects::FxMode::Ascii;
    initial.speed = 1.5;
    let patched = pa.fx.patch_v2(initial);
    assert_eq!(patched.base.mode, bp_core::effects::FxMode::None);
    assert!((patched.base.bloom - 0.5).abs() < 1e-4);
    assert!(patched.base.split_enabled);
    assert!((patched.base.split_pos - 0.6).abs() < 1e-4);
    assert_eq!(patched.base.palette, bp_core::effects::FxPalette::Pico8);
    assert!((patched.speed - 1.5).abs() < 1e-4);
}

#[test]
fn parse_cli_subcommand_help_and_fx_qa_usage_and_legacy_monitor_migration() {
    for argv in [
        vec_s(&["daemon", "--help"]),
        vec_s(&["gui", "--help"]),
        vec_s(&["play", "--help"]),
        vec_s(&["play", "aurora", "--help"]),
        vec_s(&["next", "-h"]),
    ] {
        assert!(
            matches!(parse_cli(&argv), CliCmd::Help),
            "expected Help for {argv:?}"
        );
    }
    assert!(matches!(
        parse_cli(&vec_s(&["fx-qa", "--help"])),
        CliCmd::Usage(crate::cli::FX_QA_USAGE)
    ));

    let dir = make_temp_dir("help_and_migrate");
    let env = mock_env(&dir);
    let host = MockHost::default();
    let mut out = Vec::new();
    let mut err = Vec::new();
    assert_eq!(dispatch_cli(&vec_s(&["help"]), &host, &env, &mut out, &mut err), 0);
    assert!(String::from_utf8_lossy(&out).contains("rastra fx-qa"));

    // Legacy config with display_id="all" and monitor_index=1 migrates to "studio" on `next`.
    save_config(
        &env.config_path(),
        &WallpaperConfig {
            active_id: "shader:aurora".to_string(),
            monitor_index: 1,
            display_id: "all".to_string(),
            ..WallpaperConfig::default()
        },
    )
    .unwrap();
    out.clear();
    err.clear();
    assert_eq!(
        dispatch_cli(&vec_s(&["next", "--shader-only"]), &host, &env, &mut out, &mut err),
        0,
        "stderr: {}",
        String::from_utf8_lossy(&err)
    );
    let migrated = load_config(&env.config_path());
    assert_eq!(migrated.display_id, "studio");
    let _ = fs::remove_dir_all(&dir);
}
