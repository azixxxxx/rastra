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

/// Single-pass HTML/XML named and numeric entity decoder (`&amp;`, `&lt;`, `&gt;`, `&quot;`,
/// `&apos;`, typographic entities, `&#NNN;`, `&#xHHH;`). Never double-unescapes and never
/// emits NUL or control characters.
pub fn decode_html_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(rel_semi) = bytes[i + 1..].iter().take(16).position(|&b| b == b';') {
                let entity = &input[i + 1..i + 1 + rel_semi];
                if let Some(decoded) = decode_html_entity(entity) {
                    out.push(decoded);
                    i += rel_semi + 2;
                    continue;
                }
            }
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn decode_html_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        "ndash" => Some('\u{2013}'),
        "mdash" => Some('\u{2014}'),
        "lsquo" => Some('\u{2018}'),
        "rsquo" => Some('\u{2019}'),
        "ldquo" => Some('\u{201c}'),
        "rdquo" => Some('\u{201d}'),
        "hellip" => Some('\u{2026}'),
        "copy" => Some('\u{00a9}'),
        "reg" => Some('\u{00ae}'),
        "trade" => Some('\u{2122}'),
        "deg" => Some('\u{00b0}'),
        "times" => Some('\u{00d7}'),
        _ => {
            let num = entity.strip_prefix('#')?;
            if num.is_empty() || num.len() > 8 {
                return None;
            }
            let code = if let Some(hex) = num.strip_prefix('x').or_else(|| num.strip_prefix('X')) {
                if hex.is_empty() {
                    return None;
                }
                u32::from_str_radix(hex, 16).ok()?
            } else {
                num.parse::<u32>().ok()?
            };
            if code == 0
                || (code < 0x20 && !matches!(code, 0x09 | 0x0a | 0x0d))
                || code == 0x7f
                || (0x80..=0x9f).contains(&code)
            {
                return None;
            }
            char::from_u32(code)
        }
    }
}

/// Strip HTML tags, decode HTML entities, strip C0/C1 control characters, and collapse whitespace
/// from API titles, credits, and attribution strings.
pub fn strip_html(input: &str) -> String {
    let mut no_tags = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => no_tags.push(c),
            _ => {}
        }
    }
    let decoded = decode_html_entities(&no_tags);
    let scrubbed: String = decoded
        .chars()
        .map(|c| if c.is_whitespace() || c.is_control() { ' ' } else { c })
        .collect();
    scrubbed.split_whitespace().collect::<Vec<_>>().join(" ")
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
        assert_eq!(
            strip_html("<i>ESA &amp; NASA&#8217;s &quot;Webb&quot;&nbsp;View&#x2014;OK</i>"),
            "ESA & NASA\u{2019}s \"Webb\" View\u{2014}OK"
        );
        assert_eq!(strip_html("Clean\u{001b}[2JTitle\u{0007}"), "Clean [2JTitle");
        assert_eq!(truncate_utf8("привет мир", 12), "привет");
    }
}
