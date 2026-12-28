//! ESA/Webb + ESA/Hubble + ESO observatory RSS 2.0 feeds (`CC-BY-4.0`, zero-key built-in).
//!
//! Includes a pure-Rust, zero-dependency, allocation-bounded RSS 2.0 XML parser (`<= 2 MiB`)
//! with safe single-pass entity unescaping, CDATA support, zero panics on malformed XML, strict
//! CDN host SSRF checks, and verbatim preservation of mandatory `CC-BY-4.0` credit lines.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::connectors::byok::ByokItem;
use crate::connectors::{strip_html, truncate_utf8};
use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher};
use crate::license::Origin;
use crate::url::{is_allowed_host, is_space_cdn_url, parse_https, SPACE_FEED_HOSTS};
use crate::{ContentRating, ExtraSourceKind, SourcePage};

/// ESA/Webb official RSS 2.0 images feed.
pub const ESA_WEBB_FEED_URL: &str = "https://esawebb.org/images/feed/";
/// ESA/Hubble official RSS 2.0 images feed.
pub const ESA_HUBBLE_FEED_URL: &str = "https://esahubble.org/images/feed/";
/// ESO official RSS 2.0 public images feed.
pub const ESO_FEED_URL: &str = "https://www.eso.org/public/images/feed/";
/// Whitelisted CC-BY-4.0 license tag shared across all three agencies.
pub const SPACE_LICENSE: &str = "CC-BY-4.0";
/// Descriptive User-Agent sent on RSS feed requests.
pub const USER_AGENT: &str = "Rastra/2.1 (+https://github.com/azixxxxx/rastra)";
/// Hard input size cap for RSS XML payloads (`2 MiB`).
pub const MAX_FEED_BYTES: usize = 2 * 1024 * 1024;
/// Default RSS feed cache TTL (`6h`).
pub const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(6 * 3600);

const MAX_RSS_ITEMS: usize = 256;
const SUMMARY_BYTES: usize = 400;
/// Hard scan window for a single XML open tag (`<item ...>` / `<enclosure ...>`).
const MAX_OPEN_TAG_BYTES: usize = 4096;

/// Supported observatory RSS 2.0 feeds (100% `CC-BY-4.0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpaceObservatory {
    /// European Space Agency / James Webb Space Telescope (`esawebb.org`).
    EsaWebb,
    /// European Space Agency / Hubble Space Telescope (`esahubble.org`).
    EsaHubble,
    /// European Southern Observatory (`www.eso.org`).
    Eso,
}

impl SpaceObservatory {
    /// All three supported observatories.
    pub const ALL: [Self; 3] = [Self::EsaWebb, Self::EsaHubble, Self::Eso];

    /// Stable lowercase identifier.
    pub fn id(self) -> &'static str {
        match self {
            Self::EsaWebb => "esawebb",
            Self::EsaHubble => "esahubble",
            Self::Eso => "eso",
        }
    }

    /// Display source label.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::EsaWebb => "ESA/Webb",
            Self::EsaHubble => "ESA/Hubble",
            Self::Eso => "ESO",
        }
    }

    /// Verified HTTPS RSS 2.0 feed URL.
    pub fn feed_url(self) -> &'static str {
        match self {
            Self::EsaWebb => ESA_WEBB_FEED_URL,
            Self::EsaHubble => ESA_HUBBLE_FEED_URL,
            Self::Eso => ESO_FEED_URL,
        }
    }

    /// Verified HTTPS web page host.
    pub fn page_host(self) -> &'static str {
        match self {
            Self::EsaWebb => "esawebb.org",
            Self::EsaHubble => "esahubble.org",
            Self::Eso => "www.eso.org",
        }
    }

    /// Verified HTTPS image CDN host.
    pub fn cdn_host(self) -> &'static str {
        match self {
            Self::EsaWebb => "cdn.esawebb.org",
            Self::EsaHubble => "cdn.esahubble.org",
            Self::Eso => "cdn.eso.org",
        }
    }

    /// Verified CDN path prefix preceding `{variant}/{image_id}.jpg`.
    pub fn cdn_prefix(self) -> &'static str {
        match self {
            Self::EsaWebb | Self::EsaHubble => "archives/images",
            Self::Eso => "images",
        }
    }

    /// Canonical image page path prefix on `page_host()`.
    pub fn page_prefix(self) -> &'static str {
        match self {
            Self::EsaWebb | Self::EsaHubble => "images",
            Self::Eso => "public/images",
        }
    }

    /// Mandatory verbatim CC-BY-4.0 agency credit line when no finer per-item credit is embedded.
    pub fn default_credit(self) -> &'static str {
        match self {
            Self::EsaWebb => "ESA/Webb, NASA & CSA",
            Self::EsaHubble => "ESA/Hubble & NASA",
            Self::Eso => "ESO",
        }
    }
}

/// Which Djangoplicity CDN variant to emit as [`ByokItem::master_url`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SpaceImageVariant {
    /// Full-resolution `large` master JPEG (4K–16K+, typically 1–24 MiB).
    #[default]
    Large,
    /// Crisp desktop `wallpaper5` JPEG (`2048x1536`, typically 500–700 KiB).
    Wallpaper5,
}

/// Raw RSS 2.0 `<item>` extracted by the pure-Rust XML parser.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RssRawItem {
    /// Unescaped `<title>`.
    pub title: String,
    /// Unescaped `<link>`.
    pub link: String,
    /// Unescaped `<guid>`.
    pub guid: String,
    /// Unescaped `<description>` (may contain HTML markup).
    pub description: String,
    /// Unescaped `<pubDate>`.
    pub pub_date: String,
    /// `<enclosure url="...">` value when present.
    pub enclosure_url: Option<String>,
    /// `<enclosure type="...">` value when present.
    pub enclosure_type: Option<String>,
    /// Explicit credit tag (`<media:credit>`, `<dc:creator>`, or `<author>`) when present.
    pub explicit_credit: Option<String>,
}

/// Parsed, SSRF-verified observatory image item with mandatory CC-BY-4.0 credit preserved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpaceFeedItem {
    /// Source observatory.
    pub observatory: SpaceObservatory,
    /// Verified Djangoplicity image identifier (for example `weic2623a`).
    pub image_id: String,
    /// Clean human title.
    pub title: String,
    /// Plain-text summary extracted from `<description>`.
    pub summary: String,
    /// Publication date string from `<pubDate>`.
    pub pub_date: String,
    /// Verified observatory detail page URL.
    pub page_url: String,
    /// Derived high-resolution `large` master URL on verified CDN host.
    pub large_url: String,
    /// Derived `wallpaper5` URL on verified CDN host.
    pub wallpaper5_url: String,
    /// Verified `screen` preview URL on verified CDN host.
    pub screen_url: String,
    /// Verbatim mandatory `CC-BY-4.0` credit line.
    pub credit: String,
}

impl SpaceFeedItem {
    /// Convert into a built-in `CC-BY-4.0` [`ByokItem`] using the requested master variant.
    pub fn to_byok_item(&self, variant: SpaceImageVariant) -> ByokItem {
        let master_url = match variant {
            SpaceImageVariant::Large => self.large_url.clone(),
            SpaceImageVariant::Wallpaper5 => self.wallpaper5_url.clone(),
        };
        ByokItem {
            rating: ContentRating::Sfw,
            id: format!("{}-{}", self.observatory.id(), self.image_id.to_ascii_lowercase()),
            title: self.title.clone(),
            master_url,
            thumb_url: self.screen_url.clone(),
            // RSS feeds do not report pixel dimensions; decoded on download.
            width: 0,
            height: 0,
            source: self.observatory.display_name().to_string(),
            page_url: self.page_url.clone(),
            license: SPACE_LICENSE.to_string(),
            attribution: self.credit.clone(),
            origin: Origin::Builtin,
        }
    }
}

/// Single-pass XML entity unescaper supporting `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&apos;`,
/// common typographic HTML entities, and decimal/hex numeric character references (`&#...;`).
/// Rejects C0/C1 control characters (except `\t`, `\n`, `\r`) and DEL, never double-unescapes,
/// and never panics on malformed or truncated entities.
pub fn unescape_xml(input: &str) -> String {
    crate::connectors::decode_html_entities(input)
}

/// Pure-Rust minimal RSS 2.0 XML parser bounded to [`MAX_FEED_BYTES`] (`2 MiB`).
/// Supports CDATA sections, XML comments, `<enclosure>` attributes in any order, and never
/// panics on malformed or truncated input.
pub fn parse_rss_items(xml_bytes: &[u8]) -> Result<Vec<RssRawItem>, CatalogError> {
    if xml_bytes.len() > MAX_FEED_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_FEED_BYTES as u64,
            got: xml_bytes.len() as u64,
        });
    }
    let text = std::str::from_utf8(xml_bytes)
        .map_err(|e| CatalogError::Invalid(format!("RSS XML invalid UTF-8: {e}")))?;

    let mut items = Vec::new();
    let bytes = text.as_bytes();
    let mut pos = 0;

    while pos < bytes.len() && items.len() < MAX_RSS_ITEMS {
        let Some(lt_rel) = bytes[pos..].iter().position(|&b| b == b'<') else {
            break;
        };
        pos += lt_rel;
        if text[pos..].starts_with("<!--") {
            match text[pos + 4..].find("-->") {
                Some(end) => pos += 4 + end + 3,
                None => break,
            }
            continue;
        }
        if text[pos..].starts_with("<![CDATA[") {
            match text[pos + 9..].find("]]>") {
                Some(end) => pos += 9 + end + 3,
                None => break,
            }
            continue;
        }
        if let Some(open_end) = match_open_tag(text, pos, "item") {
            // Self-closing `<item/>` has no body and must not scan to EOF for a closing tag.
            if text[pos..open_end].trim_end().ends_with("/>") {
                pos = open_end;
                continue;
            }
            let content_start = open_end;
            let (body, next_pos, closed) = find_closing_tag(text, content_start, "item");
            if closed {
                items.push(parse_single_item(body));
            }
            pos = next_pos;
        } else {
            pos += 1;
        }
    }

    Ok(items)
}

fn match_open_tag(text: &str, pos: usize, tag_name: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.get(pos) != Some(&b'<') {
        return None;
    }
    let name_start = pos + 1;
    let name_end = name_start.checked_add(tag_name.len())?;
    if name_end > bytes.len() {
        return None;
    }
    if !text
        .get(name_start..name_end)
        .is_some_and(|s| s.eq_ignore_ascii_case(tag_name))
    {
        return None;
    }
    let delim = *bytes.get(name_end)?;
    if delim != b'>' && !delim.is_ascii_whitespace() && delim != b'/' {
        return None;
    }
    // Scan to closing `>`, respecting quoted attribute values. Bounded to
    // MAX_OPEN_TAG_BYTES and aborted at an unquoted `<` so malformed `<item ` runs stay O(1).
    let limit = bytes.len().min(name_end.saturating_add(MAX_OPEN_TAG_BYTES));
    let mut i = name_end;
    let mut quote: Option<u8> = None;
    while i < limit {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i + 1),
            None if b == b'<' => return None,
            None => {}
        }
        i += 1;
    }
    None
}

fn find_closing_tag<'a>(text: &'a str, start: usize, tag_name: &str) -> (&'a str, usize, bool) {
    let bytes = text.as_bytes();
    let mut i = start;
    while i < bytes.len() {
        let Some(rel) = bytes[i..].iter().position(|&b| b == b'<') else {
            return (&text[start..], bytes.len(), false);
        };
        i += rel;
        if text[i..].starts_with("<!--") {
            match text[i + 4..].find("-->") {
                Some(end) => {
                    i += 4 + end + 3;
                    continue;
                }
                None => return (&text[start..], bytes.len(), false),
            }
        }
        if text[i..].starts_with("<![CDATA[") {
            match text[i + 9..].find("]]>") {
                Some(end) => {
                    i += 9 + end + 3;
                    continue;
                }
                None => return (&text[start..], bytes.len(), false),
            }
        }
        if bytes.get(i + 1) == Some(&b'/') {
            let name_start = i + 2;
            let Some(name_end) = name_start.checked_add(tag_name.len()) else {
                i += 1;
                continue;
            };
            if name_end <= bytes.len()
                && text
                    .get(name_start..name_end)
                    .is_some_and(|s| s.eq_ignore_ascii_case(tag_name))
            {
                let mut j = name_end;
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'>') {
                    return (&text[start..i], j + 1, true);
                }
            }
        }
        i += 1;
    }
    (&text[start..], bytes.len(), false)
}

fn extract_tag_text(item_xml: &str, tag_name: &str) -> Option<String> {
    let bytes = item_xml.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        let rel = bytes[pos..].iter().position(|&b| b == b'<')?;
        pos += rel;
        if item_xml[pos..].starts_with("<!--") {
            let end = item_xml[pos + 4..].find("-->")?;
            pos += 4 + end + 3;
            continue;
        }
        if item_xml[pos..].starts_with("<![CDATA[") {
            let end = item_xml[pos + 9..].find("]]>")?;
            pos += 9 + end + 3;
            continue;
        }
        if let Some(open_end) = match_open_tag(item_xml, pos, tag_name) {
            // Self-closing tag `<tag />` has empty text content.
            let open_slice = &item_xml[pos..open_end];
            if open_slice.trim_end().ends_with("/>") {
                return Some(String::new());
            }
            let (raw_body, _, closed) = find_closing_tag(item_xml, open_end, tag_name);
            if !closed {
                return None;
            }
            return Some(decode_xml_node_text(raw_body));
        }
        pos += 1;
    }
    None
}

fn decode_xml_node_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while !rest.is_empty() {
        if let Some(cdata_pos) = rest.find("<![CDATA[") {
            out.push_str(&unescape_xml(&rest[..cdata_pos]));
            let after_open = &rest[cdata_pos + 9..];
            if let Some(close_pos) = after_open.find("]]>") {
                out.push_str(&after_open[..close_pos]);
                rest = &after_open[close_pos + 3..];
            } else {
                // Unclosed CDATA: keep literal remainder without panicking.
                out.push_str(after_open);
                break;
            }
        } else {
            out.push_str(&unescape_xml(rest));
            break;
        }
    }
    out.trim().to_string()
}

fn extract_enclosure_attrs(item_xml: &str) -> (Option<String>, Option<String>) {
    let bytes = item_xml.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        let Some(rel) = bytes[pos..].iter().position(|&b| b == b'<') else {
            break;
        };
        pos += rel;
        if item_xml[pos..].starts_with("<!--") {
            match item_xml[pos + 4..].find("-->") {
                Some(end) => pos += 4 + end + 3,
                None => break,
            }
            continue;
        }
        if item_xml[pos..].starts_with("<![CDATA[") {
            match item_xml[pos + 9..].find("]]>") {
                Some(end) => pos += 9 + end + 3,
                None => break,
            }
            continue;
        }
        if let Some(open_end) = match_open_tag(item_xml, pos, "enclosure") {
            let tag_str = &item_xml[pos..open_end];
            let url = parse_xml_attr(tag_str, "url");
            let mime = parse_xml_attr(tag_str, "type");
            return (url, mime);
        }
        pos += 1;
    }
    (None, None)
}

fn parse_xml_attr(tag: &str, attr_name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let mut i = 1; // skip '<'
    // Skip tag name.
    while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'>' && bytes[i] != b'/'
    {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b'>' {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'>'
        {
            i += 1;
        }
        let name = &tag[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let Some(&q) = bytes.get(i) else {
            break;
        };
        if q != b'"' && q != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != q {
            i += 1;
        }
        let val = &tag[val_start..i];
        if i < bytes.len() {
            i += 1;
        }
        if name.eq_ignore_ascii_case(attr_name) {
            return Some(unescape_xml(val).trim().to_string());
        }
    }
    None
}

fn parse_single_item(item_xml: &str) -> RssRawItem {
    let (enclosure_url, enclosure_type) = extract_enclosure_attrs(item_xml);
    let explicit_credit = extract_tag_text(item_xml, "media:credit")
        .or_else(|| extract_tag_text(item_xml, "dc:creator"))
        .or_else(|| extract_tag_text(item_xml, "author"))
        .map(|s| strip_html(&s))
        .filter(|s| !s.is_empty());

    RssRawItem {
        title: extract_tag_text(item_xml, "title").unwrap_or_default(),
        link: extract_tag_text(item_xml, "link").unwrap_or_default(),
        guid: extract_tag_text(item_xml, "guid").unwrap_or_default(),
        description: extract_tag_text(item_xml, "description").unwrap_or_default(),
        pub_date: extract_tag_text(item_xml, "pubDate").unwrap_or_default(),
        enclosure_url,
        enclosure_type,
        explicit_credit,
    }
}

/// Result of screening observatory metadata before admission to the feed cache.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpaceImageClass {
    /// Eligible for the astrophotography feed.
    Photo,
    /// Non-photo marker or insufficient evidence for a secondary release image.
    Reject(&'static str),
}

// Pad word boundaries so "graph" cannot match "photographed" or "spectrograph".
// Strips zero-width/soft-hyphen/combining format chars and folds fullwidth ASCII so
// `dia\u{200b}gram`, `mir\u{00ad}ror`, and `ｃｈａｒｔ` cannot bypass classification.
fn space_words(text: &str) -> String {
    let mut words = String::from(" ");
    for c in text.chars() {
        if crate::connectors::byok::is_ignorable_obfuscation_char(c) {
            continue;
        }
        let folded = if (0xFF01..=0xFF5E).contains(&(c as u32)) {
            char::from_u32(c as u32 - 0xFEE0).unwrap_or(c)
        } else {
            c
        };
        if matches!(folded, '\'' | '’' | '‘' | 'ʼ' | '＇') {
            words.push('\'');
        } else if folded.is_alphanumeric() {
            words.push(folded.to_ascii_lowercase());
        } else if !words.ends_with(' ') {
            words.push(' ');
        }
    }
    words.push(' ');
    words
}

const SPACE_REJECT_ID_PREFIXES: [&str; 6] = ["ann", "sci", "iaup", "poster", "logo", "opo"];
const SPACE_REJECT_ID_SUBSTRINGS: [&str; 11] = [
    "chart",
    "banner",
    "greeting",
    "career",
    "calendar",
    "map",
    "diagram",
    "workshop",
    "spectrum",
    "newsletter",
    "mirror",
];

/// Positive celestial astrophotography cues required on every admitted space image.
const SPACE_POSITIVE_PHOTO_CUES: [&str; 42] = [
    "nebula",
    "galaxy",
    "galaxies",
    "star",
    "stars",
    "cluster",
    "supernova",
    "remnant",
    "planet",
    "jupiter",
    "saturn",
    "uranus",
    "neptune",
    "mars",
    "comet",
    "asteroid",
    "aurora",
    "milky way",
    "cosmic",
    "pillars",
    "globule",
    "protostar",
    "protostars",
    "nircam",
    "miri",
    "wfc3",
    "deep field",
    "cosmos",
    "filament",
    "quasar",
    "pulsar",
    "exoplanet",
    "cassiopeia",
    "carina",
    "orion",
    "andromeda",
    "dust",
    "starbirth",
    "nebulae",
    "stellar",
    "planetary",
    "galactic",
];

fn contains_space_term(haystack: &str, raw_term: &str) -> bool {
    let norm = space_words(raw_term);
    let trimmed = norm.trim();
    if trimmed.is_empty() {
        return false;
    }
    let exact = format!(" {trimmed} ");
    if haystack.contains(&exact) {
        return true;
    }
    let poss_s = format!(" {trimmed}'s ");
    if haystack.contains(&poss_s) {
        return true;
    }
    let poss_pl = format!(" {trimmed}' ");
    haystack.contains(&poss_pl)
}

/// Returns `true` when an observatory `image_id` matches a known non-photo technical/promo ID.
pub fn is_rejected_space_image_id(image_id: &str) -> bool {
    let id = image_id.to_ascii_lowercase();
    SPACE_REJECT_ID_PREFIXES.iter().any(|p| id.starts_with(p))
        || SPACE_REJECT_ID_SUBSTRINGS.iter().any(|s| id.contains(s))
}

/// Screen an image ID, title and the opening of its RSS description.
/// Rejects non-photo IDs, hardware/maintenance/promo/diagram/chart items, and requires at least
/// one positive celestial astrophotography cue on every admitted item.
pub fn classify_space_image(image_id: &str, title: &str, summary: &str) -> SpaceImageClass {
    use SpaceImageClass::{Photo, Reject};
    if is_rejected_space_image_id(image_id) {
        return Reject("technical image id");
    }

    let title_words = space_words(title);
    let summary_raw = if summary.len() <= SUMMARY_BYTES {
        space_words(summary)
    } else {
        space_words(&truncate_utf8(summary, SUMMARY_BYTES))
    };
    // Preserve gravitational-lensing idiom ("house of mirrors") while rejecting VLT mirror hardware.
    let title_clean = title_words.replace(" house of mirrors ", " gravitational lens ");
    let summary_clean = summary_raw.replace(" house of mirrors ", " gravitational lens ");

    // Constellation star charts (`eso2616e`) and chemical-composition graphs (`eso2616c`) carry
    // those phrases in the title, whereas genuine telescope sky photos (`potm2611a`, `eso2616a`,
    // `eso2616d`) mention the host constellation or chemical composition in the body summary.
    for title_only_term in ["constellation", "constellations", "chemical composition"] {
        if contains_space_term(&title_clean, title_only_term) {
            return Reject(title_only_term);
        }
    }

    let contains = |term: &str| {
        contains_space_term(&title_clean, term) || contains_space_term(&summary_clean, term)
    };
    // "spectrum" also covers MIRI, transmission and emission spectra.
    for term in [
        "spectrum",
        "spectra",
        "spectroscopy",
        "spectral",
        "nirspec",
        "transit depth",
        "ppm",
        "light curve",
        "light curves",
        "lightcurve",
        "wavelength",
        "wavelengths",
        "spectral plot",
        "fingerprints of",
        "graph",
        "graphs",
        "chart",
        "charts",
        "diagram",
        "diagrams",
        "infographic",
        "infographics",
        "schematic",
        "schematics",
        "histogram",
        "histograms",
        "plot",
        "plots",
        "plot of",
        "data plot",
        "data visualization",
        "white paper",
        "constellation map",
        "constellation chart",
        "constellation diagram",
        "star map",
        "star chart",
        "sky map",
        "sky chart",
        "finder chart",
        "map",
        "maps",
        "location of",
        "ecliptic",
        "in context",
        "compass",
        "scale bar",
        "cross section",
        "blueprint",
        "flowchart",
        "timeline",
        "orbit diagram",
        "trajectory",
        "annotated",
        "labelled",
        "labeled",
        "comparison",
        "engineer",
        "engineers",
        "engineering",
        "technician",
        "technicians",
        "mirror",
        "mirrors",
        "ut4",
        "re-installing",
        "reinstalling",
        "protective cover",
        "entering the dome",
        "analysis",
        "calendar",
        "calendars",
        "cover page",
        "newsletter",
        "newsletters",
        "workshop",
        "workshops",
        "seasons greetings",
        "greetings",
        "careers",
        "career",
        "banner",
        "banners",
        "artist",
        "artists",
        "artist's impression",
        "artist impression",
        "artists impression",
        "artist's concept",
        "artist concept",
        "artists concept",
        "artist's rendering",
        "artist rendering",
        "concept",
        "concepts",
        "concept art",
        "impression",
        "rendering",
        "renderings",
        "illustration",
        "illustrations",
        "simulation",
        "simulations",
        "headshot",
        "portrait",
        "portraits",
        "selfie",
        "staff photo",
        "group photo",
        "logo",
        "emblem",
        "seal",
        "poster",
        "posters",
        "cleanroom",
        "award",
        "awards",
        "prize",
        "exhibition",
        "planetarium",
        "book",
        "report",
        "press release",
        "press conference",
        "conference",
        "meeting",
        "telescope hardware",
    ] {
        if contains(term) {
            return Reject(term);
        }
    }

    if !SPACE_POSITIVE_PHOTO_CUES.iter().any(|cue| contains(cue)) {
        return Reject("missing celestial astrophotography cue");
    }
    Photo
}

/// Parse an observatory's RSS 2.0 XML feed into SSRF-verified [`SpaceFeedItem`] entries with
/// derived 4K `large` and `wallpaper5` URLs and verbatim `CC-BY-4.0` credit lines.
pub fn parse_observatory_feed(
    observatory: SpaceObservatory,
    xml_bytes: &[u8],
) -> Result<Vec<SpaceFeedItem>, CatalogError> {
    let raw_items = parse_rss_items(xml_bytes)?;
    let mut out = Vec::new();
    let cdn_host = observatory.cdn_host();
    let page_host = observatory.page_host();

    for raw in raw_items {
        // If an enclosure is present, strictly verify its host matches this observatory's CDN.
        let verified_enclosure = match &raw.enclosure_url {
            Some(url) => {
                if !is_allowed_host(url, &[cdn_host]) || !is_space_cdn_url(url) {
                    continue;
                }
                if let Some(mime) = &raw.enclosure_type {
                    if !mime.is_empty() && !mime.to_ascii_lowercase().starts_with("image/") {
                        continue;
                    }
                }
                Some(url.as_str())
            }
            None => None,
        };

        let verified_link = if is_allowed_host(&raw.link, &[page_host]) {
            Some(raw.link.as_str())
        } else if is_allowed_host(&raw.guid, &[page_host]) {
            Some(raw.guid.as_str())
        } else {
            None
        };

        let image_id = verified_enclosure
            .and_then(extract_id_from_cdn_url)
            .or_else(|| verified_link.and_then(extract_id_from_page_url));
        let Some(image_id) = image_id else {
            continue;
        };

        if out
            .iter()
            .any(|existing: &SpaceFeedItem| existing.image_id.eq_ignore_ascii_case(&image_id))
        {
            continue;
        }

        let clean_title = strip_html(&raw.title);
        let summary = truncate_utf8(&strip_html(&raw.description), SUMMARY_BYTES);
        if classify_space_image(&image_id, &clean_title, &summary) != SpaceImageClass::Photo {
            continue;
        }

        let prefix = observatory.cdn_prefix();
        let large_url = format!("https://{cdn_host}/{prefix}/large/{image_id}.jpg");
        let wallpaper5_url = format!("https://{cdn_host}/{prefix}/wallpaper5/{image_id}.jpg");
        // Never reuse a `/large/` or `/original/` enclosure as the preview URL.
        let screen_url = verified_enclosure
            .filter(|u| {
                parse_https(u).is_some_and(|(_, tail)| {
                    let path = tail.split(['?', '#']).next().unwrap_or("");
                    path.contains("/screen/")
                })
            })
            .map(str::to_owned)
            .unwrap_or_else(|| format!("https://{cdn_host}/{prefix}/screen/{image_id}.jpg"));
        if !is_space_cdn_url(&large_url)
            || !is_space_cdn_url(&wallpaper5_url)
            || !is_space_cdn_url(&screen_url)
        {
            continue;
        }

        let page_url = verified_link
            .map(str::to_owned)
            .unwrap_or_else(|| {
                format!(
                    "https://{page_host}/{}/{image_id}/",
                    observatory.page_prefix()
                )
            });

        let title = if clean_title.is_empty() {
            format!("{} {image_id}", observatory.display_name())
        } else {
            truncate_utf8(&clean_title, 180)
        };
        let credit = extract_verbatim_credit(observatory, &raw);

        out.push(SpaceFeedItem {
            observatory,
            image_id,
            title,
            summary,
            pub_date: truncate_utf8(&strip_html(&raw.pub_date), 64),
            page_url,
            large_url,
            wallpaper5_url,
            screen_url,
            credit,
        });
    }

    Ok(out)
}

fn is_valid_image_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn extract_id_from_cdn_url(url: &str) -> Option<String> {
    let (_, tail) = parse_https(url)?;
    let path = tail.split(['?', '#']).next().unwrap_or("");
    let file = path.rsplit('/').find(|s| !s.is_empty())?;
    let (stem, ext) = file.rsplit_once('.')?;
    if !matches!(ext.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png") {
        return None;
    }
    if is_valid_image_id(stem) {
        Some(stem.to_string())
    } else {
        None
    }
}

fn extract_id_from_page_url(url: &str) -> Option<String> {
    let (_, tail) = parse_https(url)?;
    let path = tail.split(['?', '#']).next().unwrap_or("");
    let last = path.rsplit('/').find(|s| !s.is_empty())?;
    if is_valid_image_id(last) {
        Some(last.to_string())
    } else {
        None
    }
}

fn extract_verbatim_credit(observatory: SpaceObservatory, raw: &RssRawItem) -> String {
    if let Some(explicit) = &raw.explicit_credit {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return truncate_utf8(trimmed, 240);
        }
    }
    let normalized = raw
        .description
        .replace("</p>", "\n")
        .replace("</P>", "\n")
        .replace("<br>", "\n")
        .replace("<br/>", "\n")
        .replace("<br />", "\n")
        .replace("</div>", "\n");
    for line in normalized.lines() {
        let plain = strip_html(line);
        if let Some(candidate) = extract_credit_after_marker(&plain) {
            return truncate_utf8(candidate, 240);
        }
    }
    observatory.default_credit().to_string()
}

fn extract_credit_after_marker(plain: &str) -> Option<&str> {
    let bytes = plain.as_bytes();
    for i in 0..bytes.len() {
        // Only ASCII alphabetic starts can match "credit"/"credits" and are guaranteed UTF-8 boundaries.
        if !bytes[i].is_ascii_alphabetic() {
            continue;
        }
        // Require start of string or non-alphanumeric boundary before "credit".
        if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            continue;
        }
        let after_idx = if bytes.len() - i >= 7 && bytes[i..i + 7].eq_ignore_ascii_case(b"credits")
        {
            i + 7
        } else if bytes.len() - i >= 6 && bytes[i..i + 6].eq_ignore_ascii_case(b"credit") {
            i + 6
        } else {
            continue;
        };
        let after_ws = plain[after_idx..].trim_start();
        if let Some(after_colon) = after_ws.strip_prefix(':') {
            let candidate = after_colon.trim().trim_end_matches('.');
            if !candidate.is_empty() {
                return Some(candidate);
            }
        }
    }
    None
}

struct CachedFeed {
    fetched_at: Instant,
    items: Vec<SpaceFeedItem>,
}

/// Caching-friendly client for ESA/Webb, ESA/Hubble, and ESO RSS 2.0 feeds (`CC-BY-4.0`).
#[derive(Default)]
pub struct SpaceFeedsClient {
    cache_ttl: Option<Duration>,
    feeds: BTreeMap<SpaceObservatory, CachedFeed>,
}

impl std::fmt::Debug for SpaceFeedsClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpaceFeedsClient")
            .field("cache_ttl", &self.ttl())
            .field("cached_observatories", &self.feeds.len())
            .finish()
    }
}

impl SpaceFeedsClient {
    /// Create a client with the default 6-hour RSS feed cache TTL.
    pub fn new() -> Self {
        Self::default()
    }

    /// Configure a custom cache TTL.
    pub fn with_cache_ttl(mut self, ttl: Duration) -> Self {
        self.cache_ttl = Some(ttl);
        self
    }

    fn ttl(&self) -> Duration {
        self.cache_ttl.unwrap_or(DEFAULT_CACHE_TTL)
    }

    /// Clear all cached feeds.
    pub fn clear_cache(&mut self) {
        self.feeds.clear();
    }

    /// Fetch (or return cached) items for a single observatory feed.
    pub fn fetch_observatory(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        observatory: SpaceObservatory,
    ) -> Result<Vec<SpaceFeedItem>, CatalogError> {
        let now = Instant::now();
        if let Some(entry) = self.feeds.get(&observatory) {
            if now.duration_since(entry.fetched_at) < self.ttl() {
                return Ok(entry.items.clone());
            }
        }
        let url = observatory.feed_url();
        if !is_allowed_host(url, &SPACE_FEED_HOSTS) {
            return Err(CatalogError::Url(
                "Space feeds: URL rejected by host allowlist".into(),
            ));
        }
        let req = FetchRequest::get(url, MAX_FEED_BYTES as u64)
            .with_header("User-Agent", USER_AGENT)
            .with_header("Accept", "application/rss+xml, application/xml, text/xml");
        let resp = fetcher.fetch(&req)?;
        if resp.status != 200 {
            return Err(CatalogError::Fetch(format!(
                "{} feed: HTTP {}",
                observatory.display_name(),
                resp.status
            )));
        }
        if !resp.final_url.is_empty() && !is_allowed_host(&resp.final_url, &[observatory.page_host()]) {
            return Err(CatalogError::Url(format!(
                "{} feed: redirect host rejected by allowlist",
                observatory.display_name()
            )));
        }
        let items = parse_observatory_feed(observatory, &resp.body)?;
        self.feeds.insert(
            observatory,
            CachedFeed { fetched_at: now, items: items.clone() },
        );
        Ok(items)
    }

    /// Fetch and interleave the selected observatories, filter by optional keyword query,
    /// and paginate into a unified [`SourcePage`].
    pub fn fetch_page(
        &mut self,
        fetcher: &mut dyn HttpFetcher,
        observatories: &[SpaceObservatory],
        query: &str,
        page: u16,
        per_page: u16,
        variant: SpaceImageVariant,
    ) -> Result<SourcePage, CatalogError> {
        let selected = if observatories.is_empty() {
            &SpaceObservatory::ALL[..]
        } else {
            observatories
        };

        let mut per_obs = Vec::with_capacity(selected.len());
        let mut last_err: Option<CatalogError> = None;
        let mut succeeded = 0usize;
        for &obs in selected {
            match self.fetch_observatory(fetcher, obs) {
                Ok(items) => {
                    succeeded += 1;
                    per_obs.push(items);
                }
                Err(err) => last_err = Some(err),
            }
        }
        if succeeded == 0 {
            return Err(last_err.unwrap_or_else(|| {
                CatalogError::Fetch("Space feeds: no observatory feed succeeded".into())
            }));
        }

        // Round-robin interleave so page 1 represents Webb, Hubble, and ESO together.
        let max_len = per_obs.iter().map(Vec::len).max().unwrap_or(0);
        let mut merged = Vec::new();
        for idx in 0..max_len {
            for list in &per_obs {
                if let Some(item) = list.get(idx) {
                    merged.push(item.clone());
                }
            }
        }

        let terms: Vec<String> = query
            .split_whitespace()
            .map(|t| t.to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        let filtered: Vec<SpaceFeedItem> = if terms.is_empty() {
            merged
        } else {
            merged
                .into_iter()
                .filter(|item| {
                    let haystack = format!(
                        "{} {} {} {} {}",
                        item.title,
                        item.summary,
                        item.image_id,
                        item.observatory.display_name(),
                        item.credit
                    )
                    .to_ascii_lowercase();
                    terms.iter().all(|t| haystack.contains(t))
                })
                .collect()
        };

        let total = filtered.len() as u64;
        let page_num = page.max(1);
        let limit = per_page.clamp(1, 100) as usize;
        let start = (page_num as usize).saturating_sub(1).saturating_mul(limit);
        if start >= filtered.len() {
            return Ok(SourcePage {
                source: ExtraSourceKind::SpaceFeeds,
                items: Vec::new(),
                page: page_num,
                has_more: false,
                total: Some(total),
            });
        }
        let end = start.saturating_add(limit).min(filtered.len());
        let has_more = end < filtered.len();
        let items = filtered[start..end]
            .iter()
            .map(|item| item.to_byok_item(variant))
            .collect();

        Ok(SourcePage {
            source: ExtraSourceKind::SpaceFeeds,
            items,
            page: page_num,
            has_more,
            total: Some(total),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;
    use SpaceImageClass::{Photo, Reject};

    #[test]
    fn rejects_reported_graphics_and_normalizes_punctuation() {
        for title in [
            "Aries / Pisces / Ecliptic constellation map",
            "Fingerprints of Massive Stars (NIRSpec)",
            "Hebe's Stars in Context",
            "Transit depth [ppm] / Wavelength [micron]",
            "Hebe’s Stars in Context",
            "Artist’s impression of a planet",
            "Artist\u{02bc}s impression of a planet",
            "Light‑curve of a star",
            "SCALE—BAR",
            "MIRI spectrum",
            "Transit depth",
            "Annotated telescope view",
            "Constellation map",
            "NIRSpec",
            "Fingerprints of stars",
            "Wavelength [micron]",
            "Planet [ppm]",
            "Star map of Orion",
            "Star chart of the Southern Sky",
            "Artist concept of a space station",
            "Artist's concept of an exoplanet",
            "White paper on star formation",
            "Headshot of mission scientist",
            "ESA logo",
            "Mission poster 2026",
            "Emission spectra plots",
            "Orbit diagram of Comet Halley",
            "Cross-section of mirror assembly",
        ] {
            assert!(
                matches!(classify_space_image("potw1", title, ""), Reject(_)),
                "{title}"
            );
            assert!(
                matches!(classify_space_image("weic1a", "Galaxy", title), Reject(_)),
                "{title}"
            );
        }
        assert!(matches!(
            classify_space_image("weic12b", "Observatory staff photo", ""),
            Reject(_)
        ));
        assert!(matches!(
            classify_space_image("weic12b", "Observatory building", ""),
            Reject(_)
        ));
        for id in [
            "ANN123",
            "iaup99",
            "heic-chart-a",
            "poster1",
            "logo12",
            "opo123",
        ] {
            assert!(
                matches!(classify_space_image(id, "Nebula", ""), Reject(_)),
                "{id}"
            );
        }
    }

    #[test]
    fn keeps_photos_and_requires_positive_celestial_cue_for_all_items() {
        for (title, summary) in [
            ("Horsehead Nebula in Orion", "Located in the constellation Orion"),
            ("Webb deep field", ""),
            ("Infrared galaxy image of M51", ""),
            ("Carina Nebula captured by Webb", ""),
            ("Galaxy photographed with a spectrograph", ""),
            ("Close‑up of spiral galaxy M51", ""),
        ] {
            assert_eq!(
                classify_space_image("weic23b", title, summary),
                Photo,
                "{title}"
            );
        }
        for id in [
            "potw22c", "potm99z", "weic12a", "heic99a", "eso10a", "eso1234",
        ] {
            assert!(
                matches!(classify_space_image(id, "M51", ""), Reject(_)),
                "items without celestial photo cue must be rejected: {id}"
            );
            assert_eq!(classify_space_image(id, "M51 spiral galaxy", ""), Photo);
        }
        for id in ["WEIC12B", "heic12c", "eso123z"] {
            assert!(matches!(
                classify_space_image(id, "M51", "A telescope view"),
                Reject(_)
            ));
            assert_eq!(classify_space_image(id, "M51", "Spiral galaxy view"), Photo);
            assert!(matches!(
                classify_space_image(id, "M51", "Galaxy with compass"),
                Reject(_)
            ));
        }
    }

    #[test]
    fn rejects_all_v232_live_rss_junk_and_admits_verified_deep_space_photos() {
        // All 9 real junk leaks inspected on esawebb.org, esahubble.org, and eso.org must be rejected.
        let real_junk = [
            ("ST-ECF-Newsletters-Banner", "ST-ECF Newsletters", ""),
            (
                "Seasons_Greetings_2026-landscape-EN",
                "Seasons Greetings 2026",
                "The European Southern Observatory wishes you happy holidays!",
            ),
            (
                "engineering_careers",
                "Engineering careers",
                "We regularly recruit experienced engineers in different fields.",
            ),
            (
                "sci26008a",
                "Cover page of the 2027 ESA/Hubble and ESA/Webb calendar",
                "This is the cover page for the 2027 ESA/Hubble and ESA/Webb Calendar.",
            ),
            ("sci26005", "Rocky Worlds DDT Workshop", ""),
            (
                "sci26009a",
                "Neptune TOI-1130 b Analysis",
                "Combined analysis of CHEOPS, TESS, JWST/NIRISS and JWST/NIRSPEC data.",
            ),
            (
                "potw2652a",
                "Rise and shine",
                "The main mirror of Yepun, the fourth Unit Telescope of ESO's VLT, is coming back home.",
            ),
            (
                "potw2652b",
                "Mirror image",
                "An engineer pauses at the edge of the main mirror of Yepun.",
            ),
            (
                "potw2652c",
                "Re-installing the mirror of UT4",
                "The 8.2-metre main mirror of the UT4 telescope is guided back into place.",
            ),
            (
                "potw2652d",
                "The primary and tertiary mirrors of UT4",
                "This image shows the main mirror of the UT4 telescope.",
            ),
            (
                "potw2652e",
                "The main mirror of UT4 entering the dome",
                "A yellow platform lift carries Yepun's freshly recoated main mirror.",
            ),
            (
                "potw2652f",
                "Removing the protective cover of the UT4 main mirror",
                "Once the mirror is inside the telescope dome, its protective cover comes off.",
            ),
            (
                "potw2652g",
                "Engineers re-installing UT4’s main mirror",
                "Two engineers work from a platform high up in Yepun's telescope dome.",
            ),
            (
                "potw2652h",
                "Engineers re-installing UT4’s main mirror",
                "Not every step in reinstalling an 8.2-metre telescope mirror is high-tech.",
            ),
            (
                "potw2652i",
                "An engineer working on UT4’s main mirror",
                "An engineer follows each step as the team puts the main mirror back in place.",
            ),
            (
                "eso2616e",
                "The star DESI 1917 in the constellation Pisces",
                "",
            ),
            (
                "eso2616e",
                "The star DESI 1917 in the constellation Pisces",
                "This chart shows the location of the star DESI 1917 in the constellation Pisces.",
            ),
            (
                "eso2616c",
                "The chemical composition of DESI 1917",
                "",
            ),
            (
                "eso2616c",
                "The chemical composition of DESI 1917",
                "This diagram shows an illustration of the star DESI 1917, together with its chemical composition.",
            ),
        ];
        for (id, title, summary) in real_junk {
            assert!(
                matches!(classify_space_image(id, title, summary), Reject(_)),
                "expected junk item ({id}, {title:?}) to be rejected"
            );
        }

        // Verified real deep-space astrophotography items from Webb, Hubble, and ESO must pass.
        let real_photos = [
            (
                "weic2623a",
                "Hebe and GN-z11 in GOODS North Field (NIRCam Image)",
                "Only the James Webb Space Telescope is currently capable of detecting very faint objects in the early Universe.",
            ),
            (
                "potm2611a",
                "Heavyweight stars at the heart of the Carina Nebula",
                "The misty panorama revealed in the latest ESA/Webb Picture of the Month comes to us from the Carina Nebula, 7500 light-years away in the eponymous constellation Carina.",
            ),
            (
                "potm2611a",
                "New view of NGC 4394 raises the bar",
                "A brilliant galaxy featuring a galactic bar takes centre stage in today's ESA/Hubble Picture of the Month. This galaxy is called NGC 4394, and it's located in the constellation Coma Berenices.",
            ),
            (
                "weic2624a",
                "Cassiopeia A (MIRI image)",
                "The James Webb Space Telescope reveals the hot dust that makes up the supernova remnant Cassiopeia A (Cas A).",
            ),
            (
                "weic2622a",
                "Cat’s Head Nebula (Hubble WFC3, Webb NIRCam, and Webb MIRI images)",
                "The NASA/ESA Hubble and James Webb Space Telescopes stared at a star-forming scene within the Carina Nebula.",
            ),
            (
                "eso2615a",
                "The RUBIES-UDS-QG-z7 galaxy and the region around it",
                "This image shows RUBIES-UDS-QG-z7, the youngest dead galaxy yet found. It stopped creating new stars shortly after it formed.",
            ),
        ];
        for (id, title, summary) in real_photos {
            assert_eq!(
                classify_space_image(id, title, summary),
                Photo,
                "expected real deep-space photo ({id}, {title:?}) to pass"
            );
        }
    }

    #[test]
    fn rss_filters_before_cache_deduplication_and_title_truncation() {
        let xml = format!(
            r#"<rss><channel>
            <item><title>{} diagram</title><link>https://esawebb.org/images/weic1a/</link></item>
            <item><title>Galaxy</title><link>https://esawebb.org/images/weic1a/</link></item>
            <item><title>Star</title><link>https://esawebb.org/images/weic1b/</link>
                <description><![CDATA[<p>Finder chart</p>]]></description></item>
            </channel></rss>"#,
            "M51 ".repeat(50)
        );
        let mut f = MemoryFetcher::default();
        let obs = SpaceObservatory::EsaWebb;
        f.insert(obs.feed_url(), 200, xml.into_bytes());
        let mut client = SpaceFeedsClient::new();
        for _ in 0..2 {
            let rows = client.fetch_observatory(&mut f, obs).unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].title, "Galaxy");
            assert_eq!(
                rows[0].to_byok_item(SpaceImageVariant::Large).rating,
                ContentRating::Sfw
            );
        }
        assert_eq!(f.requests.len(), 1);
    }

    #[test]
    fn double_encoded_entities_and_case_insensitive_credit_handled() {
        let xml = r#"<rss><channel>
            <item>
                <title>Sky&amp;#32;map of Orion</title>
                <link>https://esawebb.org/images/potw1/</link>
            </item>
            <item>
                <title>Artist&amp;#39;s concept of exoplanet</title>
                <link>https://esawebb.org/images/potw2/</link>
            </item>
            <item>
                <title>Carina &amp;amp; Orion Nebula</title>
                <link>https://www.eso.org/public/images/potw3/</link>
                <description>&lt;p&gt;Deep space.&lt;/p&gt;&lt;p&gt;CREDIT : ESO/P. Horálek.&lt;/p&gt;</description>
            </item>
        </channel></rss>"#;
        let webb = parse_observatory_feed(SpaceObservatory::EsaWebb, xml.as_bytes()).unwrap();
        assert!(webb.is_empty(), "double-encoded chart & artist concept must be rejected");
        let eso = parse_observatory_feed(SpaceObservatory::Eso, xml.as_bytes()).unwrap();
        assert_eq!(eso.len(), 1);
        assert_eq!(eso[0].title, "Carina & Orion Nebula");
        assert_eq!(eso[0].credit, "ESO/P. Horálek");
    }

    #[test]
    fn non_ascii_description_never_panics_in_credit_extraction() {
        let xml = r#"<rss><channel>
            <item>
                <title>Côte d’Azur Deep Field</title>
                <link>https://www.eso.org/public/images/eso2601a/</link>
                <description>&lt;p&gt;Observatoire de la Côte d’Azur — deep field © 2026.&lt;/p&gt;</description>
            </item>
            <item>
                <title>Carina Nebula Detail</title>
                <link>https://www.eso.org/public/images/eso2602a/</link>
                <description>&lt;p&gt;Crédit : ESO/P. Horálek&lt;/p&gt;&lt;p&gt;Credit: ESO/L. Calçada.&lt;/p&gt;</description>
            </item>
            <item>
                <title>NGC 3324 Nebula</title>
                <link>https://www.eso.org/public/images/eso2603a/</link>
                <description>&lt;p&gt;星雲 — NGC 3324&lt;/p&gt;</description>
            </item>
        </channel></rss>"#;
        let eso = parse_observatory_feed(SpaceObservatory::Eso, xml.as_bytes()).unwrap();
        assert_eq!(eso.len(), 3);
        assert_eq!(eso[0].credit, SpaceObservatory::Eso.default_credit());
        assert_eq!(eso[1].credit, "ESO/L. Calçada");
        assert_eq!(eso[2].credit, SpaceObservatory::Eso.default_credit());
    }

    #[test]
    fn drops_unclosed_items_rejects_control_entities_zwsp_classification_and_bad_redirects() {
        // Unclosed <item> must not emit a truncated item.
        let truncated = b"<rss><channel><item><title>Carina Nebula</title><link>https://esawebb.org/images/weic1a/</link>";
        assert!(parse_rss_items(truncated).unwrap().is_empty());

        // Control-character numeric entities are rejected; pub_date is scrubbed.
        assert_eq!(unescape_xml("ok&#1;&#x1b;&#127;&#x85;end"), "ok&#1;&#x1b;&#127;&#x85;end");
        let ctrl_xml = b"<rss><channel><item><title>Carina Nebula</title><link>https://esawebb.org/images/weic2a/</link><pubDate>Fri\x1b[2J 18 Dec 2026</pubDate></item></channel></rss>";
        let parsed = parse_observatory_feed(SpaceObservatory::EsaWebb, ctrl_xml).unwrap();
        assert_eq!(parsed.len(), 1);
        assert!(!parsed[0].pub_date.chars().any(char::is_control));

        // ZWSP, soft-hyphen, and fullwidth bypasses are caught by classify_space_image.
        for bypass in [
            "dia\u{200b}gram of galaxy",
            "mir\u{00ad}ror of star",
            "\u{ff43}\u{ff48}\u{ff41}\u{ff52}\u{ff54} of nebula",
        ] {
            assert!(
                matches!(classify_space_image("potw1", bypass, ""), Reject(_)),
                "bypass should be rejected: {bypass:?}"
            );
        }

        // Redirect to a foreign host is rejected.
        struct RedirectFetcher;
        impl HttpFetcher for RedirectFetcher {
            fn fetch(&mut self, _req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Ok(crate::fetcher::FetchResponse {
                    status: 200,
                    body: b"<rss><channel></channel></rss>".to_vec(),
                    final_url: "https://evil.example/feed".into(),
                })
            }
        }
        let mut client = SpaceFeedsClient::new();
        assert!(matches!(
            client.fetch_observatory(&mut RedirectFetcher, SpaceObservatory::EsaWebb),
            Err(CatalogError::Url(_))
        ));
    }
}
