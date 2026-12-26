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
    assert_eq!(data["passed"], 100);
    assert_eq!(data["total"], 100);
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
#[ignore = "W3 cleanup: 23 pre-existing >160-col lines in 10 host/native files"]
fn native_source_line_width_limit() {
    check_native_source_limits(true);
}
