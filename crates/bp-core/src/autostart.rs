//! Cross-platform user autostart: macOS LaunchAgent plist generation/management and
//! Windows `HKCU\...\Run` command building and `reg.exe` output parsing.

use std::fmt;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::binary::ascii_lower;

/// LaunchAgent bundle label and filename for macOS user autostart.
pub const MACOS_LAUNCH_AGENT_LABEL: &str = "io.rastra.daemon";
pub const MACOS_LAUNCH_AGENT_FILENAME: &str = "io.rastra.daemon.plist";

/// Windows HKCU Run registry key and value name for user autostart.
pub const WINDOWS_RUN_REG_KEY: &str = "HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run";
pub const WINDOWS_RUN_VALUE_NAME: &str = "Rastra";

/// Maximum accepted executable path length in bytes.
pub const AUTOSTART_MAX_EXE_BYTES: usize = 4096;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Typed error for autostart generation and management.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutostartError {
    pub code: String,
    pub msg: String,
}

impl AutostartError {
    pub fn new(code: impl Into<String>, msg: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            msg: msg.into(),
        }
    }
}

impl fmt::Display for AutostartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.msg)
    }
}

impl std::error::Error for AutostartError {}

fn autostart_err(code: &str, msg: impl Into<String>) -> AutostartError {
    AutostartError::new(code, msg)
}

/// Result of querying or mutating OS autostart configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutostartStatus {
    pub enabled: bool,
    pub target: String,
    pub detail: String,
}

fn path_has_dotdot_segment(p: &str) -> bool {
    let bytes = p.as_bytes();
    let n = bytes.len();
    let mut seg_start: usize = 0;
    let mut i: usize = 0;
    while i <= n {
        let is_sep = i == n || bytes[i] == b'/' || bytes[i] == b'\\';
        if is_sep {
            if i - seg_start == 2 && bytes[seg_start] == b'.' && bytes[seg_start + 1] == b'.' {
                return true;
            }
            seg_start = i + 1;
        }
        i += 1;
    }
    false
}

fn is_ascii_alpha(ch: u8) -> bool {
    ch.is_ascii_alphabetic()
}

fn is_win_abs_path(p: &str) -> bool {
    let b = p.as_bytes();
    b.len() >= 3 && is_ascii_alpha(b[0]) && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

/// Validate that a POSIX home directory path is absolute, bounded, and free of control bytes or `..`.
pub fn macos_validate_home_dir(home: &str) -> bool {
    if home.is_empty() || home.len() > AUTOSTART_MAX_EXE_BYTES || !home.starts_with('/') {
        return false;
    }
    if path_has_dotdot_segment(home) {
        return false;
    }
    home.as_bytes()
        .iter()
        .all(|&ch| ch >= 0x20 && ch != 0x7F)
}

/// Validate that an executable path is absolute (POSIX `/...` or Windows `X:\...`), bounded,
/// free of control bytes (`< 0x20` / `0x7F`) and `..` segments, and quote-free on Windows.
pub fn autostart_validate_exe_path(exe_path: &str) -> bool {
    if exe_path.is_empty() || exe_path.len() > AUTOSTART_MAX_EXE_BYTES {
        return false;
    }
    let is_posix = exe_path.starts_with('/');
    let is_win = is_win_abs_path(exe_path);
    if !is_posix && !is_win {
        return false;
    }
    if path_has_dotdot_segment(exe_path) {
        return false;
    }
    for &ch in exe_path.as_bytes() {
        if ch < 0x20 || ch == 0x7F {
            return false;
        }
        if is_win && ch == b'"' {
            return false;
        }
    }
    true
}

/// Strict XML 1.0 escaping for text and attribute payloads (`&`, `<`, `>`, `"`, `'`).
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

fn posix_parent(path: &str) -> String {
    match path.rfind('/') {
        None => String::new(),
        Some(0) => "/".to_string(),
        Some(i) => path[..i].to_string(),
    }
}

/// Return the macOS per-user LaunchAgent plist path under `home`.
pub fn macos_launch_agent_path(home: &str) -> String {
    let trimmed = home.trim_end_matches('/');
    if trimmed.is_empty() {
        format!("/Library/LaunchAgents/{MACOS_LAUNCH_AGENT_FILENAME}")
    } else {
        format!("{trimmed}/Library/LaunchAgents/{MACOS_LAUNCH_AGENT_FILENAME}")
    }
}

/// Generate a valid macOS LaunchAgent `.plist` for `rastra daemon --foreground`.
pub fn generate_macos_launch_agent_plist(exe_path: &str) -> Result<String, AutostartError> {
    if !exe_path.starts_with('/') || !autostart_validate_exe_path(exe_path) {
        return Err(autostart_err(
            "BP_ERR_INVALID_ARG",
            "invalid executable path for LaunchAgent",
        ));
    }
    let escaped_exe = xml_escape(exe_path);
    Ok(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
<plist version=\"1.0\">\n\
<dict>\n\
  <key>Label</key>\n\
  <string>{MACOS_LAUNCH_AGENT_LABEL}</string>\n\
  <key>ProgramArguments</key>\n\
  <array>\n\
    <string>{escaped_exe}</string>\n\
    <string>daemon</string>\n\
    <string>--foreground</string>\n\
  </array>\n\
  <key>RunAtLoad</key>\n\
  <true/>\n\
  <key>KeepAlive</key>\n\
  <dict>\n\
    <key>SuccessfulExit</key>\n\
    <false/>\n\
  </dict>\n\
  <key>ThrottleInterval</key>\n\
  <integer>10</integer>\n\
</dict>\n\
</plist>\n"
    ))
}

#[cfg(unix)]
fn open_temp_0644(path: &str) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o644)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o644))?;
    Ok(file)
}

#[cfg(not(unix))]
fn open_temp_0644(path: &str) -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

fn cleanup_temp(tmp: &str) -> Option<std::io::Error> {
    std::fs::remove_file(tmp).err()
}

fn combine_io_error(original: std::io::Error, cleanup: Option<std::io::Error>) -> std::io::Error {
    match cleanup {
        Some(ce) => std::io::Error::new(
            original.kind(),
            format!("{original}; temp cleanup failed: {ce}"),
        ),
        None => original,
    }
}

fn atomic_write_0644(path: &str, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut attempt = 0u32;
    let (tmp, mut file) = loop {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let candidate = format!("{path}.tmp.{}.{seq}", std::process::id());
        match open_temp_0644(&candidate) {
            Ok(f) => break (candidate, f),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && attempt < 16 => {
                attempt += 1;
            }
            Err(e) => return Err(e),
        }
    };
    if let Err(e) = file.write_all(data) {
        drop(file);
        let cleanup = cleanup_temp(&tmp);
        return Err(combine_io_error(e, cleanup));
    }
    if let Err(e) = file.sync_all() {
        drop(file);
        let cleanup = cleanup_temp(&tmp);
        return Err(combine_io_error(e, cleanup));
    }
    drop(file);
    if let Err(e) = std::fs::rename(&tmp, path) {
        let cleanup = cleanup_temp(&tmp);
        return Err(combine_io_error(e, cleanup));
    }
    Ok(())
}

/// Write the macOS LaunchAgent plist atomically (`0644`, symlink-safe) to `plist_path`.
pub fn macos_autostart_enable_at(
    plist_path: &str,
    exe_path: &str,
) -> Result<AutostartStatus, AutostartError> {
    if plist_path.is_empty() || !plist_path.starts_with('/') || path_has_dotdot_segment(plist_path)
    {
        return Err(autostart_err(
            "BP_ERR_INVALID_ARG",
            "invalid LaunchAgent plist path",
        ));
    }
    let plist = generate_macos_launch_agent_plist(exe_path)?;
    let parent = posix_parent(plist_path);
    if !parent.is_empty() {
        std::fs::create_dir_all(&parent).map_err(|e| {
            autostart_err(
                "BP_ERR_IO",
                format!("failed to create LaunchAgents directory {parent}: {e}"),
            )
        })?;
    }
    atomic_write_0644(plist_path, plist.as_bytes()).map_err(|e| {
        autostart_err(
            "BP_ERR_IO",
            format!("failed to write LaunchAgent plist {plist_path}: {e}"),
        )
    })?;
    Ok(AutostartStatus {
        enabled: true,
        target: plist_path.to_string(),
        detail: format!("macOS LaunchAgent installed ({MACOS_LAUNCH_AGENT_LABEL})"),
    })
}

/// Remove the macOS LaunchAgent plist at `plist_path` (idempotent when already absent).
pub fn macos_autostart_disable_at(
    plist_path: &str,
) -> Result<AutostartStatus, AutostartError> {
    if plist_path.is_empty() {
        return Err(autostart_err(
            "BP_ERR_INVALID_ARG",
            "empty LaunchAgent plist path",
        ));
    }
    match std::fs::symlink_metadata(plist_path) {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Ok(AutostartStatus {
                enabled: false,
                target: plist_path.to_string(),
                detail: "macOS LaunchAgent already disabled".to_string(),
            });
        }
        Err(e) => {
            return Err(autostart_err(
                "BP_ERR_IO",
                format!("failed to inspect LaunchAgent plist {plist_path}: {e}"),
            ));
        }
    }
    std::fs::remove_file(plist_path).map_err(|e| {
        autostart_err(
            "BP_ERR_IO",
            format!("failed to remove LaunchAgent plist {plist_path}: {e}"),
        )
    })?;
    Ok(AutostartStatus {
        enabled: false,
        target: plist_path.to_string(),
        detail: format!("macOS LaunchAgent removed ({MACOS_LAUNCH_AGENT_LABEL})"),
    })
}

/// Inspect whether the macOS LaunchAgent plist at `plist_path` is installed and valid.
pub fn macos_autostart_status_at(plist_path: &str) -> AutostartStatus {
    if plist_path.is_empty() || std::fs::metadata(plist_path).is_err() {
        return AutostartStatus {
            enabled: false,
            target: plist_path.to_string(),
            detail: "disabled (LaunchAgent plist not found)".to_string(),
        };
    }
    let meta = match std::fs::metadata(plist_path) {
        Ok(m) => m,
        Err(_) => {
            return AutostartStatus {
                enabled: false,
                target: plist_path.to_string(),
                detail: "disabled (LaunchAgent plist unreadable)".to_string(),
            };
        }
    };
    if !meta.is_file() {
        return AutostartStatus {
            enabled: false,
            target: plist_path.to_string(),
            detail: "disabled (LaunchAgent target is not a regular file)".to_string(),
        };
    }
    let bytes = match std::fs::read(plist_path) {
        Ok(b) => b,
        Err(_) => {
            return AutostartStatus {
                enabled: false,
                target: plist_path.to_string(),
                detail: "disabled (LaunchAgent plist unreadable or non-UTF-8)".to_string(),
            };
        }
    };
    let content = match String::from_utf8(bytes) {
        Ok(c) => c,
        Err(_) => {
            return AutostartStatus {
                enabled: false,
                target: plist_path.to_string(),
                detail: "disabled (LaunchAgent plist unreadable or non-UTF-8)".to_string(),
            };
        }
    };
    let label_marker = format!("<string>{MACOS_LAUNCH_AGENT_LABEL}</string>");
    let valid = content.contains(&label_marker)
        && content.contains("<key>ProgramArguments</key>")
        && content.contains("<string>daemon</string>")
        && content.contains("<string>--foreground</string>");
    if valid {
        return AutostartStatus {
            enabled: true,
            target: plist_path.to_string(),
            detail: format!("enabled ({MACOS_LAUNCH_AGENT_LABEL})"),
        };
    }
    AutostartStatus {
        enabled: false,
        target: plist_path.to_string(),
        detail: format!("invalid LaunchAgent plist at {plist_path}"),
    }
}

/// Quote one argument using Windows `CommandLineToArgvW` / MSVCRT escaping rules.
pub fn win_quote_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 8);
    out.push('"');
    let mut backslashes: usize = 0;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            for _ in 0..(backslashes * 2 + 1) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            out.push(ch);
        }
    }
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Build the `REG_SZ` data value stored in `HKCU\...\Run` under `"Rastra"`.
pub fn win_build_run_value(exe_path: &str) -> Result<String, AutostartError> {
    if !is_win_abs_path(exe_path) || !autostart_validate_exe_path(exe_path) {
        return Err(autostart_err(
            "BP_ERR_INVALID_ARG",
            "invalid executable path for Windows Run key",
        ));
    }
    Ok(format!("{} daemon", win_quote_arg(exe_path)))
}

/// Build argv for `reg.exe add` to enable Windows per-user autostart.
pub fn win_reg_add_args(exe_path: &str) -> Result<Vec<String>, AutostartError> {
    let data = win_build_run_value(exe_path)?;
    Ok(vec![
        "add".to_string(),
        WINDOWS_RUN_REG_KEY.to_string(),
        "/v".to_string(),
        WINDOWS_RUN_VALUE_NAME.to_string(),
        "/t".to_string(),
        "REG_SZ".to_string(),
        "/d".to_string(),
        data,
        "/f".to_string(),
    ])
}

/// Build argv for `reg.exe delete` to disable Windows per-user autostart.
pub fn win_reg_delete_args() -> Vec<String> {
    vec![
        "delete".to_string(),
        WINDOWS_RUN_REG_KEY.to_string(),
        "/v".to_string(),
        WINDOWS_RUN_VALUE_NAME.to_string(),
        "/f".to_string(),
    ]
}

/// Build argv for `reg.exe query` to check Windows per-user autostart value.
pub fn win_reg_query_args() -> Vec<String> {
    vec![
        "query".to_string(),
        WINDOWS_RUN_REG_KEY.to_string(),
        "/v".to_string(),
        WINDOWS_RUN_VALUE_NAME.to_string(),
    ]
}

/// Build argv for `reg.exe query` on the parent `Run` key (distinguishes absent value from Access Denied).
pub fn win_reg_query_run_key_args() -> Vec<String> {
    vec!["query".to_string(), WINDOWS_RUN_REG_KEY.to_string()]
}

/// Resolve absolute `%SystemRoot%\System32\reg.exe` path, rejecting relative/malformed values.
pub fn win_resolve_reg_exe(system_root: &str) -> Option<String> {
    let root = system_root.trim();
    if !is_win_abs_path(root) || path_has_dotdot_segment(root) {
        return None;
    }
    for &ch in root.as_bytes() {
        if ch < 0x20 || ch == 0x7F || ch == b'"' {
            return None;
        }
    }
    let clean = root
        .strip_suffix('\\')
        .or_else(|| root.strip_suffix('/'))
        .unwrap_or(root);
    Some(format!("{clean}\\System32\\reg.exe"))
}

fn win_arg_needs_quotes(arg: &str) -> bool {
    if arg.is_empty() {
        return true;
    }
    arg.bytes()
        .any(|ch| matches!(ch, b' ' | b'\t' | b'"' | b'&' | b'|' | b'<' | b'>' | b'^'))
}

/// Format a displayable/loggable `reg.exe ...` command line with safe Windows quoting.
pub fn win_format_reg_command(args: &[String]) -> String {
    let mut out = String::with_capacity(128);
    out.push_str("reg.exe");
    for a in args {
        out.push(' ');
        if win_arg_needs_quotes(a) {
            out.push_str(&win_quote_arg(a));
        } else {
            out.push_str(a);
        }
    }
    out
}

/// Parse `reg.exe query HKCU\...\Run /v <value_name>` stdout and return the registered command string.
pub fn win_parse_run_query_output(stdout: &str, value_name: &str) -> Option<String> {
    if value_name.is_empty() {
        return None;
    }
    let wanted = ascii_lower(value_name.trim());
    let bytes = stdout.as_bytes();
    let n = bytes.len();
    let mut pos: usize = 0;
    while pos < n {
        let mut line_end = pos;
        while line_end < n && bytes[line_end] != b'\n' {
            line_end += 1;
        }
        let raw_line = stdout[pos..line_end].trim();
        pos = if line_end < n { line_end + 1 } else { n };
        if raw_line.is_empty() {
            continue;
        }
        let low = ascii_lower(raw_line);
        if !low.starts_with(&wanted) {
            continue;
        }
        let after_name_idx = wanted.len();
        let line_bytes = raw_line.as_bytes();
        if after_name_idx >= line_bytes.len() {
            continue;
        }
        let sep = line_bytes[after_name_idx];
        if sep != b' ' && sep != b'\t' {
            continue;
        }
        let Some(rest_slice) = raw_line.get(after_name_idx..) else {
            continue;
        };
        let rest = rest_slice.trim();
        let rest_low = ascii_lower(rest);
        let type_len = if rest_low.starts_with("reg_expand_sz") {
            13usize
        } else if rest_low.starts_with("reg_sz") {
            6usize
        } else {
            0usize
        };
        if type_len == 0 || type_len >= rest.len() {
            continue;
        }
        let rest_bytes = rest.as_bytes();
        let tsep = rest_bytes[type_len];
        if tsep != b' ' && tsep != b'\t' {
            continue;
        }
        let Some(val_slice) = rest.get(type_len..) else {
            continue;
        };
        let val = val_slice.trim();
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    struct TempDir(std::path::PathBuf);

    #[cfg(unix)]
    impl TempDir {
        fn new(tag: &str) -> Self {
            let mut p = std::env::temp_dir();
            p.push(format!("bp_core_auto_{tag}_{}", std::process::id()));
            if p.exists() {
                std::fs::remove_dir_all(&p).expect("clean stale temp dir");
            }
            std::fs::create_dir_all(&p).expect("create temp dir");
            Self(p)
        }

        fn join(&self, rel: &str) -> String {
            self.0.join(rel).to_string_lossy().into_owned()
        }
    }

    #[cfg(unix)]
    impl Drop for TempDir {
        fn drop(&mut self) {
            if self.0.exists()
                && let Err(e) = std::fs::remove_dir_all(&self.0) {
                    eprintln!("temp cleanup failed: {e}");
                }
        }
    }

    #[test]
    fn xml_escape_escapes_all_five_xml_special_characters_strictly() {
        assert_eq!(xml_escape("plain/path/rastra"), "plain/path/rastra");
        assert_eq!(xml_escape("a&b<c>d\"e'f"), "a&amp;b&lt;c&gt;d&quot;e&apos;f");
        assert_eq!(
            xml_escape("/Users/O'Connor & Co/<bp>\"bin\""),
            "/Users/O&apos;Connor &amp; Co/&lt;bp&gt;&quot;bin&quot;"
        );
    }

    #[test]
    fn macos_launch_agent_plist_generation_includes_expected_keys_and_escaping() {
        let plist = generate_macos_launch_agent_plist(
            "/Applications/Rastra & Studio's/Contents/MacOS/rastra",
        )
        .expect("plist");
        assert!(plist.contains("<?xml version=\"1.0\" encoding=\"UTF-8\"?>"));
        assert!(plist.contains("<key>Label</key>"));
        assert!(plist.contains("<string>io.rastra.daemon</string>"));
        assert!(plist.contains("<key>ProgramArguments</key>"));
        assert!(plist.contains(
            "<string>/Applications/Rastra &amp; Studio&apos;s/Contents/MacOS/rastra</string>"
        ));
        assert!(plist.contains("<string>daemon</string>"));
        assert!(plist.contains("<string>--foreground</string>"));
        assert!(!plist.contains("<string>Background</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>"));
        assert!(plist.contains("<true/>"));
        assert!(plist.contains("<key>KeepAlive</key>"));
        assert!(plist.contains("<key>SuccessfulExit</key>"));
        assert!(plist.contains("<false/>"));
        assert!(plist.contains("<key>ThrottleInterval</key>"));
        assert!(plist.contains("<integer>10</integer>"));
        assert_eq!(
            macos_launch_agent_path("/Users/demo"),
            "/Users/demo/Library/LaunchAgents/io.rastra.daemon.plist"
        );

        let bad_empty = generate_macos_launch_agent_plist("").expect_err("empty");
        assert_eq!(bad_empty.code, "BP_ERR_INVALID_ARG");
        let bad_nl = generate_macos_launch_agent_plist("/tmp/bp\n<evil/>").expect_err("nl");
        assert_eq!(bad_nl.code, "BP_ERR_INVALID_ARG");
        let bad_win = generate_macos_launch_agent_plist("C:\\bp\\rastra.exe").expect_err("win");
        assert_eq!(bad_win.code, "BP_ERR_INVALID_ARG");
    }

    #[test]
    fn autostart_validation_rejects_relative_traversal_control_and_quotes() {
        assert!(!autostart_validate_exe_path("dist/rastra"));
        assert!(!autostart_validate_exe_path("/Applications/../etc/evil"));
        assert!(!autostart_validate_exe_path("/Applications/bp\u{0007}"));
        assert!(!autostart_validate_exe_path("C:\\Program Files\\bad\"quote\\bp.exe"));
        assert!(!autostart_validate_exe_path(&format!("/{}", "a".repeat(AUTOSTART_MAX_EXE_BYTES))));
        assert!(autostart_validate_exe_path("/Applications/Rastra.app/Contents/MacOS/rastra"));
        assert!(autostart_validate_exe_path("C:\\Program Files\\Rastra\\rastra.exe"));
        assert!(macos_validate_home_dir("/Users/demo"));
        assert!(!macos_validate_home_dir("Users/demo"));
        assert!(!macos_validate_home_dir("/Users/../root"));
        assert!(!macos_validate_home_dir("/Users/de\0mo"));
        assert!(!macos_validate_home_dir(""));
    }

    #[cfg(unix)]
    #[test]
    fn macos_autostart_enable_status_and_disable_work_cleanly() {
        let tmp = TempDir::new("enable");
        let plist_path = macos_launch_agent_path(&tmp.join("home"));
        let s0 = macos_autostart_status_at(&plist_path);
        assert!(!s0.enabled);
        assert_eq!(s0.target, plist_path);

        let en = macos_autostart_enable_at(
            &plist_path,
            "/Applications/Rastra.app/Contents/MacOS/rastra",
        )
        .expect("enable");
        assert!(en.enabled);
        assert_eq!(en.target, plist_path);
        assert!(std::path::Path::new(&plist_path).is_file());

        let s1 = macos_autostart_status_at(&plist_path);
        assert!(s1.enabled);
        assert!(s1.detail.contains("io.rastra.daemon"));

        let dis = macos_autostart_disable_at(&plist_path).expect("disable");
        assert!(!dis.enabled);
        assert!(!std::path::Path::new(&plist_path).exists());

        let dis2 = macos_autostart_disable_at(&plist_path).expect("disable idempotent");
        assert!(!dis2.enabled);

        let parent = posix_parent(&plist_path);
        std::fs::create_dir_all(&parent).expect("parent");
        std::fs::write(&plist_path, "<plist></plist>").expect("corrupt plist");
        let s_bad = macos_autostart_status_at(&plist_path);
        assert!(!s_bad.enabled);
        assert!(s_bad.detail.contains("invalid"));

        let bad = macos_autostart_enable_at("relative/plist", "/Applications/bp").expect_err("bad");
        assert_eq!(bad.code, "BP_ERR_INVALID_ARG");
        let bad_exe = macos_autostart_enable_at(&plist_path, "relative").expect_err("bad exe");
        assert_eq!(bad_exe.code, "BP_ERR_INVALID_ARG");
        let bad_disable = macos_autostart_disable_at("").expect_err("empty disable");
        assert_eq!(bad_disable.code, "BP_ERR_INVALID_ARG");
    }

    #[cfg(unix)]
    #[test]
    fn macos_status_rejects_non_file_non_utf8_and_missing_dirs() {
        let tmp = TempDir::new("status");
        let dir_path = tmp.join("plist_dir");
        std::fs::create_dir_all(&dir_path).expect("dir");
        let s_dir = macos_autostart_status_at(&dir_path);
        assert!(!s_dir.enabled);
        assert!(s_dir.detail.contains("not a regular file"));

        let non_utf8 = tmp.join("bad.plist");
        std::fs::write(&non_utf8, [0xFF, 0xFE, 0x00]).expect("write bytes");
        let s_bytes = macos_autostart_status_at(&non_utf8);
        assert!(!s_bytes.enabled);

        let s_empty = macos_autostart_status_at("");
        assert!(!s_empty.enabled);
    }

    #[cfg(unix)]
    #[test]
    fn macos_enable_replaces_symlink_atomically_without_touching_target() {
        use std::os::unix::fs::symlink;

        let tmp = TempDir::new("symlink");
        let target = tmp.join("target.txt");
        std::fs::write(&target, "original").expect("write target");
        let plist_path = macos_launch_agent_path(&tmp.join("home"));
        std::fs::create_dir_all(posix_parent(&plist_path)).expect("parent");
        symlink(&target, &plist_path).expect("symlink");

        let st = macos_autostart_enable_at(&plist_path, "/Applications/bp").expect("enable");
        assert!(st.enabled);
        let target_content = std::fs::read_to_string(&target).expect("target");
        assert_eq!(target_content, "original");
        let meta = std::fs::symlink_metadata(&plist_path).expect("meta");
        assert!(meta.file_type().is_file());
        assert!(!meta.file_type().is_symlink());
        let status = macos_autostart_status_at(&plist_path);
        assert!(status.enabled);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&plist_path)
                .expect("meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o644);
        }
    }

    #[test]
    fn windows_run_command_builder_escaping_and_reg_parser() {
        assert_eq!(
            win_quote_arg("C:\\Program Files\\Rastra\\rastra.exe"),
            "\"C:\\Program Files\\Rastra\\rastra.exe\""
        );
        assert_eq!(
            win_quote_arg("C:\\Path With \"Quote\"\\bp.exe"),
            "\"C:\\Path With \\\"Quote\\\"\\bp.exe\""
        );
        assert_eq!(
            win_quote_arg("C:\\TrailingSlash\\"),
            "\"C:\\TrailingSlash\\\\\""
        );

        let run_val = win_build_run_value("C:\\Program Files\\Rastra\\rastra.exe")
            .expect("run value");
        assert_eq!(
            run_val,
            "\"C:\\Program Files\\Rastra\\rastra.exe\" daemon"
        );

        let add_args =
            win_reg_add_args("C:\\Program Files\\Rastra\\rastra.exe").expect("add args");
        assert_eq!(add_args.len(), 9);
        assert_eq!(add_args[0], "add");
        assert_eq!(add_args[1], WINDOWS_RUN_REG_KEY);
        assert_eq!(add_args[2], "/v");
        assert_eq!(add_args[3], "Rastra");
        assert_eq!(add_args[4], "/t");
        assert_eq!(add_args[5], "REG_SZ");
        assert_eq!(add_args[6], "/d");
        assert_eq!(
            add_args[7],
            "\"C:\\Program Files\\Rastra\\rastra.exe\" daemon"
        );
        assert_eq!(add_args[8], "/f");

        let fmt_add = win_format_reg_command(&add_args);
        assert!(fmt_add.starts_with("reg.exe add "));
        assert!(fmt_add.contains(WINDOWS_RUN_REG_KEY));
        assert!(fmt_add.contains("/v Rastra"));

        let del_args = win_reg_delete_args();
        assert_eq!(del_args.len(), 5);
        assert_eq!(del_args[0], "delete");
        assert_eq!(del_args[3], "Rastra");

        let q_args = win_reg_query_args();
        assert_eq!(q_args.len(), 4);
        assert_eq!(q_args[0], "query");
        assert_eq!(q_args[3], "Rastra");
        assert_eq!(win_reg_query_run_key_args().len(), 2);

        let sample_stdout = "\r\nHKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run\r\n    Rastra    REG_SZ    \"C:\\Program Files\\Rastra\\rastra.exe\" daemon\r\n\r\n";
        let parsed = win_parse_run_query_output(sample_stdout, "Rastra").expect("parsed");
        assert_eq!(
            parsed,
            "\"C:\\Program Files\\Rastra\\rastra.exe\" daemon"
        );

        let expand_stdout = "    Rastra2    REG_SZ    \"C:\\Other\\bp.exe\"\r\n    Rastra    REG_EXPAND_SZ    \"%LOCALAPPDATA%\\Rastra\\rastra.exe\" daemon\r\n";
        let parsed_exp =
            win_parse_run_query_output(expand_stdout, "Rastra").expect("parsed expand");
        assert_eq!(
            parsed_exp,
            "\"%LOCALAPPDATA%\\Rastra\\rastra.exe\" daemon"
        );

        assert_eq!(
            win_parse_run_query_output("    Rastra    REG_SZ    \r\n", "Rastra"),
            None
        );
        assert_eq!(
            win_parse_run_query_output(
                "ERROR: The system was unable to find the specified registry key or value.\r\n",
                "Rastra"
            ),
            None
        );
        assert_eq!(win_parse_run_query_output("", "Rastra"), None);
        assert_eq!(
            win_parse_run_query_output("Rastra REG_SZ x", ""),
            None
        );

        assert_eq!(
            win_resolve_reg_exe("C:\\Windows"),
            Some("C:\\Windows\\System32\\reg.exe".to_string())
        );
        assert_eq!(
            win_resolve_reg_exe("C:\\Windows\\"),
            Some("C:\\Windows\\System32\\reg.exe".to_string())
        );
        assert_eq!(win_resolve_reg_exe("Windows"), None);
        assert_eq!(win_resolve_reg_exe("C:\\Windows\\..\\Evil"), None);
        assert_eq!(win_resolve_reg_exe("C:\\Win\"dows"), None);

        let bad_win = win_reg_add_args("C:\\bad\r\npath.exe").expect_err("bad path");
        assert_eq!(bad_win.code, "BP_ERR_INVALID_ARG");
        let bad_rel = win_reg_add_args("relative\\bp.exe").expect_err("relative");
        assert_eq!(bad_rel.code, "BP_ERR_INVALID_ARG");

        // Verify Cyrillic + space Windows paths round-trip cleanly through reg.exe args.
        let cyrillic_args =
            win_reg_add_args("C:\\Users\\Азим Суханов\\AppData\\Local\\Rastra\\rastra.exe")
                .expect("cyrillic path");
        assert_eq!(
            cyrillic_args[7],
            "\"C:\\Users\\Азим Суханов\\AppData\\Local\\Rastra\\rastra.exe\" daemon"
        );
    }

    #[cfg(unix)]
    #[test]
    fn macos_autostart_disable_propagates_non_notfound_error() {
        let dir = std::env::temp_dir().join(format!("bp_auto_err_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Passing a file as parent directory forces NotADirectory (not NotFound).
        let blocking_file = dir.join("not_a_dir");
        std::fs::write(&blocking_file, b"x").unwrap();
        let bad_plist = blocking_file.join("com.rastra.daemon.plist");
        let err = macos_autostart_disable_at(bad_plist.to_str().unwrap())
            .expect_err("NotADirectory must not be misclassified as already disabled");
        assert_eq!(err.code, "BP_ERR_IO");
        assert!(err.msg.contains("failed to inspect LaunchAgent plist"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn macos_autostart_disable_propagates_remove_error_on_directory() {
        let dir = std::env::temp_dir().join(format!("bp_auto_dir_err_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_as_plist = dir.join("com.rastra.daemon.plist");
        std::fs::create_dir_all(&dir_as_plist).unwrap();
        let err = macos_autostart_disable_at(dir_as_plist.to_str().unwrap())
            .expect_err("directory target must propagate remove_file IO error");
        assert_eq!(err.code, "BP_ERR_IO");
        assert!(err.msg.contains("failed to remove LaunchAgent plist"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
