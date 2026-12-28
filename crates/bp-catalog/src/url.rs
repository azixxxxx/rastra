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
    let lower = path.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return true;
    }
    for seg in path.split('/') {
        if seg == "." || seg == ".." || seg.contains('\\') {
            return true;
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

/// Strip credentials from query parameters (and fragment key=value pairs) before a URL is placed
/// into logs or errors. Masks `key`, `apikey`, `api_key`, `api-key`, `token`, `access_token`,
/// `sig`, `signature`, `secret`, `password`, `passwd`, and `auth` values (case-insensitive,
/// including `[]` array suffixes and percent-encoded names) with `[REDACTED]`.
pub fn redact_url_for_log(url: &str) -> String {
    let (without_frag, frag) = match url.split_once('#') {
        Some((u, f)) => (u, Some(f)),
        None => (url, None),
    };
    let (base, query) = match without_frag.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (without_frag, None),
    };
    if query.is_none() && frag.is_none_or(|f| !f.contains('=')) {
        return url.to_string();
    }
    let sensitive = |name: &str| -> bool {
        let decoded = percent_decode(name).to_ascii_lowercase();
        let trimmed = decoded.trim_end_matches("[]");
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
        ) || trimmed.contains("token")
            || trimmed.contains("secret")
            || trimmed.contains("passwd")
            || trimmed.contains("password")
            || trimmed.ends_with("key")
    };
    let redact_pairs = |pairs: &str, out: &mut String| {
        for (i, pair) in pairs.split('&').enumerate() {
            if i > 0 {
                out.push('&');
            }
            match pair.split_once('=') {
                Some((name, _)) if sensitive(name) => {
                    out.push_str(name);
                    out.push_str("=[REDACTED]");
                }
                _ => out.push_str(pair),
            }
        }
    };
    let mut out = String::with_capacity(url.len());
    out.push_str(base);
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

/// Percent-decode `%XX` escapes for query-parameter name matching (best effort).
fn percent_decode(input: &str) -> String {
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
    }

    #[test]
    fn query_encoding() {
        assert_eq!(encode_query("carina nebula"), "carina%20nebula");
        assert_eq!(encode_query("a&b=c/d"), "a%26b%3Dc%2Fd");
    }
}
