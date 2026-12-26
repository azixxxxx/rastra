//! UTF-8 & Cyrillic-safe word-boundary text fitting and ellipsis helpers (`ADR-0010`).

use std::borrow::Cow;

use crate::ffi::BP_FONT_MONO_REG;

/// Unicode horizontal ellipsis (`U+2026`).
pub const ELLIPSIS: &str = "\u{2026}";

/// Estimate the advance width of a single Unicode scalar in logical points.
///
/// Accounts for monospace vs proportional sans, uppercase vs lowercase, narrow Latin glyphs,
/// and wide Cyrillic glyphs (`Ш`, `Щ`, `Ж`, `Ю`, `Ы`, `М`, `Ф`, `Д`).
#[inline]
pub fn estimate_char_width(ch: char, font_id: u16, font_size: f32, letter_spacing: f32) -> f32 {
    if font_size <= 0.0 || !font_size.is_finite() {
        return 0.0;
    }
    let ls = if letter_spacing.is_finite() && letter_spacing > 0.0 {
        letter_spacing
    } else {
        0.0
    };
    let em = if font_id >= BP_FONT_MONO_REG {
        0.62
    } else {
        match ch {
            ' ' => 0.28,
            'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' | '`' => 0.28,
            'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' => 0.36,
            'm' | 'w' | 'M' | 'W' => 0.84,
            '\u{2026}' => 0.82,
            // Wide Cyrillic uppercase/lowercase glyphs.
            'Ш' | 'Щ' | 'Ж' | 'Ю' | 'Ы' | 'М' | 'Ф' | 'Д' => 0.86,
            'ш' | 'щ' | 'ж' | 'ю' | 'ы' | 'м' | 'ф' | 'д' => 0.74,
            'А'..='Я' | 'Ё' => 0.68,
            'а'..='я' | 'ё' => 0.56,
            'A'..='Z' => 0.64,
            '0'..='9' => 0.56,
            '·' | '•' => 0.36,
            '▶' => 0.78,
            _ if ch.is_ascii() => 0.52,
            _ => 0.72,
        }
    };
    font_size * em + ls
}

/// Estimate the rendered width of `text` in logical points.
pub fn estimate_text_width(text: &str, font_id: u16, font_size: f32, letter_spacing: f32) -> f32 {
    if text.is_empty() || font_size <= 0.0 || !font_size.is_finite() {
        return 0.0;
    }
    text.chars()
        .map(|ch| estimate_char_width(ch, font_id, font_size, letter_spacing))
        .sum()
}

/// Trim trailing separators and punctuation that look awkward immediately before `…`.
fn trim_trailing_break(s: &str) -> &str {
    s.trim_end_matches(|c: char| {
        c.is_whitespace() || matches!(c, ',' | ';' | ':' | '-' | '/' | '\\' | '(' | '[' | '·')
    })
}

/// Truncate `text` to fit within `max_w` logical points using word-safe UTF-8 ellipsis.
///
/// - Returns `Cow::Borrowed(text)` with zero allocation when `text` already fits.
/// - Prefers breaking on whitespace so complete words are never chopped mid-word
///   (e.g. `"SILK FRAGMENTS (PIEC"` becomes `"SILK FRAGMENTS…"`).
/// - Falls back to cutting on a Unicode scalar (`char`) boundary only when the very first
///   word exceeds `max_w` (e.g. long spaceless Cyrillic queries or file paths).
pub fn truncate_with_ellipsis(
    text: &str,
    max_w: f32,
    font_id: u16,
    font_size: f32,
    letter_spacing: f32,
) -> Cow<'_, str> {
    if text.is_empty() {
        return Cow::Borrowed("");
    }
    if !max_w.is_finite() || max_w <= 0.0 {
        return Cow::Borrowed("");
    }
    if estimate_text_width(text, font_id, font_size, letter_spacing) <= max_w {
        return Cow::Borrowed(text);
    }

    let ell_w = estimate_text_width(ELLIPSIS, font_id, font_size, letter_spacing);
    if ell_w > max_w {
        return Cow::Borrowed("");
    }
    let budget = max_w - ell_w;

    // 1. Track both the last word boundary and last scalar boundary that fit inside `budget`.
    let mut acc_w = 0.0f32;
    let mut last_char_end = 0usize;
    let mut last_word_end = 0usize;
    let mut prev_was_ws = false;

    for (byte_idx, ch) in text.char_indices() {
        let ch_w = estimate_char_width(ch, font_id, font_size, letter_spacing);
        if acc_w + ch_w > budget {
            if ch.is_whitespace() && !prev_was_ws && byte_idx > 0 {
                last_word_end = byte_idx;
            }
            break;
        }
        if ch.is_whitespace() && !prev_was_ws && byte_idx > 0 {
            last_word_end = byte_idx;
        }
        prev_was_ws = ch.is_whitespace();
        acc_w += ch_w;
        last_char_end = byte_idx + ch.len_utf8();
    }

    let prefix = if last_word_end > 0 {
        let candidate = trim_trailing_break(&text[..last_word_end]);
        if !candidate.is_empty() {
            candidate
        } else {
            trim_trailing_break(&text[..last_char_end])
        }
    } else {
        trim_trailing_break(&text[..last_char_end])
    };

    if prefix.is_empty() {
        return Cow::Borrowed(ELLIPSIS);
    }

    let mut out = String::with_capacity(prefix.len() + ELLIPSIS.len());
    out.push_str(prefix);
    out.push_str(ELLIPSIS);
    Cow::Owned(out)
}

/// Keep the trailing portion of live text-input content (Search/Import) visible with leading `…`.
pub fn tail_with_ellipsis(
    text: &str,
    max_w: f32,
    font_id: u16,
    font_size: f32,
    letter_spacing: f32,
) -> Cow<'_, str> {
    if text.is_empty() || !max_w.is_finite() || max_w <= 0.0 {
        return Cow::Borrowed("");
    }
    if estimate_text_width(text, font_id, font_size, letter_spacing) <= max_w {
        return Cow::Borrowed(text);
    }
    let ell_w = estimate_text_width(ELLIPSIS, font_id, font_size, letter_spacing);
    if ell_w > max_w {
        return Cow::Borrowed("");
    }
    let budget = max_w - ell_w;
    let mut acc_w = 0.0f32;
    let mut start_byte = text.len();
    for (byte_idx, ch) in text.char_indices().rev() {
        let ch_w = estimate_char_width(ch, font_id, font_size, letter_spacing);
        if acc_w + ch_w > budget {
            break;
        }
        acc_w += ch_w;
        start_byte = byte_idx;
    }
    let mut out = String::with_capacity(ELLIPSIS.len() + (text.len() - start_byte));
    out.push_str(ELLIPSIS);
    out.push_str(&text[start_byte..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ffi::{BP_FONT_MONO_REG, BP_FONT_SANS_SEMI};

    #[test]
    fn word_safe_ellipsis_never_cuts_mid_word() {
        let title = "SILK FRAGMENTS (PIECE 04)";
        let max_w = estimate_text_width("SILK FRAGMENTS…", BP_FONT_SANS_SEMI, 11.0, 0.35) + 4.0;
        let fitted = truncate_with_ellipsis(title, max_w, BP_FONT_SANS_SEMI, 11.0, 0.35);
        assert_eq!(fitted, "SILK FRAGMENTS…");
        assert!(estimate_text_width(&fitted, BP_FONT_SANS_SEMI, 11.0, 0.35) <= max_w);
    }

    #[test]
    fn fits_short_text_without_allocating() {
        let s = "AURORA";
        let out = truncate_with_ellipsis(s, 200.0, BP_FONT_SANS_SEMI, 11.0, 0.3);
        assert!(matches!(out, Cow::Borrowed("AURORA")));
    }

    #[test]
    fn cyrillic_and_utf8_boundaries_are_safe() {
        let spaced = "ГОРНЫЙ РАССВЕТ ШИРОКИЙ";
        let fitted = truncate_with_ellipsis(spaced, 120.0, BP_FONT_SANS_SEMI, 11.0, 0.35);
        assert!(fitted.ends_with('…'));
        assert!(
            fitted == "ГОРНЫЙ РАССВЕТ…" || fitted == "ГОРНЫЙ…" || fitted == "…",
            "unexpected Cyrillic word break: {fitted:?}"
        );

        let spaceless = "ОЧЕНЬДЛИННЫЙЗАПРОСБЕЗПРОБЕЛОВЩШЖЮЫ";
        for w in [0.0f32, 4.0, 12.0, 40.0, 80.0, 140.0] {
            let cut = truncate_with_ellipsis(spaceless, w, BP_FONT_MONO_REG, 9.0, 0.25);
            assert!(cut.chars().count() <= spaceless.chars().count());
            let tail = tail_with_ellipsis(spaceless, w, BP_FONT_MONO_REG, 9.0, 0.25);
            assert!(tail.chars().count() <= spaceless.chars().count());
        }
    }

    #[test]
    fn tail_keeps_typing_end_visible() {
        let path = "/Users/demo/Pictures/Wallpapers/evening-monolith-4k.png";
        let tail = tail_with_ellipsis(path, 160.0, BP_FONT_MONO_REG, 9.5, 0.25);
        assert!(tail.starts_with('…'));
        assert!(tail.ends_with("4k.png"));
    }
}
