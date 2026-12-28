//! URL hardening and per-source host allowlists.

/// Built-in catalog asset hosts (master images/videos and 480px thumbs).
pub const CATALOG_HOSTS: [&str; 25] = [
    "images-assets.nasa.gov",
    "svs.gsfc.nasa.gov",
    "cdn.esahubble.org",
    "esahubble.org",
    "cdn.esawebb.org",
    "esawebb.org",
    "cdn.eso.org",
    "www.eso.org",
    "dl.polyhaven.org",
    "cdn.polyhaven.org",
    "cdn.polyhaven.com",
    "stsci-opo.org",
    "webbtelescope.org",
    "science.nasa.gov",
    "upload.wikimedia.org",
    "thumb.wikimedia.org",
    "commons.wikimedia.org",
    "images.metmuseum.org",
    "images2.metmuseum.org",
    "www.artic.edu",
    "artic.edu",
    "openaccess-cdn.clevelandart.org",
    "api.nga.gov",
    "iip.smk.dk",
    "iiif.wellcomecollection.org",
];

/// Connector API hosts.
pub const API_HOSTS: [&str; 14] = [
    "api.artic.edu",
    "collectionapi.metmuseum.org",
    "images-api.nasa.gov",
    "commons.wikimedia.org",
    "images-assets.nasa.gov",
    "svs.gsfc.nasa.gov",
    "www.artic.edu",
    "api.alphacoders.com",
    "konachan.net",
    "konachan.com",
    "api.polyhaven.com",
    "esawebb.org",
    "esahubble.org",
    "www.eso.org",
];

/// BYOK and opt-in community connector asset hosts.
pub const BYOK_HOSTS: [&str; 17] = [
    "cdn.pixabay.com",
    "w.wallhaven.cc",
    "th.wallhaven.cc",
    "wallhaven.cc",
    "images.alphacoders.com",
    "images2.alphacoders.com",
    "images3.alphacoders.com",
    "images4.alphacoders.com",
    "images5.alphacoders.com",
    "images6.alphacoders.com",
    "images7.alphacoders.com",
    "images8.alphacoders.com",
    "images9.alphacoders.com",
    "mfiles.alphacoders.com",
    "wall.alphacoders.com",
    "konachan.net",
    "konachan.com",
];

/// Verified Alpha Coders API v4.0 host.
pub const ALPHACODERS_API_HOSTS: [&str; 1] = ["api.alphacoders.com"];

/// Verified Alpha Coders web page hosts.
pub const ALPHACODERS_PAGE_HOSTS: [&str; 2] = ["wall.alphacoders.com", "alphacoders.com"];

/// Verified Konachan HTTPS asset and API hosts.
pub const KONACHAN_HOSTS: [&str; 2] = ["konachan.net", "konachan.com"];

/// Exact HTTPS hosts allowed for Konachan API requests.
pub const KONACHAN_API_HOSTS: [&str; 2] = KONACHAN_HOSTS;

/// Verified Poly Haven API host.
pub const POLYHAVEN_API_HOSTS: [&str; 1] = ["api.polyhaven.com"];

/// Verified Poly Haven HTTPS asset and thumbnail CDN hosts.
pub const POLYHAVEN_ASSET_HOSTS: [&str; 3] = [
    "dl.polyhaven.org",
    "cdn.polyhaven.org",
    "cdn.polyhaven.com",
];

/// Verified ESA/Webb, ESA/Hubble, and ESO RSS feed hosts.
pub const SPACE_FEED_HOSTS: [&str; 3] = ["esawebb.org", "esahubble.org", "www.eso.org"];

/// Verified ESA/Webb, ESA/Hubble, and ESO image CDN hosts.
pub const SPACE_CDN_HOSTS: [&str; 3] = ["cdn.esawebb.org", "cdn.esahubble.org", "cdn.eso.org"];

/// Parse an `https://` URL into `(host_lowercase, path_and_query)`.
/// Rejects control bytes, whitespace, userinfo `@`, backslashes, non-https, empty hosts,
/// alternate IPv4 literals (octal/short/mixed-hex/decimal), and `..` path segments
/// (including percent-encoded and query/fragment variants).
pub fn parse_https(url: &str) -> Option<(String, String)> {
    if url.is_empty() || url.len() > 2048 {
        return None;
    }
    for b in url.bytes() {
        if b < 0x20 || b == 0x7f || b == b' ' || b == b'\\' || b == b'"' || b == b'<' || b == b'>' {
            return None;
        }
    }
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if authority.matches(':').count() > 1 {
        return None;
    }
    let (host, port) = match authority.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (authority, None),
    };
    if let Some(port) = port {
        if port != "443" {
            return None;
        }
    }
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return None;
    }
    if host.starts_with('.') || host.ends_with('.') || host.contains("..") {
        return None;
    }
    // Reject non-canonical IPv4 literals: octal (`0177.0.0.1`), short-form (`127.1`),
    // decimal integer (`2130706433`), hex (`0x7f000001`, `1.0x7f.0.1`), and IPv6 literals.
    for label in host.split('.') {
        if label.is_empty()
            || label.bytes().all(|b| b.is_ascii_digit())
            || label.to_ascii_lowercase().starts_with("0x")
        {
            return None;
        }
    }
    if host.contains(':') {
        return None;
    }
    let tail = &rest[end..];
    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = &tail[..path_end];
    if path_has_traversal(path) {
        return None;
    }
    Some((host.to_ascii_lowercase(), tail.to_string()))
}

fn path_has_traversal(path: &str) -> bool {
    let (decoded, converged) = percent_decode_fixpoint_checked(path);
    if !converged {
        // Fail closed on pathological deep percent-encoding chains (>32 layers).
        return true;
    }
    for candidate in [path, decoded.as_str()] {
        let lower = candidate.to_ascii_lowercase();
        if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
            return true;
        }
        for seg in candidate.split('/') {
            if seg == "." || seg == ".." || seg.contains('\\') {
                return true;
            }
        }
    }
    false
}

/// True for a valid `https://` URL on one of `hosts`.
pub fn is_allowed_host(url: &str, hosts: &[&str]) -> bool {
    match parse_https(url) {
        Some((host, _)) => hosts.contains(&host.as_str()),
        None => false,
    }
}

/// True for an `https://` URL on a catalog asset host.
pub fn is_catalog_asset_url(url: &str) -> bool {
    is_allowed_host(url, &CATALOG_HOSTS)
}

/// True for a catalog asset URL or a `builtin://<id>` shader URL.
pub fn is_catalog_url(url: &str) -> bool {
    if let Some(id) = url.strip_prefix("builtin://") {
        return !id.is_empty()
            && id.len() <= 96
            && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    }
    is_catalog_asset_url(url)
}

/// True for an API endpoint on the connector allowlist.
pub fn is_api_url(url: &str) -> bool {
    is_allowed_host(url, &API_HOSTS)
}

/// True for a BYOK or opt-in community asset URL.
pub fn is_byok_asset_url(url: &str) -> bool {
    is_allowed_host(url, &BYOK_HOSTS) || is_alphacoders_asset_url(url) || is_pixabay_asset_url(url)
}

/// True for a verified Pixabay asset URL: `cdn.pixabay.com` previews plus `pixabay.com/get/...`
/// master/large assets (the documented live URLs returned by the Pixabay API).
pub fn is_pixabay_asset_url(url: &str) -> bool {
    let Some((host, tail)) = parse_https(url) else {
        return false;
    };
    if host == "cdn.pixabay.com" {
        return true;
    }
    if host == "pixabay.com" {
        let path = tail.split(['?', '#']).next().unwrap_or("");
        return path.starts_with("/get/") && path.len() > "/get/".len();
    }
    false
}

/// True for an `https://` URL on a verified Alpha Coders image/media CDN host
/// (`images.alphacoders.com`, `images<2..=99>.alphacoders.com`, `mfiles.alphacoders.com`,
/// or `wall.alphacoders.com`).
pub fn is_alphacoders_asset_url(url: &str) -> bool {
    let Some((host, _)) = parse_https(url) else {
        return false;
    };
    if matches!(
        host.as_str(),
        "images.alphacoders.com" | "mfiles.alphacoders.com" | "wall.alphacoders.com"
    ) {
        return true;
    }
    if let Some(shard) = host
        .strip_prefix("images")
        .and_then(|rest| rest.strip_suffix(".alphacoders.com"))
    {
        return (1..=2).contains(&shard.len())
            && shard.bytes().all(|b| b.is_ascii_digit())
            && !shard.starts_with('0');
    }
    false
}

/// True for an `https://` URL on a verified Konachan host (`konachan.net` or `konachan.com`).
pub fn is_konachan_asset_url(url: &str) -> bool {
    is_allowed_host(url, &KONACHAN_HOSTS)
}

/// True for an `https://` URL on a verified Poly Haven asset or thumbnail CDN host.
pub fn is_polyhaven_asset_url(url: &str) -> bool {
    is_allowed_host(url, &POLYHAVEN_ASSET_HOSTS)
}

/// True for an `https://` URL on a verified ESA/Webb, ESA/Hubble, or ESO image CDN host.
pub fn is_space_cdn_url(url: &str) -> bool {
    is_allowed_host(url, &SPACE_CDN_HOSTS)
}

/// Validate a user-supplied community pack tap URL: HTTPS, public host, no credentials.
pub fn validate_pack_tap_url(url: &str) -> bool {
    let Some((host, _)) = parse_https(url) else {
        return false;
    };
    if host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        let local = match ip {
            std::net::IpAddr::V4(v4) => {
                let o = v4.octets();
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || v4.is_broadcast()
                    || o[0] == 0
                    || (o[0] == 100 && (64..=127).contains(&o[1]))
                    || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                    || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                    || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
                    || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                    || (o[0] == 203 && o[1] == 0 && o[2] == 113)
                    || o[0] >= 224
            }
            std::net::IpAddr::V6(v6) => {
                let seg0 = v6.segments()[0];
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (seg0 & 0xfe00) == 0xfc00
                    || (seg0 & 0xffc0) == 0xfe80
            }
        };
        if local {
            return false;
        }
    }
    true
}

/// Strip credentials from userinfo, query parameters, and fragment key=value pairs before a URL
/// is placed into logs or errors. Masks userinfo (`user:pass@`) and `key`, `apikey`, `api_key`,
/// `api-key`, `token`, `access_token`, `sig`, `signature`, `secret`, `password`, `passwd`,
/// `credential`, `auth`, and signed-URL parameters (case-insensitive, including `[]` array
/// suffixes, `;`-delimited pairs, and single/double percent-encoded names) with `[REDACTED]`.
pub fn redact_url_for_log(url: &str) -> String {
    let (without_frag, frag) = match url.split_once('#') {
        Some((u, f)) => (u, Some(f)),
        None => (url, None),
    };
    let (base, query) = match without_frag.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (without_frag, None),
    };
    let redacted_base = redact_userinfo(base);
    let has_userinfo_redaction = redacted_base != base;
    if !has_userinfo_redaction && query.is_none() && frag.is_none_or(|f| !f.contains('=')) {
        return url.to_string();
    }
    let sensitive = |name: &str| -> bool {
        let (decoded_raw, converged) = percent_decode_fixpoint_checked(&name.replace('+', " "));
        if !converged {
            // Fail closed: redact any parameter name obscured by >32 percent-encoding layers.
            return true;
        }
        let decoded = decoded_raw.to_ascii_lowercase();
        let trimmed = decoded.trim().trim_end_matches("[]");
        matches!(
            trimmed,
            "key"
                | "apikey"
                | "api_key"
                | "api-key"
                | "token"
                | "access_token"
                | "access-token"
                | "sig"
                | "signature"
                | "secret"
                | "password"
                | "passwd"
                | "auth"
                | "authorization"
                | "credential"
                | "credentials"
                | "x-amz-signature"
                | "x-amz-credential"
                | "x-amz-security-token"
                | "x-goog-signature"
                | "x-goog-credential"
        ) || trimmed.contains("token")
            || trimmed.contains("secret")
            || trimmed.contains("passwd")
            || trimmed.contains("password")
            || trimmed.contains("signature")
            || trimmed.contains("credential")
            || trimmed.ends_with("key")
            || trimmed.ends_with("auth")
    };
    let redact_pairs = |pairs: &str, out: &mut String| {
        let mut start = 0usize;
        let bytes = pairs.as_bytes();
        while start <= bytes.len() {
            let rel_end = bytes[start..]
                .iter()
                .position(|&b| b == b'&' || b == b';')
                .unwrap_or(bytes.len() - start);
            let end = start + rel_end;
            let pair = &pairs[start..end];
            match pair.split_once('=') {
                Some((name, _)) if sensitive(name) => {
                    out.push_str(name);
                    out.push_str("=[REDACTED]");
                }
                _ => out.push_str(pair),
            }
            if end < bytes.len() {
                match bytes[end] {
                    b'&' => out.push('&'),
                    b';' => out.push(';'),
                    _ => {}
                }
                start = end + 1;
            } else {
                break;
            }
        }
    };
    let mut out = String::with_capacity(url.len() + 16);
    out.push_str(&redacted_base);
    if let Some(q) = query {
        out.push('?');
        redact_pairs(q, &mut out);
    }
    if let Some(f) = frag {
        out.push('#');
        if f.contains('=') {
            redact_pairs(f, &mut out);
        } else {
            out.push_str(f);
        }
    }
    out
}

fn redact_userinfo(base: &str) -> String {
    let Some(scheme_end) = base.find("://") else {
        return base.to_string();
    };
    let auth_start = scheme_end + 3;
    let rest = &base[auth_start..];
    let auth_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let Some(at_pos) = authority.rfind('@') else {
        return base.to_string();
    };
    let mut out = String::with_capacity(base.len() + 12);
    out.push_str(&base[..auth_start]);
    out.push_str("[REDACTED]@");
    out.push_str(&authority[at_pos + 1..]);
    out.push_str(&rest[auth_end..]);
    out
}

/// Find the earliest ASCII-case-insensitive occurrence of `http://` or `https://` in `text`.
fn find_earliest_http_url(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.len() < 7 {
        return None;
    }
    for i in 0..=bytes.len() - 7 {
        if bytes[i..i + 7].eq_ignore_ascii_case(b"http://") {
            return Some(i);
        }
        if i + 8 <= bytes.len() && bytes[i..i + 8].eq_ignore_ascii_case(b"https://") {
            return Some(i);
        }
    }
    None
}

/// Redact every inline `https://` or `http://` URL (case-insensitive, in order of appearance)
/// inside arbitrary log/error text.
pub(crate) fn redact_urls_in_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = find_earliest_http_url(rest) {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        let mut end = after
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>'))
            .unwrap_or(after.len());
        // Strip unmatched trailing wrapper `)` / `]` (e.g. `(https://host?key=SECRET)`) while
        // preserving balanced parens in paths (`a(b)?apikey=...`) and IPv6 literals (`[::1]/?key=...`).
        loop {
            let slice = &after[..end];
            if slice.ends_with(')')
                && slice.bytes().filter(|&b| b == b')').count()
                    > slice.bytes().filter(|&b| b == b'(').count()
            {
                end -= 1;
                continue;
            }
            if slice.ends_with(']')
                && slice.bytes().filter(|&b| b == b']').count()
                    > slice.bytes().filter(|&b| b == b'[').count()
            {
                end -= 1;
                continue;
            }
            break;
        }
        out.push_str(&redact_url_for_log(&after[..end]));
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

/// Percent-decode `%XX` escapes (best effort, single pass).
pub(crate) fn percent_decode_str(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(hi), Some(lo)) = (hi, lo) {
                out.push((hi * 16 + lo) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Maximum iterative percent-decode layers before failing closed.
pub(crate) const MAX_PERCENT_DECODE_PASSES: usize = 32;

/// Percent-decode `%XX` escapes iteratively until fixpoint (capped at [`MAX_PERCENT_DECODE_PASSES`]
/// passes). Returns `(decoded, converged)` where `converged == false` indicates an adversarial
/// `>32`-layer encoding chain so security callers can fail closed.
pub(crate) fn percent_decode_fixpoint_checked(input: &str) -> (String, bool) {
    let mut cur = input.to_string();
    for _ in 0..MAX_PERCENT_DECODE_PASSES {
        if !cur.contains('%') {
            return (cur, true);
        }
        let next = percent_decode_str(&cur);
        if next == cur {
            return (cur, true);
        }
        cur = next;
    }
    let converged = !cur.contains('%') || percent_decode_str(&cur) == cur;
    (cur, converged)
}

/// Percent-encode a query parameter value (RFC 3986 unreserved kept).
pub fn encode_query(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len() * 2);
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 0x0f) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_parsing_hardening() {
        assert!(parse_https("https://images.metmuseum.org/CRDImages/ep/original/DP-1.jpg").is_some());
        assert!(parse_https("http://images.metmuseum.org/x.jpg").is_none());
        assert!(parse_https("https://user@evil.com/x.jpg").is_none());
        assert!(parse_https("https://evil.com\\x").is_none());
        assert!(parse_https("https://evil.com/a/../b").is_none());
        assert!(parse_https("https:///nohost").is_none());
        assert!(parse_https("https://evil.com/a b").is_none());
        assert!(parse_https("https://evil.com:443/x").is_some());
        assert!(parse_https("https://evil.com:8443/x").is_none());
        assert!(parse_https("https://2130706433/pack.json").is_none());
        assert!(parse_https("https://0x7f000001/pack.json").is_none());
        assert!(parse_https("https://evil.com/a%2e%2eb").is_none());
        // Alternate IPv4 literal forms and query/fragment traversal variants.
        for bad in [
            "https://0177.0.0.1/x",
            "https://127.1/x",
            "https://127.0.1/x",
            "https://0x7f.0.0.1/x",
            "https://1.0x7f.0.1/x",
            "https://evil.com/a/..?x=1",
            "https://evil.com/a/..#x",
            "https://evil.com/%2e%2E/",
            "https://evil.com/.%2e/",
            "https://evil.com/a/%2e.",
            "https://evil.com/a/..%2f..%2fetc/passwd",
            "https://evil.com/a/..%5c..%5cetc",
            "https://evil.com/a/%2F..%2Fb",
        ] {
            assert!(parse_https(bad).is_none(), "expected reject: {bad}");
        }
    }

    #[test]
    fn host_allowlists() {
        assert!(is_catalog_asset_url("https://images-assets.nasa.gov/image/x/carina_nebula~orig.jpg"));
        assert!(is_catalog_asset_url("https://api.nga.gov/iiif/00007f61-4922-417b-8f27-893ea328206c/full/1920,/0/default.jpg"));
        assert!(is_catalog_asset_url("https://iip.smk.dk/iiif/jp2/abc.tif.jp2/full/1920,/0/default.jpg"));
        assert!(is_catalog_asset_url("https://iiif.wellcomecollection.org/image/V0041380/full/1920,/0/default.jpg"));
        assert!(is_catalog_asset_url("https://openaccess-cdn.clevelandart.org/1927.1984/1927.1984_print.jpg"));
        assert!(is_catalog_asset_url("https://images2.metmuseum.org/CRDImages/ep/original/DP-1.jpg"));
        assert!(is_catalog_url("builtin://aurora"));
        assert!(!is_catalog_url("builtin://../x"));
        assert!(!is_catalog_asset_url("https://images.pexels.com/photos/1.jpeg"));
        assert!(!is_catalog_asset_url("https://images.unsplash.com/photo-1.jpg"));
        assert!(is_byok_asset_url("https://cdn.pixabay.com/photo/2020/01/01/x.jpg"));
        assert!(is_pixabay_asset_url("https://cdn.pixabay.com/photo/2020/01/01/x.jpg"));
        assert!(is_pixabay_asset_url("https://pixabay.com/get/ed6a99fd0a76647_1280.jpg"));
        assert!(is_byok_asset_url("https://pixabay.com/get/ed6a99fd0a76647_1280.jpg"));
        assert!(!is_pixabay_asset_url("https://pixabay.com/photos/x-42/"));
        assert!(!is_pixabay_asset_url("https://pixabay.com/get/"));
        assert!(!is_pixabay_asset_url("https://pixabay.com.evil.com/get/x.jpg"));
        assert!(!is_pixabay_asset_url("http://pixabay.com/get/x.jpg"));
        assert!(is_api_url("https://api.artic.edu/api/v1/artworks/search"));
        assert!(is_api_url("https://collectionapi.metmuseum.org/public/collection/v1/objects/1"));
        assert!(is_alphacoders_asset_url("https://images8.alphacoders.com/123/123456.jpg"));
        assert!(is_alphacoders_asset_url("https://images12.alphacoders.com/123/thumb-800-123456.webp"));
        assert!(is_alphacoders_asset_url("https://mfiles.alphacoders.com/100/100.jpg"));
        assert!(!is_alphacoders_asset_url("https://images0.alphacoders.com/1.jpg"));
        assert!(!is_alphacoders_asset_url("https://images8.alphacoders.com.evil.com/1.jpg"));
        assert!(!is_alphacoders_asset_url("http://images8.alphacoders.com/1.jpg"));
        assert!(is_konachan_asset_url("https://konachan.net/image/abc/1.png"));
        assert!(is_konachan_asset_url("https://konachan.com/sample/abc/1.jpg"));
        assert!(!is_konachan_asset_url("https://evil.konachan.net/image/1.png"));
        assert!(is_polyhaven_asset_url("https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/x/jpg_pretty/10.jpg"));
        assert!(is_polyhaven_asset_url("https://cdn.polyhaven.com/asset_img/thumbs/x.png"));
        assert!(is_polyhaven_asset_url("https://cdn.polyhaven.org/asset_img/thumbs/x.png"));
        assert!(!is_polyhaven_asset_url("https://evil.polyhaven.org/x.jpg"));
        assert!(is_space_cdn_url("https://cdn.esawebb.org/archives/images/large/weic2623a.jpg"));
        assert!(is_space_cdn_url("https://cdn.esahubble.org/archives/images/wallpaper5/heic2615a.jpg"));
        assert!(is_space_cdn_url("https://cdn.eso.org/images/large/potw2649a.jpg"));
        assert!(!is_space_cdn_url("https://cdn.eso.org.evil.com/images/large/potw2649a.jpg"));
    }

    #[test]
    fn pack_tap_url_rejects_local_and_private() {
        assert!(validate_pack_tap_url("https://packs.example.org/rastra-pack.json"));
        assert!(!validate_pack_tap_url("https://localhost/pack.json"));
        assert!(!validate_pack_tap_url("https://127.0.0.1/pack.json"));
        assert!(!validate_pack_tap_url("https://192.168.1.5/pack.json"));
        assert!(!validate_pack_tap_url("http://packs.example.org/pack.json"));
        for bad in [
            "https://0177.0.0.1/pack.json",
            "https://127.1/pack.json",
            "https://sub.localhost/pack.json",
            "https://100.64.0.1/pack.json",
            "https://0.1.2.3/pack.json",
            "https://224.0.0.1/pack.json",
            "https://240.0.0.1/pack.json",
            "https://255.255.255.255/pack.json",
            "https://service.internal/pack.json",
            "https://host.local/pack.json",
        ] {
            assert!(!validate_pack_tap_url(bad), "expected reject: {bad}");
        }
    }

    #[test]
    fn url_redaction_masks_secret_query_parameters() {
        let redacted = redact_url_for_log(
            "https://pixabay.com/api/?key=pix_secret_123&q=space&image_type=photo&access_token=tok456",
        );
        assert!(!redacted.contains("pix_secret_123"), "{redacted}");
        assert!(!redacted.contains("tok456"), "{redacted}");
        assert!(redacted.contains("q=space"), "{redacted}");
        let encoded = redact_url_for_log(
            "https://pixabay.com/api/?%6bey=SECRET_PERCENT&%61uth=SECRET_AUTH&q=ok",
        );
        assert!(!encoded.contains("SECRET_PERCENT"), "{encoded}");
        assert!(!encoded.contains("SECRET_AUTH"), "{encoded}");
        assert!(encoded.contains("q=ok"), "{encoded}");
        assert_eq!(
            redact_url_for_log("https://images-assets.nasa.gov/image/x/x~orig.jpg"),
            "https://images-assets.nasa.gov/image/x/x~orig.jpg"
        );
        let extra = redact_url_for_log(
            "https://api.example.org/v1?key[]=ARR_SECRET&api-key=DASH_SECRET&keyword=nebula#access_token=FRAG_SECRET&ok=1",
        );
        assert!(!extra.contains("ARR_SECRET"), "{extra}");
        assert!(!extra.contains("DASH_SECRET"), "{extra}");
        assert!(!extra.contains("FRAG_SECRET"), "{extra}");
        assert!(extra.contains("keyword=nebula"), "{extra}");
        assert!(extra.contains("ok=1"), "{extra}");

        // Userinfo, semicolon delimiters, double percent-encoding, and signed cloud URLs.
        let hardened = redact_url_for_log(
            "https://alice:hunter2@r2.example.org/v2/manifest.json?q=ok;key=SEMI_SECRET&%256bey=DBL_SECRET&X-Amz-Signature=SIG_SECRET&X-Amz-Credential=CRED_SECRET#token=FRAG2",
        );
        for leaked in [
            "alice",
            "hunter2",
            "SEMI_SECRET",
            "DBL_SECRET",
            "SIG_SECRET",
            "CRED_SECRET",
            "FRAG2",
        ] {
            assert!(!hardened.contains(leaked), "leaked {leaked} in {hardened}");
        }
        assert!(hardened.contains("q=ok;"), "{hardened}");
        assert!(hardened.contains("https://[REDACTED]@r2.example.org"), "{hardened}");

        // Form-encoded space in param name (`key+=SECRET`), `http://` before `https://`, and uppercase schemes.
        let form_key = redact_url_for_log("https://api.example.org/?key+=FORM_SECRET&ok=1");
        assert!(!form_key.contains("FORM_SECRET"), "{form_key}");
        let mixed = redact_urls_in_text(
            "proxy http://alice:hunter2@proxy.local:8080/?key=HTTP_SECRET failed reaching HTTPS://bob:pw@wallhaven.cc/?apikey=HTTPS_SECRET",
        );
        for leaked in ["alice", "hunter2", "HTTP_SECRET", "bob", "pw", "HTTPS_SECRET"] {
            assert!(!mixed.contains(leaked), "leaked {leaked} in {mixed}");
        }
        // Double- and deeply-encoded path traversal is rejected (including L6+ and >32-layer fail-closed).
        assert!(parse_https("https://evil.com/a/%252e%252e/b").is_none());
        assert!(parse_https("https://evil.com/a/%25252525252e%25252525252e/b").is_none());
        let deep_key = format!("https://x.test/?%{}6bey=TOP_SECRET", "25".repeat(5));
        let red_deep = redact_url_for_log(&deep_key);
        assert!(!red_deep.contains("TOP_SECRET"), "{red_deep}");
        let huge_key = format!("https://x.test/?%{}6bey=HUGE_SECRET", "25".repeat(40));
        let red_huge = redact_url_for_log(&huge_key);
        assert!(!red_huge.contains("HUGE_SECRET"), "{red_huge}");

        // Parentheses in path, IPv6 brackets, unbalanced `)` before query, and outer wrappers.
        let with_parens = redact_urls_in_text("failed https://host/a(b)?apikey=PAREN_SEC x");
        assert!(!with_parens.contains("PAREN_SEC"), "{with_parens}");
        assert!(with_parens.contains("https://host/a(b)?apikey=[REDACTED] x"), "{with_parens}");

        let with_ipv6 = redact_urls_in_text("err http://[::1]/?key=IPV6_SEC done");
        assert!(!with_ipv6.contains("IPV6_SEC"), "{with_ipv6}");
        assert!(with_ipv6.contains("http://[::1]/?key=[REDACTED] done"), "{with_ipv6}");

        let with_unbalanced = redact_urls_in_text("err https://host/a)?apikey=UNBAL_SEC ok");
        assert!(!with_unbalanced.contains("UNBAL_SEC"), "{with_unbalanced}");

        let wrapped = redact_urls_in_text("(https://example.com/?key=WRAP_SEC) [https://example.com/?token=BRK_SEC]");
        assert!(!wrapped.contains("WRAP_SEC"), "{wrapped}");
        assert!(!wrapped.contains("BRK_SEC"), "{wrapped}");
        assert_eq!(
            wrapped,
            "(https://example.com/?key=[REDACTED]) [https://example.com/?token=[REDACTED]]"
        );
    }

    #[test]
    fn query_encoding() {
        assert_eq!(encode_query("carina nebula"), "carina%20nebula");
        assert_eq!(encode_query("a&b=c/d"), "a%26b%3Dc%2Fd");
    }
}
