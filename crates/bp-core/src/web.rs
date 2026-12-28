//! Web wallpaper sandbox helpers: props JSON sanitizing, JS string escaping, URL target validation.

use serde_json::Value;

use crate::binary::ascii_lower;

/// Maximum accepted Web props JSON payload size (64 KiB).
pub const WEB_MAX_PROPS_BYTES: usize = 65536;

/// Validate Web props JSON: must be a JSON object, <= 64 KiB, and free of NUL bytes.
pub fn sanitize_web_props_json(raw: &str) -> Result<String, String> {
    if raw.len() > WEB_MAX_PROPS_BYTES {
        return Err(format!("web props exceed {WEB_MAX_PROPS_BYTES} bytes"));
    }
    if raw.as_bytes().contains(&0) {
        return Err("NUL byte rejected in web props JSON".to_string());
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("empty web props JSON".to_string());
    }
    let parsed: Value =
        serde_json::from_str(trimmed).map_err(|_| "invalid web props JSON".to_string())?;
    if !parsed.is_object() {
        return Err("web props JSON must be an object".to_string());
    }
    Ok(trimmed.to_string())
}

/// Escape a JSON payload for safe embedding inside a single-quoted JS string literal.
pub fn escape_json_for_js_string(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + 32);
    for ch in json.chars() {
        match ch {
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                let b = c as u8;
                out.push_str("\\u00");
                const HEX: &[u8; 16] = b"0123456789abcdef";
                out.push(HEX[(b >> 4) as usize] as char);
                out.push(HEX[(b & 0x0F) as usize] as char);
            }
            other => out.push(other),
        }
    }
    out
}

fn has_control_chars(s: &str) -> bool {
    s.as_bytes().iter().any(|&c| c < 0x20 || c == 0x7F)
}

fn is_windows_drive_path(t: &str) -> bool {
    let b = t.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

fn validate_https_target(t: &str) -> Result<String, String> {
    let bytes = t.as_bytes();
    if bytes.len() <= 8 {
        return Err("https web target is missing a host".to_string());
    }
    let mut end = bytes.len();
    let mut i = 8usize;
    while i < bytes.len() {
        let c = bytes[i];
        if c == b'/' || c == b'?' || c == b'#' {
            end = i;
            break;
        }
        if c == b'@' || c == b'\\' || c == b' ' || c == b'\t' {
            return Err("invalid https web target authority".to_string());
        }
        i += 1;
    }
    if end <= 8 {
        return Err("https web target is missing a host".to_string());
    }
    let authority = &t[8..end];
    let host = if let Some(rest) = authority.strip_prefix('[') {
        let Some((ipv6, tail)) = rest.split_once(']') else {
            return Err("invalid IPv6 authority in https web target".to_string());
        };
        if ipv6.is_empty() {
            return Err("https web target is missing a host".to_string());
        }
        if let Some(port_s) = tail.strip_prefix(':') {
            let port: u16 = port_s
                .parse()
                .map_err(|_| "invalid port in https web target".to_string())?;
            if port == 0 {
                return Err("invalid port in https web target".to_string());
            }
        } else if !tail.is_empty() {
            return Err("invalid authority in https web target".to_string());
        }
        ipv6
    } else if let Some((h, port_s)) = authority.split_once(':') {
        let port: u16 = port_s
            .parse()
            .map_err(|_| "invalid port in https web target".to_string())?;
        if port == 0 || port_s.contains(':') {
            return Err("invalid port in https web target".to_string());
        }
        h
    } else {
        authority
    };
    if host.is_empty() {
        return Err("https web target is missing a host".to_string());
    }
    Ok(t.to_string())
}

fn validate_local_http_target(t: &str) -> Result<String, String> {
    let rest = ascii_lower(&t[7..]);
    let bytes = rest.as_bytes();
    let mut end = bytes.len();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'/' || b == b'?' || b == b'#' {
            end = i;
            break;
        }
        if b == b'@' || b == b'\\' || b == b' ' || b == b'\t' {
            return Err("unsafe character in local http web target".to_string());
        }
    }
    let auth = &rest[..end];
    let prefixes = ["localhost", "127.0.0.1"];
    for p in prefixes {
        if auth == p {
            return Ok(t.to_string());
        }
        if let Some(port_str) = auth.strip_prefix(p)
            && let Some(port_str) = port_str.strip_prefix(':')
        {
                if port_str.is_empty() || port_str.len() > 5 {
                    return Err("invalid port in local http web target".to_string());
                }
                let mut pv: u64 = 0;
                for &d in port_str.as_bytes() {
                    if !d.is_ascii_digit() {
                        return Err("invalid port in local http web target".to_string());
                    }
                    pv = pv * 10 + (d - b'0') as u64;
                }
                if !(1..=65535).contains(&pv) {
                    return Err("invalid port in local http web target".to_string());
                }
                return Ok(t.to_string());
            }
    }
    Err("non-local http web target rejected".to_string())
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode_local_target(raw: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2]))
        {
            let decoded = (hi << 4) | lo;
            if decoded == 0 || decoded < 0x20 || decoded == 0x7f {
                return Err("control character rejected in percent-encoded web target".to_string());
            }
            out.push(decoded);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out)
        .map_err(|_| "invalid UTF-8 in percent-encoded local web target".to_string())
}

fn validate_local_html_segments(path: &str) -> Result<(), String> {
    let low = ascii_lower(path);
    if low.starts_with("//") || low.starts_with("/\\") || low.starts_with('\\') {
        return Err("protocol-relative, UNC, or rooted-backslash web target rejected".to_string());
    }
    if path.contains("://") {
        return Err("scheme-like local web target rejected".to_string());
    }
    if is_windows_drive_path(path) {
        if path[2..].contains(':') {
            return Err("alternate data stream rejected in local web target".to_string());
        }
    } else if path.contains(':') {
        return Err("scheme-like local web target rejected".to_string());
    }
    let mut segments = path.split(['/', '\\']);
    if path.starts_with('/') {
        segments.next();
    }
    if segments.any(|seg| {
        let trimmed = seg.trim_end_matches([' ', '.']);
        trimmed.is_empty() || trimmed == "." || trimmed == ".." || trimmed != seg
    }) {
        return Err("path traversal rejected in local web target".to_string());
    }
    Ok(())
}

/// Validate a Web wallpaper target: local `.html`/`.htm`, `https://`, or local http.
pub fn validate_web_target(target: &str) -> Result<String, String> {
    if has_control_chars(target) {
        return Err("control character rejected in web target".to_string());
    }
    let t = target.trim();
    if t.is_empty() {
        return Err("empty web target".to_string());
    }
    let low = ascii_lower(t);
    if low.starts_with("javascript:")
        || low.starts_with("data:")
        || low.starts_with("vbscript:")
        || low.starts_with("blob:")
        || low.starts_with("file:")
    {
        return Err("unsafe web target scheme rejected".to_string());
    }
    if low.starts_with("https://") {
        return validate_https_target(t);
    }
    if low.starts_with("http://") {
        return validate_local_http_target(t);
    }
    if low.starts_with("//") || low.starts_with("/\\") || low.starts_with('\\') {
        return Err("protocol-relative, UNC, or rooted-backslash web target rejected".to_string());
    }
    if low.ends_with(".html") || low.ends_with(".htm") {
        validate_local_html_segments(t)?;
        if t.contains('%') {
            let decoded = percent_decode_local_target(t)?;
            validate_local_html_segments(&decoded)?;
        }
        return Ok(t.to_string());
    }
    Err(format!("unsupported web target: {t}"))
}

/// Build the JS snippet injecting sanitized Web props as `window.__BP_PROPS__`.
pub fn build_web_props_js(sanitized_props_json: &str) -> String {
    let trimmed = sanitized_props_json.trim();
    let json = if trimmed.is_empty() { "{}" } else { trimmed };
    let escaped = escape_json_for_js_string(json);
    format!(
        "window.__BP_PROPS__ = JSON.parse('{escaped}'); window.__RASTRA_PROPS__ = window.__BP_PROPS__; window.__BLOODPAPER_PROPS__ = window.__BP_PROPS__; window.__bpProps = window.__BP_PROPS__;"
    )
}

/// Build the JS snippet setting the shared Web pause flag.
pub fn build_web_pause_js(paused: bool) -> String {
    let flag = if paused { "true" } else { "false" };
    format!(
        "window.__BP_PAUSED__ = {flag}; window.__RASTRA_PAUSED__ = {flag}; window.__BLOODPAPER_PAUSED__ = {flag};"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_props_sanitize_accepts_objects_and_rejects_non_objects_oversized_and_nul() {
        let ok1 = sanitize_web_props_json("{\"a\":1,\"b\":\"ok\"}").expect("object");
        assert_eq!(ok1, "{\"a\":1,\"b\":\"ok\"}");
        let ok2 = sanitize_web_props_json("  { \"nested\": { \"x\": true } }  ").expect("trimmed");
        assert_eq!(ok2, "{ \"nested\": { \"x\": true } }");

        let bads = [
            "[1,2]",
            "123",
            "\"text\"",
            "null",
            "true",
            "{",
            "",
            "   ",
            "{\"a\":\"x\0y\"}",
        ];
        for b in bads {
            assert!(sanitize_web_props_json(b).is_err(), "should reject {b:?}");
        }

        let mut big = String::from("{\"a\":\"");
        big.push_str(&"x".repeat(70000));
        big.push_str("\"}");
        let err = sanitize_web_props_json(&big).expect_err("oversized");
        assert!(err.contains("65536"));

        // Exactly at limit but valid JSON is accepted.
        let mut edge = String::from("{\"a\":\"");
        let pad = WEB_MAX_PROPS_BYTES - edge.len() - 2;
        edge.push_str(&"x".repeat(pad));
        edge.push_str("\"}");
        assert_eq!(edge.len(), WEB_MAX_PROPS_BYTES);
        assert!(sanitize_web_props_json(&edge).is_ok());
    }

    #[test]
    fn web_js_string_escaping_neutralizes_xss_quotes_backslashes_and_separators() {
        let props = "{\"x\":\"</script><script>alert('x')</script> & \\\"q\\\" \\\\ end\"}";
        let clean = sanitize_web_props_json(props).expect("sanitize");
        let esc = escape_json_for_js_string(&clean);
        assert!(!esc.contains("</script>"));
        assert!(esc.contains("\\u003c/script\\u003e"));
        assert!(esc.contains("\\u0026"));
        assert!(esc.contains("\\'"));
        assert!(esc.contains("\\\""));
        assert!(esc.contains("\\\\"));
        let js = build_web_props_js(&clean);
        assert!(js.contains("window.__BP_PROPS__ = JSON.parse('"));
        assert!(js.contains("window.__RASTRA_PROPS__ = window.__BP_PROPS__; window.__BLOODPAPER_PROPS__ = window.__BP_PROPS__;"));
        assert!(!js.contains("</script>"));

        let s = "a\u{2028}b\u{2029}\u{0001}\n\r\t";
        let e2 = escape_json_for_js_string(s);
        assert!(e2.contains("\\u2028"));
        assert!(e2.contains("\\u2029"));
        assert!(e2.contains("\\u0001"));
        assert!(e2.contains("\\n"));
        assert!(e2.contains("\\r"));
        assert!(e2.contains("\\t"));
        assert!(!e2.contains("\\u0007"));
        assert!(e2.contains("\\u0001"));
        // Unicode outside the escaped set is preserved.
        assert_eq!(escape_json_for_js_string("Привет"), "Привет");
    }

    #[test]
    fn web_target_validation_allows_local_https_and_localhost_only() {
        let good = [
            "index.html",
            "web/page.htm",
            "/Users/demo/wallpaper/index.html",
            "C:\\Wallpapers\\page.html",
            "https://example.com/wallpaper.html",
            "https://example.com",
            "https://sub.example.com:8443/a/b?x=1#y",
            "http://localhost",
            "http://localhost:8080/index.html",
            "http://localhost/?a=1",
            "http://127.0.0.1/test.html",
            "http://127.0.0.1:3000/",
        ];
        for t in good {
            assert!(validate_web_target(t).is_ok(), "should accept {t:?}");
        }

        let bad = [
            "",
            "   ",
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "javascript:alert(1).html",
            "data:text/html,<script>alert(1)</script>",
            "vbscript:msgbox(1)",
            "blob:https://example.com/abc",
            "file:///etc/passwd",
            "file:///etc/passwd.html",
            "http://example.com/index.html",
            "https://",
            "https:///path",
            "//evil.com/index.html",
            "http://localhost.evil.com/a.html",
            "http://127.0.0.1.evil/a.html",
            "http://localhost@evil.com/a.html",
            "http://localhost:80@evil.com/a.html",
            "http://127.0.0.1:8080@evil.com/",
            "\\\\attacker\\share\\evil.html",
            "\\rooted.html",
            "ftp://example.com/a.html",
            "mailto:a.html",
            "http://localhost:0/index.html",
            "http://localhost:65536/index.html",
            "http://localhost:abc/index.html",
            "https://user@example.com/a",
            "https://example.com\\@evil.com",
        ];
        for t in bad {
            assert!(validate_web_target(t).is_err(), "should reject {t:?}");
        }

        assert!(validate_web_target("index.html\0").is_err());
        assert!(validate_web_target("\tindex.html").is_err());
        assert!(validate_web_target("index.html\u{7f}").is_err());
        assert!(validate_web_target("file:index.html").is_err());
        assert!(validate_web_target("https://example.com:8443").is_ok());
        assert!(validate_web_target("https://:8443/a").is_err());
        assert!(validate_web_target("/\\evil.com/wallpaper.html").is_err());
        assert!(validate_web_target("https://example.com:abc/").is_err());
        assert!(validate_web_target("https://example.com:99999/").is_err());
        assert!(validate_web_target("../../secret.html").is_err());
        assert!(validate_web_target(".. /secret.html").is_err());
        assert!(validate_web_target("a/.. ./secret.html").is_err());
        assert!(validate_web_target("a/file. /secret.html").is_err());
        assert!(validate_web_target("a/./secret.html").is_err());
        assert!(validate_web_target("a//secret.html").is_err());
        assert!(validate_web_target("C:\\wallpapers\\index.html:evil.html").is_err());
        // Percent-encoded traversal, separator, ADS, and NUL smuggling must also be rejected.
        assert!(validate_web_target("%2e%2e%2fsecret.html").is_err());
        assert!(validate_web_target("dir/%2e%2e/secret.html").is_err());
        assert!(validate_web_target("dir/%2e%2e%5csecret.html").is_err());
        assert!(validate_web_target("index%00.html").is_err());
        assert!(validate_web_target("index%3aads.html").is_err());
        assert!(validate_web_target("100% fun/index.html").is_ok());
        assert!(validate_web_target("/Users/Азим/wall/index.html").is_ok());
    }

    #[test]
    fn web_pause_js_toggles_shared_flag() {
        let p = build_web_pause_js(true);
        assert!(p.contains("window.__BP_PAUSED__ = true;"));
        assert!(p.contains("window.__BLOODPAPER_PAUSED__ = true;"));
        let r = build_web_pause_js(false);
        assert!(r.contains("window.__BP_PAUSED__ = false;"));
        assert!(r.contains("window.__BLOODPAPER_PAUSED__ = false;"));
        let empty = build_web_props_js("   ");
        assert!(empty.contains("JSON.parse('{}')"));
    }
}
