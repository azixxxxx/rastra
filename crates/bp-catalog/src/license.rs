//! Strict license policy for the built-in catalog and optional BYOK sources.

/// Licenses allowed in the built-in `MIT` catalog.
pub const WHITELIST: [&str; 7] = [
    "Public Domain",
    "US-PD",
    "CC0-1.0",
    "CC-BY-4.0",
    "MIT",
    "BSD-3-Clause",
    "Apache-2.0",
];

/// Normalized license class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LicenseClass {
    /// One of the built-in whitelist licenses.
    BuiltinWhitelist,
    /// Pixabay Content License, only allowed for user BYOK connectors.
    PixabayByok,
    /// Wallhaven community media, only allowed for explicit opt-in unverified sources.
    WallhavenUnverified,
    /// Alpha Coders personal BYOK API key media, never allowed in built-in catalog.
    AlphaCodersByok,
    /// Konachan community media, only allowed for explicit opt-in unverified sources.
    KonachanUnverified,
}

/// Where an entry came from. BYOK classes are never accepted in the built-in index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Bundled or curated index entry.
    Builtin,
    /// User-supplied Pixabay API key.
    ByokPixabay,
    /// Off-by-default opt-in Wallhaven source.
    OptInWallhaven,
    /// User-supplied Alpha Coders API v4.0 key.
    ByokAlphaCoders,
    /// Off-by-default opt-in Konachan source.
    OptInKonachan,
}

/// True when `license` is exactly one of the seven whitelist strings (no whitespace tolerance).
pub fn is_license_allowed(license: &str) -> bool {
    WHITELIST.contains(&license)
}

/// Returns a human-readable rejection reason for disallowed licenses, or `None` when allowed.
pub fn license_rejection_reason(license: &str) -> Option<&'static str> {
    if is_license_allowed(license) {
        return None;
    }
    if license != license.trim() {
        return Some("License must be exact without leading/trailing whitespace");
    }
    let upper = license.to_ascii_uppercase();
    if upper.contains("SA") && upper.contains("CC") {
        return Some("ShareAlike licenses (CC-BY-SA / CC BY-NC-SA) are rejected");
    }
    if upper.contains("NC") {
        return Some("NonCommercial licenses are rejected");
    }
    if upper.contains("ND") {
        return Some("NoDerivatives licenses are rejected");
    }
    if upper.is_empty() {
        return Some("Empty license is rejected");
    }
    Some("License is not on the strict whitelist")
}

/// Resolve a license string to its class, or `None` when rejected.
pub fn classify_license(license: &str) -> Option<LicenseClass> {
    if is_license_allowed(license) {
        return Some(LicenseClass::BuiltinWhitelist);
    }
    match license {
        "Pixabay Content License" => Some(LicenseClass::PixabayByok),
        "Wallhaven Unverified" => Some(LicenseClass::WallhavenUnverified),
        "Alpha Coders Personal BYOK" => Some(LicenseClass::AlphaCodersByok),
        "Konachan Unverified" => Some(LicenseClass::KonachanUnverified),
        _ => None,
    }
}

/// Validate license for the given origin. Built-in entries accept only the whitelist.
pub fn license_allowed_for_origin(license: &str, origin: Origin) -> bool {
    matches!(
        (origin, classify_license(license)),
        (Origin::Builtin, Some(LicenseClass::BuiltinWhitelist))
            | (Origin::ByokPixabay, Some(LicenseClass::PixabayByok | LicenseClass::BuiltinWhitelist))
            | (
                Origin::ByokAlphaCoders,
                Some(LicenseClass::AlphaCodersByok | LicenseClass::BuiltinWhitelist)
            )
            | (
                Origin::OptInWallhaven,
                Some(
                    LicenseClass::WallhavenUnverified
                        | LicenseClass::KonachanUnverified
                        | LicenseClass::BuiltinWhitelist
                )
            )
            | (
                Origin::OptInKonachan,
                Some(LicenseClass::KonachanUnverified | LicenseClass::BuiltinWhitelist)
            )
    )
}

/// True when a source label or URL references Pexels or Unsplash (excluded from built-in catalog).
pub fn is_tos_excluded_source(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("pexels") || lower.contains("unsplash")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whitelist_is_exact() {
        for ok in ["Public Domain", "US-PD", "CC0-1.0", "CC-BY-4.0", "MIT", "BSD-3-Clause", "Apache-2.0"] {
            assert!(is_license_allowed(ok), "{ok}");
        }
        for bad in [
            "CC-BY-SA-4.0",
            "CC BY-NC-SA 4.0",
            "CC-BY-NC-4.0",
            "CC-BY-ND-4.0",
            "Proprietary",
            "All Rights Reserved",
            "",
            "cc0-1.0",
            "  MIT  ",
            "\nMIT\t",
        ] {
            assert!(!is_license_allowed(bad), "{bad}");
            assert!(license_rejection_reason(bad).is_some(), "{bad}");
        }
    }

    #[test]
    fn share_alike_and_nc_rejected_explicitly() {
        assert!(license_rejection_reason("CC-BY-SA-4.0").unwrap().contains("ShareAlike"));
        assert!(license_rejection_reason("CC BY-NC-SA 4.0").unwrap().contains("ShareAlike"));
        assert!(license_rejection_reason("CC-BY-NC-4.0").unwrap().contains("NonCommercial"));
    }

    #[test]
    fn byok_never_allowed_in_builtin() {
        assert!(!license_allowed_for_origin("Pixabay Content License", Origin::Builtin));
        assert!(!license_allowed_for_origin("Wallhaven Unverified", Origin::Builtin));
        assert!(!license_allowed_for_origin("Alpha Coders Personal BYOK", Origin::Builtin));
        assert!(!license_allowed_for_origin("Konachan Unverified", Origin::Builtin));
        assert!(license_allowed_for_origin("Pixabay Content License", Origin::ByokPixabay));
        assert!(!license_allowed_for_origin("Pixabay Content License", Origin::OptInWallhaven));
        assert!(license_allowed_for_origin("Wallhaven Unverified", Origin::OptInWallhaven));
        assert!(license_allowed_for_origin("Alpha Coders Personal BYOK", Origin::ByokAlphaCoders));
        assert!(!license_allowed_for_origin("Alpha Coders Personal BYOK", Origin::OptInKonachan));
        assert!(license_allowed_for_origin("Konachan Unverified", Origin::OptInKonachan));
        assert!(license_allowed_for_origin("Konachan Unverified", Origin::OptInWallhaven));
        assert!(!license_allowed_for_origin("CC-BY-SA-4.0", Origin::ByokPixabay));
        assert!(!license_allowed_for_origin("CC-BY-SA-4.0", Origin::ByokAlphaCoders));
    }

    #[test]
    fn pexels_and_unsplash_detected() {
        assert!(is_tos_excluded_source("https://images.pexels.com/x.jpg"));
        assert!(is_tos_excluded_source("Unsplash Featured"));
        assert!(!is_tos_excluded_source("NASA SVS"));
    }
}
