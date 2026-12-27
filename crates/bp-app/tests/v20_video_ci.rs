use std::{fs, path::Path, process::Command};

fn rastra() -> Command {
    Command::new(env!("CARGO_BIN_EXE_rastra"))
}

#[test]
fn import_and_public_submission_are_separate() {
    let home = std::env::temp_dir().join(format!("rastra-private-user-{}", std::process::id()));
    fs::create_dir(&home).unwrap();
    let video = home.join("private-user-laptop.webm");
    let mut bytes = vec![0; 131073];
    bytes[..4].copy_from_slice(&[0x1a, 0x45, 0xdf, 0xa3]);
    fs::write(&video, &bytes).unwrap();
    let run = |cmd: &str, args: &[&str]| {
        rastra()
            .env("HOME", &home)
            .env("APPDATA", &home)
            .env("USER", "private-user")
            .env("HOSTNAME", "private-laptop")
            .current_dir(&home)
            .arg(cmd)
            .arg(&video)
            .args(args)
            .arg("--json")
            .output()
            .unwrap()
    };
    for _ in 0..2 {
        let out = run("import-video", &["--title", "Private"]);
        assert!(out.status.success(), "{out:?}");
        let result: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(result["count"], 1);
        assert_eq!(
            result["video"]["sha256"],
            bp_catalog::sha256::sha256_hex(&bytes)
        );
    }
    let submit = |args: &[&str]| run("submit-video", args);
    let valid = [
        "--title",
        "Café & Sun",
        "--author",
        "Studio One",
        "--tags",
        "sun,film",
        "--license",
        "cc-by-4.0",
    ];
    let result = submit(&valid);
    assert!(result.status.success(), "{result:?}");
    let public = fs::read_to_string(home.join("submission.json")).unwrap();
    let response: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    let url = response["issue_url"].as_str().unwrap();
    assert!(url.starts_with(
        "https://github.com/azixxxxx/rastra/issues/new?template=video-submission.yml&"
    ));
    assert!(url.contains("&video-title=Caf%C3%A9%20%26%20Sun&"));
    assert_eq!(
        response["submission"],
        serde_json::from_str::<serde_json::Value>(&public).unwrap()
    );
    for secret in [
        home.to_str().unwrap(),
        video.to_str().unwrap(),
        "private-user",
        "private-laptop",
        "private-user-laptop.webm",
    ] {
        assert!(!public.contains(secret));
        assert!(!url.contains(secret));
    }
    // CC-BY-4.0 is allowed, but requires explicit --author attribution.
    let missing_author = submit(&["--license", "cc-by-4.0", "--title", "Sun"]);
    assert!(!missing_author.status.success());
    assert!(
        String::from_utf8_lossy(&missing_author.stderr)
            .to_ascii_lowercase()
            .contains("author"),
        "expected missing author error, got: {}",
        String::from_utf8_lossy(&missing_author.stderr)
    );
    // Disallowed or empty licenses are rejected even with valid --author.
    for bad in ["cc-by-nc-sa", "cc-by-sa", "", "proprietary"] {
        assert!(
            !submit(&["--license", bad, "--title", "Sun", "--author", "Studio One"])
                .status
                .success()
        );
    }
    for bad in [
        "private-user",
        "private-laptop",
        "a@example.org",
        video.to_str().unwrap(),
    ] {
        assert!(
            !submit(&["--license", "cc0-1.0", "--title", bad])
                .status
                .success()
        );
    }
    for data in [&bytes[..1023], &[0; 1024]] {
        fs::write(&video, data).unwrap();
        assert!(!submit(&valid).status.success());
    }
    assert_eq!(
        fs::read_to_string(home.join("submission.json")).unwrap(),
        public
    );
    fs::remove_dir_all(&home).unwrap();
}

#[test]
fn invalid_options_exit_before_io() {
    for argv in [
        &["submit-video", "--title", "--json"][..],
        &["import-video", "test.mov", "--title", "--json"],
        &["shader-qa", "--render-dir", "--json"],
        &["gui", "--selftest-resize", "--frames", "3"],
        &["gui", "--headless-render", "--frames", "2"],
        &["play", "aurora", "--scale", "other"],
        &["set", "--fx", "unsupported"],
        &["set", "--fx-palette", "unsupported"],
        &["update-params", "--fx-density", "NaN"],
        &["smoke-render", "aurora", "unused.png", "--time", "inf"],
        &["play", "aurora", "--duration", "-1", "--bad"],
        &["daemon", "--duration", "abc", "--bad"],
        &["shaders", "--bad"],
    ] {
        let out = rastra().args(argv).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "{argv:?} {out:?}");
    }
}

#[cfg(unix)]
#[test]
fn invalid_utf8_is_a_usage_error() {
    use std::os::unix::ffi::OsStrExt;
    let result = rastra()
        .arg(std::ffi::OsStr::from_bytes(b"bad\xff"))
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
}

#[test]
fn shader_qa_checks_both_backends() {
    let output = rastra().args(["shader-qa", "--json"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let data: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["passed"], 95);
    assert_eq!(data["total"], 95);
    assert_eq!(data["status"], "PASS");
    assert_eq!(data["msl"], true);
    assert_eq!(data["hlsl"], true);
}

fn check_native_source_limits(check_cols: bool) {
    let mut dirs = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("../../host/native")];
    let mut errors = Vec::new();
    let mut count = 0;
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            if entry.file_type().unwrap().is_dir() {
                dirs.push(path);
                continue;
            }
            if !matches!(path.extension().and_then(|s| s.to_str()), Some("m" | "c")) {
                continue;
            }
            count += 1;
            let source = fs::read_to_string(&path).unwrap();
            let lines = source.lines().count();
            if lines > 350 {
                errors.push(format!("{}: {lines} lines", path.display()));
            }
            if check_cols {
                for (i, line) in source.lines().enumerate() {
                    let n = line.chars().count();
                    if n > 160 {
                        errors.push(format!("{}:{}: {n} chars", path.display(), i + 1));
                    }
                }
            }
        }
    }
    assert!(
        count > 0 && errors.is_empty(),
        "G-LOC checked {count} files\n{}",
        errors.join("\n")
    );
}

#[test]
fn native_source_limits() {
    check_native_source_limits(false);
}

#[test]
fn native_source_line_width_limit() {
    check_native_source_limits(true);
}

fn parse_semver_triple(version: &str) -> (u64, u64, u64) {
    let core = version
        .split(['-', '+'])
        .next()
        .expect("semver core component");
    let parts: Vec<&str> = core.split('.').collect();
    assert_eq!(parts.len(), 3, "invalid semver version '{version}'");
    let major = parts[0]
        .parse::<u64>()
        .unwrap_or_else(|e| panic!("invalid major in '{version}': {e}"));
    let minor = parts[1]
        .parse::<u64>()
        .unwrap_or_else(|e| panic!("invalid minor in '{version}': {e}"));
    let patch = parts[2]
        .parse::<u64>()
        .unwrap_or_else(|e| panic!("invalid patch in '{version}': {e}"));
    (major, minor, patch)
}

fn assert_hex64(value: &str, label: &str) {
    assert_eq!(
        value.len(),
        64,
        "{label} must be 64 hex chars, got len {}: '{value}'",
        value.len()
    );
    assert!(
        value.bytes().all(|b| b.is_ascii_hexdigit()),
        "{label} contains non-hex characters: '{value}'"
    );
}

#[test]
fn packaging_manifests_are_self_consistent_and_current() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    // Release manifest helper script must be present.
    assert!(
        repo_root.join("scripts/update-manifests.py").is_file(),
        "missing scripts/update-manifests.py"
    );

    // 1. Homebrew Cask
    let hb = fs::read_to_string(repo_root.join("packaging/homebrew/rastra.rb")).unwrap();
    let hb_ver = hb
        .lines()
        .find_map(|l| l.trim().strip_prefix("version \"")?.strip_suffix('"'))
        .expect("homebrew cask missing version");
    let hb_sha = hb
        .lines()
        .find_map(|l| l.trim().strip_prefix("sha256 \"")?.strip_suffix('"'))
        .expect("homebrew cask missing sha256");
    assert_hex64(hb_sha, "homebrew sha256");
    assert!(
        hb.contains(
            "url \"https://github.com/azixxxxx/rastra/releases/download/v#{version}/Rastra-#{version}-macos-arm64.dmg\""
        ),
        "homebrew cask URL does not match release DMG naming"
    );

    // 2. Scoop manifest (must parse as strict JSON)
    let scoop_raw = fs::read_to_string(repo_root.join("packaging/scoop/rastra.json")).unwrap();
    let scoop: serde_json::Value =
        serde_json::from_str(&scoop_raw).expect("packaging/scoop/rastra.json must be valid JSON");
    let scoop_ver = scoop["version"]
        .as_str()
        .expect("scoop manifest missing version string");
    let scoop_url = scoop["architecture"]["64bit"]["url"]
        .as_str()
        .expect("scoop manifest missing 64bit url");
    let scoop_hash = scoop["architecture"]["64bit"]["hash"]
        .as_str()
        .expect("scoop manifest missing 64bit hash");
    assert_hex64(scoop_hash, "scoop hash");

    // 3. WinGet manifests (version, installer, locale)
    let wg_ver_raw =
        fs::read_to_string(repo_root.join("packaging/winget/azixxxxx.Rastra.yaml")).unwrap();
    let wg_inst_raw =
        fs::read_to_string(repo_root.join("packaging/winget/azixxxxx.Rastra.installer.yaml"))
            .unwrap();
    let wg_loc_raw =
        fs::read_to_string(repo_root.join("packaging/winget/azixxxxx.Rastra.locale.en-US.yaml"))
            .unwrap();
    let yaml_field = |raw: &str, key: &str| -> String {
        raw.lines()
            .find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim().to_string()))
            .unwrap_or_else(|| panic!("missing YAML field '{key}'"))
    };
    let wg_v1 = yaml_field(&wg_ver_raw, "PackageVersion:");
    let wg_v2 = yaml_field(&wg_inst_raw, "PackageVersion:");
    let wg_v3 = yaml_field(&wg_loc_raw, "PackageVersion:");
    let wg_url = yaml_field(&wg_inst_raw, "InstallerUrl:");
    let wg_sha = yaml_field(&wg_inst_raw, "InstallerSha256:");
    let wg_notes = yaml_field(&wg_loc_raw, "ReleaseNotesUrl:");
    assert_hex64(&wg_sha, "winget InstallerSha256");

    // Self-consistency across all 5 manifest files.
    assert_eq!(hb_ver, scoop_ver, "Homebrew and Scoop versions must match");
    assert_eq!(hb_ver, wg_v1, "Homebrew and WinGet version manifest must match");
    assert_eq!(hb_ver, wg_v2, "Homebrew and WinGet installer manifest must match");
    assert_eq!(hb_ver, wg_v3, "Homebrew and WinGet locale manifest must match");

    // Semver validity, >= 2.2.0 floor, and never behind workspace Cargo.toml version.
    let manifest_triple = parse_semver_triple(hb_ver);
    let workspace_triple = parse_semver_triple(env!("CARGO_PKG_VERSION"));
    assert!(
        manifest_triple >= (2, 2, 0),
        "packaging manifest version {hb_ver} must be >= 2.2.0"
    );
    assert!(
        manifest_triple >= workspace_triple,
        "packaging manifest version {hb_ver} fell behind workspace {}",
        env!("CARGO_PKG_VERSION")
    );

    // Asset URLs and release notes URL must match the exact manifest version.
    let expected_win_url = format!(
        "https://github.com/azixxxxx/rastra/releases/download/v{hb_ver}/rastra-{hb_ver}-windows-x64.zip"
    );
    assert_eq!(scoop_url, expected_win_url, "Scoop URL mismatch");
    assert_eq!(wg_url, expected_win_url, "WinGet InstallerUrl mismatch");
    assert_eq!(
        wg_notes,
        format!("https://github.com/azixxxxx/rastra/releases/tag/v{hb_ver}"),
        "WinGet ReleaseNotesUrl mismatch"
    );
}
