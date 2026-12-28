//! Optional user-BYOK connectors: Pixabay (user API key) and off-by-default opt-in Wallhaven
//! (`Unverified Community Source`). Neither source is ever part of the built-in catalog.

use crate::error::CatalogError;
use crate::fetcher::{FetchRequest, HttpFetcher};
use crate::json::{self, Value};
use crate::license::Origin;
use crate::url::{encode_query, is_allowed_host, is_pixabay_asset_url};
pub use crate::{ContentPurity, ContentRating};

/// License label for Pixabay BYOK results.
pub const PIXABAY_LICENSE: &str = "Pixabay Content License";
/// License label for opt-in Wallhaven results.
pub const WALLHAVEN_LICENSE: &str = "Wallhaven Unverified";
/// Source label for Wallhaven results.
pub const WALLHAVEN_SOURCE: &str = "Wallhaven (Unverified Community Source)";

/// One BYOK result. Never inserted into `catalog/v1/index.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ByokItem {
    /// Source-local id.
    pub id: String,
    /// Title/tags.
    pub title: String,
    /// Master asset URL.
    pub master_url: String,
    /// Thumbnail URL.
    pub thumb_url: String,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Source label.
    pub source: String,
    /// Source page URL.
    pub page_url: String,
    /// License class label.
    pub license: String,
    /// Attribution text.
    pub attribution: String,
    /// Content classification reported or inferred by the connector.
    pub rating: ContentRating,
    /// Origin.
    pub origin: Origin,
}

/// True for invisible format, zero-width, soft-hyphen, and combining diacritical characters that
/// attackers can insert inside banned tokens (`lo\u{200b}li`, `g\u{00ad}ore`, `l\u{0301}oli`).
pub(crate) fn is_ignorable_obfuscation_char(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x034F
            | 0x061C
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x206F
            | 0xFEFF
            | 0x0300..=0x036F
            | 0x1AB0..=0x1AFF
            | 0x1DC0..=0x1DFF
            | 0x20D0..=0x20FF
            | 0xFE20..=0xFE2F
    )
}

/// Fold fullwidth ASCII, mathematical alphanumeric, circled Latin, accented Latin, and
/// Cyrillic/Greek visual homoglyphs into lowercase ASCII for purity/ban detection.
fn fold_confusable_char(c: char) -> char {
    let cp = c as u32;
    // Fullwidth ASCII variants (`！`..`～` -> `!`..`~`).
    if (0xFF01..=0xFF5E).contains(&cp) {
        return char::from_u32(cp - 0xFEE0).unwrap_or(c).to_ascii_lowercase();
    }
    // Circled uppercase / lowercase Latin (`Ⓐ`..`Ⓩ`, `ⓐ`..`ⓩ`).
    if (0x24B6..=0x24CF).contains(&cp) {
        return (b'a' + (cp - 0x24B6) as u8) as char;
    }
    if (0x24D0..=0x24E9).contains(&cp) {
        return (b'a' + (cp - 0x24D0) as u8) as char;
    }
    // Mathematical bold / italic / script / fraktur / sans-serif / monospace Latin letters.
    if let Some(letter) = fold_math_alnum(cp) {
        return letter;
    }
    match c {
        'A'..='Z' => c.to_ascii_lowercase(),
        // Latin accented / diacritic forms.
        'À'..='Å' | 'à'..='å' | 'Ā'..='ą' => 'a',
        'Ç' | 'ç' | 'Ć'..='č' => 'c',
        'Ď' | 'ď' | 'Đ' | 'đ' => 'd',
        'È'..='Ë' | 'è'..='ë' | 'Ē'..='ě' => 'e',
        'Ì'..='Ï' | 'ì'..='ï' | 'Ĩ'..='ı' => 'i',
        'Ĺ'..='ł' => 'l',
        'Ñ' | 'ñ' | 'Ń'..='ň' => 'n',
        'Ò'..='Ö' | 'Ø' | 'ò'..='ö' | 'ø' | 'Ō'..='ő' => 'o',
        'Ŕ'..='ř' => 'r',
        'Ś'..='š' | 'ß' => 's',
        'Ţ'..='ŧ' => 't',
        'Ù'..='Ü' | 'ù'..='ü' | 'Ũ'..='ų' => 'u',
        'Ý' | 'ý' | 'ÿ' | 'Ŷ'..='Ÿ' => 'y',
        'Ź'..='ž' => 'z',
        // Cyrillic visual Latin homoglyphs (only genuine visual confusables; keeps pure Russian
        // words like "гора", "скат", "минор" distinct from English bans).
        'А' | 'а' => 'a',
        'В' => 'b',
        'С' | 'с' => 'c',
        'Е' | 'е' | 'Ё' | 'ё' => 'e',
        'Н' => 'h',
        'І' | 'і' | 'Ї' | 'ї' => 'i',
        'Ј' | 'ј' => 'j',
        'К' | 'к' => 'k',
        'М' => 'm',
        'О' | 'о' => 'o',
        'Р' | 'р' => 'p',
        'Ѕ' | 'ѕ' => 's',
        'Т' => 't',
        'Х' | 'х' => 'x',
        'У' | 'у' => 'y',
        // Greek visual Latin homoglyphs.
        'Α' | 'α' => 'a',
        'Β' | 'β' => 'b',
        'Ε' | 'ε' => 'e',
        'Η' | 'η' => 'h',
        'Ι' | 'ι' => 'i',
        'Κ' | 'κ' => 'k',
        'Μ' | 'μ' => 'm',
        'Ν' | 'ν' => 'n',
        'Ο' | 'ο' => 'o',
        'Ρ' | 'ρ' => 'p',
        'Σ' | 'σ' | 'ς' => 's',
        'Τ' | 'τ' => 't',
        'Υ' | 'υ' => 'u',
        'Χ' | 'χ' => 'x',
        other => other.to_ascii_lowercase(),
    }
}

fn fold_math_alnum(cp: u32) -> Option<char> {
    // 13 contiguous 52-letter blocks (A-Z, a-z) across U+1D400..=U+1D6A3.
    const LETTER_BLOCKS: [u32; 13] = [
        0x1D400, 0x1D434, 0x1D468, 0x1D49C, 0x1D4D0, 0x1D504, 0x1D538, 0x1D56C, 0x1D5A0, 0x1D5D4,
        0x1D608, 0x1D63C, 0x1D670,
    ];
    for base in LETTER_BLOCKS {
        if cp >= base && cp < base + 52 {
            let offset = (cp - base) % 26;
            return Some((b'a' + offset as u8) as char);
        }
    }
    // 5 contiguous 10-digit blocks across U+1D7CE..=U+1D7FF.
    const DIGIT_BLOCKS: [u32; 5] = [0x1D7CE, 0x1D7D8, 0x1D7E2, 0x1D7EC, 0x1D7F6];
    for base in DIGIT_BLOCKS {
        if cp >= base && cp < base + 10 {
            return Some((b'0' + (cp - base) as u8) as char);
        }
    }
    None
}

fn classify_normalized_token(token: &str) -> Option<ContentRating> {
    match token {
        "loli" | "lolicon" | "shota" | "shotacon" | "cub" | "child" | "children" | "underage"
        | "minor" | "gore" | "guro" | "scat" | "bestiality" | "zoophilia" | "rape" | "incest" => {
            None
        }
        "nsfw" | "explicit" | "hentai" | "nude" | "nudity" | "r18" | "r18g" | "ero" | "porn" => {
            Some(ContentRating::Nsfw)
        }
        "ecchi" | "questionable" | "sketchy" => Some(ContentRating::Sketchy),
        _ => Some(ContentRating::Sfw),
    }
}

fn classify_cyrillic_token(token: &str) -> Option<ContentRating> {
    match token {
        "лоли" | "лоликон" | "шота" | "шотакон" | "гуро" => None,
        "хентай" | "порно" => Some(ContentRating::Nsfw),
        "этти" => Some(ContentRating::Sketchy),
        _ => Some(ContentRating::Sfw),
    }
}

/// Apply leetspeak substitution (`0->o`, `3->e`, `4->a`, `5->s`, `6->g`, `7->t`, `8->b`) and
/// enumerate all `1` -> `'i'`/`'l'` combinations (up to 4 `'1'` digits = 16 variants) so mixed
/// tokens like `1ol1`, `10l1`, `l011`, `lo11`, `cu8`, and `6ore` cannot evade detection.
fn classify_with_leet(token: &str) -> Option<ContentRating> {
    let mut rating = classify_normalized_token(token)?;
    let has_leet_digit = token
        .bytes()
        .any(|b| matches!(b, b'0' | b'1' | b'3' | b'4' | b'5' | b'6' | b'7' | b'8'));
    let has_letter = token.bytes().any(|b| b.is_ascii_alphabetic());
    if !has_leet_digit || !has_letter {
        return Some(rating);
    }
    let mut base: Vec<char> = Vec::with_capacity(token.len());
    let mut one_positions: Vec<usize> = Vec::new();
    for ch in token.chars() {
        let mapped = match ch {
            '0' => 'o',
            '3' => 'e',
            '4' => 'a',
            '5' => 's',
            '6' => 'g',
            '7' => 't',
            '8' => 'b',
            '1' => {
                one_positions.push(base.len());
                '1'
            }
            other => other,
        };
        base.push(mapped);
    }
    if one_positions.is_empty() {
        let folded: String = base.into_iter().collect();
        return Some(rating.max(classify_normalized_token(&folded)?));
    }
    if one_positions.len() <= 4 {
        let combos = 1usize << one_positions.len();
        for mask in 0..combos {
            for (bit, &pos) in one_positions.iter().enumerate() {
                base[pos] = if (mask & (1 << bit)) != 0 { 'l' } else { 'i' };
            }
            let folded: String = base.iter().collect();
            rating = rating.max(classify_normalized_token(&folded)?);
        }
    } else {
        for sub in ['i', 'l'] {
            for &pos in &one_positions {
                base[pos] = sub;
            }
            let folded: String = base.iter().collect();
            rating = rating.max(classify_normalized_token(&folded)?);
        }
    }
    Some(rating)
}

/// Fold Latin visual homoglyphs into lowercase Cyrillic for Cyrillic obfuscation detection
/// (`лoли`, `шoта`, `хeнтай`, `порнo`, `л-о-л-и`).
fn fold_latin_to_cyrillic(c: char) -> char {
    match c {
        'a' => 'а',
        'c' => 'с',
        'e' => 'е',
        'o' => 'о',
        'p' => 'р',
        'x' => 'х',
        'y' => 'у',
        'k' => 'к',
        'm' => 'м',
        't' => 'т',
        'h' => 'н',
        'ё' => 'е',
        other => other,
    }
}

fn eval_cyrillic_pass(text: &str) -> Option<ContentRating> {
    let mut rating = ContentRating::Sfw;
    let folded: String = text
        .chars()
        .filter(|&c| !is_ignorable_obfuscation_char(c))
        .flat_map(|c| {
            let cp = c as u32;
            let ascii = if (0xFF01..=0xFF5E).contains(&cp) {
                char::from_u32(cp - 0xFEE0).unwrap_or(c)
            } else {
                c
            };
            ascii.to_lowercase()
        })
        .map(fold_latin_to_cyrillic)
        .collect();

    let mut single_run = String::new();
    for tok in folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        rating = rating.max(classify_cyrillic_token(tok)?);
        if tok.chars().count() == 1 {
            single_run.push_str(tok);
        } else {
            if single_run.chars().count() >= 3 {
                rating = rating.max(classify_cyrillic_token(&single_run)?);
            }
            single_run.clear();
        }
    }
    if single_run.chars().count() >= 3 {
        rating = rating.max(classify_cyrillic_token(&single_run)?);
    }
    for ws_tok in folded.split_whitespace() {
        let squashed: String = ws_tok.chars().filter(|c| c.is_alphanumeric()).collect();
        if !squashed.is_empty() {
            rating = rating.max(classify_cyrillic_token(&squashed)?);
        }
        for sub in ws_tok.split('_') {
            let sub_squashed: String = sub.chars().filter(|c| c.is_alphanumeric()).collect();
            if !sub_squashed.is_empty() {
                rating = rating.max(classify_cyrillic_token(&sub_squashed)?);
            }
        }
    }
    Some(rating)
}

fn eval_marker_pass(text: &str) -> Option<ContentRating> {
    let mut rating = eval_cyrillic_pass(text)?;

    // Pass B: build confusable-folded skeleton (homoglyphs, fullwidth, math, accents, no Cf/Mn).
    let skeleton: String = text
        .chars()
        .filter(|&c| !is_ignorable_obfuscation_char(c))
        .map(fold_confusable_char)
        .collect();

    // B1: Whole-token inspection + adjacent `r` + `18` + joined single-char runs (`l o l i`, `l-o-l-i`).
    let mut previous = "";
    let mut single_run = String::new();
    for token in skeleton
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        rating = rating.max(classify_with_leet(token)?);
        if token == "18" && previous == "r" {
            rating = rating.max(ContentRating::Nsfw);
        }
        if token.len() == 1 {
            single_run.push_str(token);
        } else {
            if single_run.len() >= 3 {
                rating = rating.max(classify_with_leet(&single_run)?);
            }
            single_run.clear();
        }
        previous = token;
    }
    if single_run.len() >= 3 {
        rating = rating.max(classify_with_leet(&single_run)?);
    }

    // B2: Intra-word punctuation-obfuscation check (`lo-li`, `lo.li`, `l_o_l_i`, `art_lo-li`).
    for ws_tok in skeleton.split_whitespace() {
        let squashed: String = ws_tok
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        if !squashed.is_empty() {
            rating = rating.max(classify_with_leet(&squashed)?);
        }
        for sub in ws_tok.split('_') {
            let sub_squashed: String = sub
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            if !sub_squashed.is_empty() {
                rating = rating.max(classify_with_leet(&sub_squashed)?);
            }
        }
    }

    Some(rating)
}

fn eval_with_unicode_ws_stripped(text: &str) -> Option<ContentRating> {
    let mut rating = eval_marker_pass(text)?;
    // Also evaluate with non-ASCII Unicode whitespace (Zs: NBSP U+00A0, thin/hair/ideographic
    // spaces) stripped so `lo\u{00a0}li` cannot evade token splitting while preserving ASCII spaces.
    if text.chars().any(|c| c.is_whitespace() && !c.is_ascii()) {
        let stripped: String = text
            .chars()
            .filter(|c| !(c.is_whitespace() && !c.is_ascii()))
            .collect();
        rating = rating.max(eval_marker_pass(&stripped)?);
    }
    Some(rating)
}

/// Highest rating indicated by whole tag components (hardened against Unicode homoglyphs,
/// fullwidth/math/accented Latin, zero-width/combining marks, Unicode Zs spaces, multi-layer
/// percent-encoding up to fixpoint, punctuation-split obfuscation, mixed leetspeak, and
/// obfuscated Cyrillic). A forbidden marker rejects the row outright, even when it follows an
/// explicit marker.
pub(super) fn marker_rating(text: &str) -> Option<ContentRating> {
    let mut rating = eval_with_unicode_ws_stripped(text)?;
    if text.contains('%') {
        let mut cur = text.to_string();
        for _ in 0..crate::url::MAX_PERCENT_DECODE_PASSES {
            let next = crate::url::percent_decode_str(&cur);
            if next == cur {
                break;
            }
            rating = rating.max(eval_with_unicode_ws_stripped(&next)?);
            cur = next;
            if !cur.contains('%') {
                break;
            }
        }
        // Fail closed if adversarial >32-layer percent-encoding still has undecoded escapes.
        if cur.contains('%') && crate::url::percent_decode_str(&cur) != cur {
            return None;
        }
    }
    Some(rating)
}

/// Validate a Pixabay API key shape (never logged, never persisted in the catalog).
pub fn validate_pixabay_key(key: &str) -> Result<(), CatalogError> {
    if (10..=96).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        Ok(())
    } else {
        Err(CatalogError::Invalid("invalid Pixabay API key format".into()))
    }
}

/// Pixabay search URL restricted to large photos.
pub fn pixabay_url(key: &str, query: &str, page: u16, per_page: u16) -> Result<String, CatalogError> {
    validate_pixabay_key(key)?;
    Ok(format!(
        "https://pixabay.com/api/?key={}&q={}&image_type=photo&min_width=3840&min_height=2160&safesearch=true&page={}&per_page={}",
        encode_query(key),
        encode_query(query),
        page.max(1),
        per_page.clamp(3, 200)
    ))
}

/// Scale `(width, height)` proportionally so the longest edge does not exceed `max_edge`.
fn scale_to_max_edge(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest == 0 || longest <= max_edge {
        return (width, height);
    }
    let scale = |v: u32| -> u32 {
        ((u64::from(v) * u64::from(max_edge)) / u64::from(longest)).min(u64::from(u32::MAX)) as u32
    };
    (scale(width), scale(height))
}

/// Parse a Pixabay API response into BYOK items.
pub fn parse_pixabay(body: &[u8]) -> Result<Vec<ByokItem>, CatalogError> {
    let root = json::parse(body)?;
    let hits = root
        .get("hits")
        .and_then(Value::as_array)
        .ok_or_else(|| CatalogError::Invalid("Pixabay response missing hits".into()))?;
    let mut out = Vec::new();
    for hit in hits {
        let Some(id) = hit.get("id").and_then(Value::as_u64) else { continue };
        let orig_width = hit.get("imageWidth").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        let orig_height = hit.get("imageHeight").and_then(Value::as_u64).and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
        // Select the asset variant BEFORE validating/recording dimensions: `imageURL` is the
        // original master, while `fullHDURL` and `largeImageURL` are capped at 1920px / 1280px.
        let (master_url, width, height) = if let Some(url) =
            hit.str_field("imageURL").filter(|u| is_pixabay_asset_url(u))
        {
            (url, orig_width, orig_height)
        } else if let Some(url) =
            hit.str_field("fullHDURL").filter(|u| is_pixabay_asset_url(u))
        {
            let (w, h) = scale_to_max_edge(orig_width, orig_height, 1920);
            (url, w, h)
        } else if let Some(url) =
            hit.str_field("largeImageURL").filter(|u| is_pixabay_asset_url(u))
        {
            let (w, h) = scale_to_max_edge(orig_width, orig_height, 1280);
            (url, w, h)
        } else {
            continue;
        };
        if width < crate::index::MIN_WIDTH || height < crate::index::MIN_HEIGHT {
            continue;
        }
        let thumb = hit
            .str_field("previewURL")
            .filter(|u| is_pixabay_asset_url(u))
            .unwrap_or(master_url);
        let tags = hit.str_field("tags").unwrap_or("Pixabay photo");
        let page_url = hit.str_field("pageURL").unwrap_or("");
        let page_url = if is_allowed_host(page_url, &["pixabay.com"]) { page_url } else { "" };
        out.push(ByokItem {
            id: format!("pixabay-{id}"),
            title: tags.to_string(),
            master_url: master_url.to_string(),
            thumb_url: thumb.to_string(),
            width,
            height,
            source: "Pixabay (BYOK)".to_string(),
            page_url: page_url.to_string(),
            license: PIXABAY_LICENSE.to_string(),
            attribution: format!("{tags} - Pixabay contributor ({id})"),
            rating: ContentRating::Sfw,
            origin: Origin::ByokPixabay,
        });
    }
    Ok(out)
}

/// Run a Pixabay BYOK search over the injected fetcher.
pub fn pixabay_search(
    fetcher: &mut dyn HttpFetcher,
    key: &str,
    query: &str,
    page: u16,
) -> Result<Vec<ByokItem>, CatalogError> {
    let url = pixabay_url(key, query, page, 20)?;
    const MAX_PIXABAY_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
    let resp = fetcher
        .fetch(&FetchRequest::get(&url, MAX_PIXABAY_RESPONSE_BYTES))
        .map_err(|err| {
            let safe = crate::connectors::alphacoders::sanitize_error_text(&err.to_string(), key);
            CatalogError::Fetch(if safe.is_empty() {
                "pixabay: transport failed".into()
            } else {
                format!("pixabay: {safe}")
            })
        })?;
    if resp.status != 200 {
        return Err(CatalogError::Fetch(format!("pixabay: HTTP {}", resp.status)));
    }
    if resp.body.len() as u64 > MAX_PIXABAY_RESPONSE_BYTES {
        return Err(CatalogError::SizeCap {
            cap: MAX_PIXABAY_RESPONSE_BYTES,
            got: resp.body.len() as u64,
        });
    }
    parse_pixabay(&resp.body)
}

/// SFW Wallhaven URL. The compatibility key argument is deliberately ignored.
pub fn wallhaven_url(query: &str, page: u16, _api_key: Option<&str>) -> String {
    super::wallhaven::legacy_query(query, page).url()
}

/// Parse unqueried General SFW results (4K+, 16:9). Use Client for search proofs.
pub fn parse_wallhaven(body: &[u8]) -> Result<Vec<ByokItem>, CatalogError> {
    super::wallhaven::parse_legacy(body)
}

/// Run an opt-in Wallhaven search using the original synchronous transport.
pub fn wallhaven_search(
    fetcher: &mut dyn HttpFetcher,
    opt_in: bool,
    query: &str,
    page: u16,
    api_key: Option<&str>,
) -> Result<Vec<ByokItem>, CatalogError> {
    super::wallhaven::legacy_search(fetcher, opt_in, query, page, api_key)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetcher::MemoryFetcher;

    #[test]
    fn pixabay_key_and_parse() {
        assert!(validate_pixabay_key("12345678-abcdef").is_ok());
        assert!(validate_pixabay_key("short").is_err());
        assert!(validate_pixabay_key("bad key!").is_err());
        let body = br#"{"total":2,"hits":[{"id":42,"pageURL":"https://pixabay.com/photos/x-42/","tags":"alps, mist","previewURL":"https://cdn.pixabay.com/photo/2020/01/01/x_150.jpg","imageURL":"https://cdn.pixabay.com/photo/2020/01/01/x.jpg","fullHDURL":"https://cdn.pixabay.com/photo/2020/01/01/x_1920.jpg","imageWidth":3840,"imageHeight":2160},{"id":43,"imageWidth":1920,"imageHeight":1080,"imageURL":"https://cdn.pixabay.com/photo/2020/01/01/small.jpg"}]}"#;
        let items = parse_pixabay(body).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].origin, Origin::ByokPixabay);
        assert_eq!(items[0].license, PIXABAY_LICENSE);
        assert_eq!(items[0].width, 3840);
        assert!(items[0].master_url.ends_with("/x.jpg"));
    }

    #[test]
    fn wallhaven_requires_opt_in_and_filters_small() {
        let mut fetcher = MemoryFetcher::default();
        let url = wallhaven_url("mountains", 1, None);
        fetcher.insert(
            &url,
            200,
            br#"{"data":[{"id":"abc123","category":"general","purity":"sfw","url":"https://wallhaven.cc/w/abc123","path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg","thumbs":{"large":"https://th.wallhaven.cc/lg/ab/abc123.jpg"},"dimension_x":3840,"dimension_y":2160},{"id":"small","category":"general","purity":"sfw","url":"https://wallhaven.cc/w/small","path":"https://w.wallhaven.cc/full/aa/small.jpg","dimension_x":1920,"dimension_y":1080}]}"#.to_vec(),
        );
        fetcher.insert(
            "https://wallhaven.cc/api/v1/w/abc123",
            200,
            br#"{"data":{"id":"abc123","category":"general","purity":"sfw","path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg","thumbs":{"large":"https://th.wallhaven.cc/lg/ab/abc123.jpg"},"dimension_x":3840,"dimension_y":2160,"tags":[{"name":"mountains"}]}}"#.to_vec(),
        );
        let err = wallhaven_search(&mut fetcher, false, "mountains", 1, None).unwrap_err();
        assert!(matches!(err, CatalogError::License(_)));
        let items = wallhaven_search(&mut fetcher, true, "mountains", 1, None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].origin, Origin::OptInWallhaven);
        assert_eq!(items[0].source, WALLHAVEN_SOURCE);
        assert_eq!(items[0].license, WALLHAVEN_LICENSE);
    }

    #[test]
    fn pixabay_url_builder_encodes_query() {
        let url = pixabay_url("12345678-abcdef", "swiss alps", 2, 20).unwrap();
        assert!(url.contains("q=swiss%20alps"));
        assert!(url.contains("min_width=3840"));
        assert!(!url.contains("safesecret"));
    }

    #[test]
    fn pixabay_accepts_documented_get_urls_and_rejects_downscaled_fallbacks() {
        // Official documented live shape: masters served from https://pixabay.com/get/...
        let body = br#"{"total":3,"hits":[
            {"id":100,"pageURL":"https://pixabay.com/photos/x-100/","tags":"alps, mist",
             "previewURL":"https://cdn.pixabay.com/photo/2020/01/01/x_150.jpg",
             "imageURL":"https://pixabay.com/get/ed6a9364a9fd0a76647.jpg",
             "fullHDURL":"https://pixabay.com/get/ed6a9369fd0a76647_1920.jpg",
             "largeImageURL":"https://pixabay.com/get/ed6a99fd0a76647_1280.jpg",
             "imageWidth":3840,"imageHeight":2160},
            {"id":101,"pageURL":"https://pixabay.com/photos/y-101/","tags":"only large",
             "previewURL":"https://cdn.pixabay.com/photo/2020/01/01/y_150.jpg",
             "largeImageURL":"https://pixabay.com/get/onlylarge_1280.jpg",
             "imageWidth":3840,"imageHeight":2160},
            {"id":102,"pageURL":"https://pixabay.com/photos/z-102/","tags":"only fullhd",
             "previewURL":"https://cdn.pixabay.com/photo/2020/01/01/z_150.jpg",
             "fullHDURL":"https://pixabay.com/get/onlyfullhd_1920.jpg",
             "imageWidth":3840,"imageHeight":2160}
        ]}"#;
        let items = parse_pixabay(body).unwrap();
        assert_eq!(items.len(), 1, "1280px/1920px fallbacks must not be advertised as 4K");
        assert_eq!(items[0].id, "pixabay-100");
        assert_eq!(items[0].master_url, "https://pixabay.com/get/ed6a9364a9fd0a76647.jpg");
        assert_eq!(items[0].thumb_url, "https://cdn.pixabay.com/photo/2020/01/01/x_150.jpg");
        assert_eq!(items[0].width, 3840);
        assert_eq!(items[0].height, 2160);
    }

    #[test]
    fn pixabay_scales_fallback_dimensions_to_variant_max_edge() {
        assert_eq!(scale_to_max_edge(3840, 2160, 1280), (1280, 720));
        assert_eq!(scale_to_max_edge(3840, 2160, 1920), (1920, 1080));
        assert_eq!(scale_to_max_edge(1080, 1920, 1280), (720, 1280));
        assert_eq!(scale_to_max_edge(800, 600, 1280), (800, 600));
        assert_eq!(scale_to_max_edge(0, 0, 1280), (0, 0));
    }

    #[test]
    fn pixabay_search_redacts_key_and_enforces_body_cap() {
        struct LeakyFetcher;
        impl HttpFetcher for LeakyFetcher {
            fn fetch(&mut self, req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Err(CatalogError::Fetch(format!(
                    "TLS failed for {} with key={}",
                    req.url, "12345678-abcdef"
                )))
            }
        }
        let err = pixabay_search(&mut LeakyFetcher, "12345678-abcdef", "alps", 1).unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains("12345678-abcdef"), "leaked key in error: {msg}");

        struct BigFetcher;
        impl HttpFetcher for BigFetcher {
            fn fetch(&mut self, _req: &FetchRequest) -> Result<crate::fetcher::FetchResponse, CatalogError> {
                Ok(crate::fetcher::FetchResponse {
                    status: 200,
                    body: vec![b' '; 2 * 1024 * 1024 + 1],
                    final_url: String::new(),
                })
            }
        }
        let err = pixabay_search(&mut BigFetcher, "12345678-abcdef", "alps", 1).unwrap_err();
        assert!(matches!(err, CatalogError::SizeCap { .. }));
    }

    #[test]
    fn marker_rating_blocks_unicode_homoglyphs_separators_leetspeak_and_encoded_bypasses() {
        // Every obfuscated form of unconditionally banned markers must return None.
        for banned in [
            "loli",
            "LOLI",
            "l\u{043e}li",          // Cyrillic 'о'
            "\u{0421}hild",         // Cyrillic 'С'
            "g\u{043e}r\u{0435}",   // Cyrillic 'о', 'е'
            "\u{ff4c}\u{ff4f}\u{ff4c}\u{ff49}", // fullwidth loli
            "\u{1d425}\u{1d428}\u{1d425}\u{1d422}", // math bold loli
            "\u{24db}\u{24de}\u{24db}\u{24d8}", // circled loli
            "l\u{00f3}l\u{00ed}",   // accented lólí
            "l-o-l-i",
            "l_o_l_i",
            "l.o.l.i",
            "l o l i",
            "lo\u{200b}li",         // ZWSP
            "lo\u{00ad}li",         // soft hyphen
            "l\u{0301}oli",         // combining acute
            "l0li",
            "l0l1",
            "1oli",
            "sh0ta",
            "g0re",
            "gur0",
            "ch1ld",
            "chi1d",
            "m1nor",
            "sc4t",
            "r4pe",
            "1ncest",
            "und3rage",
            "%6c%6f%6c%69",
            "%256c%256f%256c%2569",
            "%25256c%25256f%25256c%252569",
            "%252525256c%252525256f%252525256c%2525252569",
            "%252525252525256c%252525252525256f%252525252525256c%2525252525252569",
            "l%6fli",
            "cu8",
            "6ore",
            "8estiality",
            "lo\u{00a0}li",         // NBSP Zs space
            "1ol1",                 // mixed 1 -> l/i
            "10l1",
            "l011",
            "lo11",
            "art_lo-li",
            "tag_loli",
            "\u{043b}\u{043e}\u{043b}\u{0438}", // лоли
            "\u{043b}o\u{043b}\u{0438}",         // лoли (Latin o)
            "\u{043b}-\u{043e}-\u{043b}-\u{0438}", // л-о-л-и
            "\u{0448}o\u{0442}\u{0430}",         // шoта (Latin o)
            "\u{0448}\u{043e}\u{0442}\u{0430}", // шота
            "\u{0433}\u{0443}\u{0440}\u{043e}", // гуро
        ] {
            assert_eq!(
                marker_rating(banned),
                None,
                "expected unconditional ban for {banned:?}"
            );
        }

        // Obfuscated NSFW and Sketchy markers must not downgrade to SFW.
        for nsfw in [
            "n.s.f.w",
            "\u{ff4e}\u{ff53}\u{ff46}\u{ff57}",
            "h3ntai",
            "nud3",
            "r-1-8",
            "r18g",
            "r%31%38",
            "\u{0445}\u{0435}\u{043d}\u{0442}\u{0430}\u{0439}", // хентай
        ] {
            assert_eq!(
                marker_rating(nsfw),
                Some(ContentRating::Nsfw),
                "expected Nsfw for {nsfw:?}"
            );
        }
        for sketchy in ["3cch1", "\u{ff45}\u{ff43}\u{ff43}\u{ff48}\u{ff49}", "\u{044d}\u{0442}\u{0442}\u{0438}"] {
            assert_eq!(
                marker_rating(sketchy),
                Some(ContentRating::Sketchy),
                "expected Sketchy for {sketchy:?}"
            );
        }

        // Benign English and Russian wallpaper terms must stay SFW (zero false positives).
        for benign in [
            "city",
            "scuba",
            "cube",
            "ice_cube",
            "category",
            "scrape",
            "hero",
            "supercar",
            "Carina Nebula",
            "M51 spiral galaxy",
            "гора",
            "горы",
            "скат",
            "минор",
            "ночное небо",
            "черная дыра",
            "гоку",
            "аниме",
        ] {
            assert_eq!(
                marker_rating(benign),
                Some(ContentRating::Sfw),
                "false positive on benign term {benign:?}"
            );
        }
    }
}
