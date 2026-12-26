//! URL hardening and per-source host allowlists.

/// Built-in catalog asset hosts (master images/videos and 480px thumbs).
pub const CATALOG_HOSTS: [&str; 18] = [
    "images-assets.nasa.gov",
    "svs.gsfc.nasa.gov",
    "cdn.esahubble.org",
    "esahubble.org",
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
pub const API_HOSTS: [&str; 7] = [
    "api.artic.edu",
    "collectionapi.metmuseum.org",
    "images-api.nasa.gov",
    "commons.wikimedia.org",
    "images-assets.nasa.gov",
    "svs.gsfc.nasa.gov",
    "www.artic.edu",
];

/// BYOK connector asset hosts.
pub const BYOK_HOSTS: [&str; 4] = ["cdn.pixabay.com", "w.wallhaven.cc", "th.wallhaven.cc", "wallhaven.cc"];

/// Parse an `https://` URL into `(host_lowercase, path_and_query)`.
/// Rejects control bytes, whitespace, userinfo `@`, backslashes, non-https, empty hosts, and `..` path segments.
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
    // Reject non-canonical numeric IPv4 literals (decimal integer or 0x hex) and IPv6 literals.
    if host.bytes().all(|b| b.is_ascii_digit())
        || host.to_ascii_lowercase().starts_with("0x")
        || host.contains(':')
    {
        return None;
    }
    let tail = &rest[end..];
    if tail.contains("/../") || tail.ends_with("/..") || tail.contains("%2e%2e") || tail.contains("%2E%2E") {
        return None;
    }
    Some((host.to_ascii_lowercase(), tail.to_string()))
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

/// True for a BYOK asset URL.
pub fn is_byok_asset_url(url: &str) -> bool {
    is_allowed_host(url, &BYOK_HOSTS)
}

/// Validate a user-supplied community pack tap URL: HTTPS, public host, no credentials.
pub fn validate_pack_tap_url(url: &str) -> bool {
    let Some((host, _)) = parse_https(url) else {
        return false;
    };
    if host == "localhost" || host.ends_with(".local") || host == "0.0.0.0" {
        return false;
    }
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        let local = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified()
            }
            std::net::IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
        if local {
            return false;
        }
    }
    true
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
        assert!(is_api_url("https://api.artic.edu/api/v1/artworks/search"));
        assert!(is_api_url("https://collectionapi.metmuseum.org/public/collection/v1/objects/1"));
    }

    #[test]
    fn pack_tap_url_rejects_local_and_private() {
        assert!(validate_pack_tap_url("https://packs.example.org/rastra-pack.json"));
        assert!(!validate_pack_tap_url("https://localhost/pack.json"));
        assert!(!validate_pack_tap_url("https://127.0.0.1/pack.json"));
        assert!(!validate_pack_tap_url("https://192.168.1.5/pack.json"));
        assert!(!validate_pack_tap_url("http://packs.example.org/pack.json"));
    }

    #[test]
    fn query_encoding() {
        assert_eq!(encode_query("carina nebula"), "carina%20nebula");
        assert_eq!(encode_query("a&b=c/d"), "a%26b%3Dc%2Fd");
    }
}
