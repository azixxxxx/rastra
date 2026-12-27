//! Keyless and BYOK connectors for open content sources.
//! Every connector is pure Rust parsing over [`crate::fetcher::HttpFetcher`] payloads:
//! no network, no TLS, no external crates inside this crate.

pub mod aerials;
pub mod alphacoders;
pub mod artic;
pub mod byok;
pub mod konachan;
pub mod met;
pub mod nasa;
pub mod packtap;
pub mod polyhaven;
pub mod space_feeds;
pub mod wallhaven;
pub mod wikimedia;
pub mod workshop;

/// Normalized candidate produced by a connector before curation measures the master asset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Stable lowercase id.
    pub id: String,
    /// Human title.
    pub title: String,
    /// Source label.
    pub source: String,
    /// License string from the whitelist.
    pub license: String,
    /// Attribution text.
    pub attribution: String,
    /// Master asset URL.
    pub master_url: String,
    /// 480px thumbnail URL.
    pub thumb_url: String,
    /// `image` or `video`.
    pub kind: String,
    /// Reported width when known.
    pub width: Option<u32>,
    /// Reported height when known.
    pub height: Option<u32>,
}

/// Convert a title into a lowercase `[a-z0-9-]` slug capped at 48 characters.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for ch in input.chars() {
        let lower = ch.to_ascii_lowercase();
        if lower.is_ascii_alphanumeric() {
            out.push(lower);
            last_dash = false;
        } else if !last_dash && out.len() < 48 {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "item".to_string()
    } else {
        out
    }
}

/// Strip HTML tags and collapse whitespace from API attribution strings.
pub fn strip_html(input: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Truncate a string on a UTF-8 char boundary to at most `max` bytes.
pub fn truncate_utf8(input: &str, max: usize) -> String {
    if input.len() <= max {
        return input.to_string();
    }
    let mut end = max;
    while end > 0 && !input.is_char_boundary(end) {
        end -= 1;
    }
    input[..end].trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugify_and_html_helpers() {
        assert_eq!(slugify("Wheat Field with Cypresses!"), "wheat-field-with-cypresses");
        assert_eq!(slugify("   "), "item");
        assert_eq!(slugify("a---b"), "a-b");
        assert_eq!(strip_html("<a href=\"x\">NASA</a>,   ESA"), "NASA, ESA");
        assert_eq!(truncate_utf8("привет мир", 12), "привет");
    }
}
