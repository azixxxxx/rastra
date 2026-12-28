use super::{dictionary::CONCEPTS, Aspect, Kind, Query, Resolution, Term};
use std::collections::BTreeMap;
use std::sync::OnceLock;

// First spelling is the required whole tag. Aliases expand queries only.
const ENTITIES: &[(&str, Option<u32>)] = &[
    ("anime|аниме", Some(1)),
    ("Berserk|берсерк", None),
    ("Dragon Ball|драгон болл|драконий жемчуг", None),
    ("Goku Black|гоку блэк|гоку блек", None),
    ("Goku Jr|гоку младший", None),
    ("Hatsune Miku|miku|мику|хацуне мику", None),
    ("Ichigo Kurosaki|ichigo|ичиго|ичиго куросаки", None),
    ("Monkey D Luffy|luffy|луффи|монки д луффи", None),
    ("Naruto Uzumaki|naruto|наруто|наруто узумаки", None),
    ("Neon Genesis Evangelion|evangelion|евангелион", None),
    ("Sasuke Uchiha|sasuke|саске|саскэ|саске учиха", None),
    (
        "Satoru Gojo|gojo|годжо|годзе|сатору годжо|годжо сатору",
        None,
    ),
    ("Son Goku|goku|гоку|сон гоку|сан гоку", Some(17286)),
    ("Zelda|зельда", None),
];

/// Pre-normalize Unicode text for bilingual RU/EN search: folds fullwidth ASCII (`４ｋ`,
/// `１６：９`, `＃ｃｃ００００`), composes NFD Russian `и\u{0306}` -> `й` and folds `ё`/`е\u{0308}`
/// -> `е`, strips zero-width/soft-hyphen format characters and combining diacritical marks so
/// decomposed scripts never split tokens.
fn prefold_search_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(raw) = chars.next() {
        let cp = raw as u32;
        if (0xFF01..=0xFF5E).contains(&cp) {
            if let Some(ascii) = char::from_u32(cp - 0xFEE0) {
                out.push(ascii.to_ascii_lowercase());
                continue;
            }
        }
        // Strip zero-width, soft-hyphen, and BiDi format chars before lowercasing.
        if matches!(
            cp,
            0x00AD
                | 0x034F
                | 0x061C
                | 0x180E
                | 0x200B..=0x200F
                | 0x202A..=0x202E
                | 0x2060..=0x206F
                | 0xFEFF
        ) {
            continue;
        }
        // Compose NFD Cyrillic `и`/`И` + combining breve (U+0306) -> `й` before stripping marks.
        if matches!(raw, 'и' | 'И') && chars.peek() == Some(&'\u{0306}') {
            chars.next();
            out.push('й');
            continue;
        }
        // Compose NFD Cyrillic `е`/`Е` + combining diaeresis (U+0308) -> `е` (same as `ё` fold).
        if matches!(raw, 'е' | 'Е') && chars.peek() == Some(&'\u{0308}') {
            chars.next();
            out.push('е');
            continue;
        }
        // Skip combining diacritical marks without turning them into word separators.
        if matches!(cp, 0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F) {
            continue;
        }
        for lc in raw.to_lowercase() {
            if lc == 'ё' {
                out.push('е');
            } else {
                out.push(lc);
            }
        }
    }
    out
}

/// Lowercase, fold Russian yo/NFD/fullwidth, strip zero-width/combining marks, and separate
/// punctuation without splitting ratios or hex colors.
pub fn normalize(text: &str) -> String {
    let lower = prefold_search_text(text);
    let mut chars = lower.chars().peekable();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        let ratio = c == ':'
            && out.as_bytes().last().is_some_and(u8::is_ascii_digit)
            && chars.peek().is_some_and(char::is_ascii_digit);
        if c.is_alphanumeric() || ratio {
            out.push(c);
        } else {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
            // Keep `#` only as the start of a hex-color token; stray `#` is treated as a separator.
            if c == '#'
                && (out.is_empty() || out.ends_with(' '))
                && chars.peek().is_some_and(|n| n.is_ascii_alphanumeric())
            {
                out.push('#');
            }
        }
    }
    out.truncate(out.trim_end().len());
    out
}

/// Deterministic Russian transliteration. Preserve other scripts.
pub fn transliterate(text: &str) -> String {
    const TABLE: [&str; 32] = [
        "a", "b", "v", "g", "d", "e", "zh", "z", "i", "y", "k", "l", "m", "n", "o", "p", "r", "s",
        "t", "u", "f", "kh", "ts", "ch", "sh", "shch", "", "y", "", "e", "yu", "ya",
    ];
    let folded = prefold_search_text(text);
    let mut out = String::new();
    for c in folded.chars() {
        match c {
            'а'..='я' => out.push_str(TABLE[c as usize - 'а' as usize]),
            'ё' => out.push('e'),
            _ => out.push(c),
        }
    }
    if out.is_empty() {
        folded
    } else {
        out
    }
}

pub(super) fn concept(form: &str) -> Option<&'static str> {
    static FORMS: OnceLock<BTreeMap<&str, &str>> = OnceLock::new();
    FORMS
        .get_or_init(|| {
            let mut map = BTreeMap::new();
            for row in CONCEPTS {
                let name = row.split('|').next().unwrap();
                for alias in row.split('|') {
                    map.insert(alias, name);
                }
            }
            map
        })
        .get(form)
        .copied()
}

/// Official Wallhaven API v1 documented 29-color palette.
pub const PALETTE_29: [u32; 29] = [
    0x660000, 0x990000, 0xcc0000, 0xcc3333, 0xea4c88, 0x993399, 0x663399, 0x333399, 0x0066cc,
    0x0099cc, 0x66cccc, 0x77cc33, 0x669900, 0x336600, 0x666600, 0x999900, 0xcccc33, 0xffff00,
    0xffcc33, 0xff9900, 0xff6600, 0xcc6633, 0x996633, 0x663300, 0x000000, 0x999999, 0xcccccc,
    0xffffff, 0x424153,
];

fn color(word: &str) -> Option<u32> {
    Some(match word {
        "red" | "красный" | "красные" | "красная" | "красное" => {
            0xcc0000
        }
        "blue" | "синий" | "синие" | "синяя" | "синее" => 0x0066cc,
        "cyan" | "голубой" | "голубые" | "голубая" | "голубое" => 0x0099cc,
        "green" | "зеленый" | "зеленые" | "зеленая" | "зеленое" => {
            0x669900
        }
        "yellow" | "желтый" | "желтые" | "желтая" | "желтое" => 0xffff00,
        "pink" | "розовый" | "розовые" | "розовая" | "розовое" => 0xea4c88,
        "orange" | "оранжевый" | "оранжевые" | "оранжевая" | "оранжевое" => 0xff9900,
        "purple" | "violet" | "фиолетовый" | "фиолетовые" | "фиолетовая" | "фиолетовое" => {
            0x663399
        }
        "brown" | "коричневый" | "коричневые" | "коричневая" | "коричневое" => 0x996633,
        "white" | "белый" | "белые" | "белая" | "белое" => 0xffffff,
        "gray" | "grey" | "серый" | "серые" | "серая" | "серое" => 0x999999,
        "black" | "черный" | "черные" | "черная" | "черное" => 0,
        _ => {
            let rgb = word.strip_prefix('#')?;
            if rgb.len() != 6 {
                return None;
            }
            let parsed = u32::from_str_radix(rgb, 16).ok()?;
            // Fail closed: only exact Wallhaven palette entries are accepted as `#RRGGBB`.
            if !PALETTE_29.contains(&parsed) {
                return None;
            }
            parsed
        }
    })
}

/// True when a normalized token is a local filter keyword rather than a Wallhaven tag term.
/// Note: `"dark"` / `"light"` (and Russian equivalents) are intentionally NOT dropped here so
/// Wallhaven topic searches like `"dark"` or `"темные"` return matching wallpapers via `q=`.
pub(super) fn is_filter_token(word: &str) -> bool {
    matches!(
        word,
        "1080p"
            | "1080р"
            | "2k"
            | "2к"
            | "4k"
            | "4к"
            | "1440p"
            | "2160p"
            | "fhd"
            | "qhd"
            | "uhd"
            | "16:9"
            | "16:10"
            | "21:9"
            | "16x9"
            | "16x10"
            | "21x9"
            | "video"
            | "videos"
            | "видео"
            | "shader"
            | "shaders"
            | "шейдер"
            | "шейдеры"
            | "scene"
            | "scenes"
            | "сцена"
            | "сцены"
            | "image"
            | "images"
            | "изображение"
            | "изображения"
            | "wallpapers"
            | "wallpaper"
            | "обои"
    ) || color(word).is_some()
}

/// Map Russian/English theme tone words to Wallhaven search terms (`"dark"` / `"light"`).
fn tone_search_term(word: &str) -> Option<&'static str> {
    match word {
        "dark" | "темный" | "темная" | "темные" | "темное" => Some("dark"),
        "light" | "светлый" | "светлая" | "светлые" | "светлое" => Some("light"),
        _ => None,
    }
}

fn conflicts<T: PartialEq>(slot: &mut Option<T>, value: T) -> bool {
    if let Some(old) = slot {
        *old != value
    } else {
        *slot = Some(value);
        false
    }
}

impl Query {
    fn filter_word(&mut self, word: &str) -> bool {
        let size = match word {
            "1080p" | "1080р" | "fhd" => Some(Resolution::FullHd),
            "2k" | "2к" | "1440p" | "qhd" => Some(Resolution::TwoK),
            "4k" | "4к" | "2160p" | "uhd" => Some(Resolution::FourK),
            _ => None,
        };
        if size.is_some() {
            self.resolution = self.resolution.max(size);
            return true;
        }
        self.conflict |= match word {
            "16:9" | "16x9" => conflicts(&mut self.aspect, Aspect::Wide),
            "16:10" | "16x10" => conflicts(&mut self.aspect, Aspect::Tall),
            "21:9" | "21x9" => conflicts(&mut self.aspect, Aspect::Ultrawide),
            "dark" | "темный" | "темная" | "темные" | "темное" => {
                conflicts(&mut self.dark, true)
            }
            "light" | "светлый" | "светлая" | "светлые" | "светлое" => {
                conflicts(&mut self.dark, false)
            }
            "video" | "videos" | "видео" => conflicts(&mut self.kind, Kind::Video),
            "shader" | "shaders" | "шейдер" | "шейдеры" => {
                conflicts(&mut self.kind, Kind::Shader)
            }
            "scene" | "scenes" | "сцена" | "сцены" => {
                conflicts(&mut self.kind, Kind::Scene)
            }
            "image" | "images" | "изображение" | "изображения" => {
                conflicts(&mut self.kind, Kind::Image)
            }
            "wallpapers" | "wallpaper" | "обои" => false,
            _ => {
                if let Some(c) = color(word) {
                    conflicts(&mut self.color, c)
                } else {
                    return false;
                }
            }
        };
        true
    }

    /// Parse each meaningful token once. Over-budget queries fail closed.
    pub fn parse(text: &str) -> Self {
        let mut query = Self::default();
        if text.len() > 1024 {
            query.conflict = true;
            return query;
        }
        query.wallhaven_q = wallhaven_translate(text);
        let tokens = normalized_tokens(text);
        if tokens.is_empty() && !text.trim().is_empty() {
            query.conflict = true;
        }
        let mut idx = 0;
        while idx < tokens.len() {
            let (word, negated) = (tokens[idx].0.as_str(), tokens[idx].1);
            if negated {
                // Leading `-` negates a token: forward to Wallhaven `q=` only, never add a
                // positive local filter/term (`-blue`, `-4k`, `-anime`, `-dark`).
                idx += 1;
                continue;
            }
            let mut used = 1;
            let mut term = None;
            let max_n = tokens.len().saturating_sub(idx).min(4);
            for n in (1..=max_n).rev() {
                if tokens[idx..idx + n].iter().any(|(_, neg)| *neg) {
                    continue;
                }
                let phrase = tokens[idx..idx + n]
                    .iter()
                    .map(|(w, _)| w.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some(&(forms, id)) = ENTITIES
                    .iter()
                    .find(|(forms, _)| forms.split('|').any(|f| f.eq_ignore_ascii_case(&phrase)))
                {
                    let name = forms.split('|').next().unwrap();
                    query.anime |= name == "anime";
                    term = Some(Term {
                        name: name.into(),
                        tag_id: id,
                        entity: true,
                        original: None,
                    });
                } else if let Some(name) = concept(&phrase) {
                    term = Some(Term {
                        name: name.into(),
                        tag_id: None,
                        entity: false,
                        original: None,
                    });
                }
                if term.is_some() {
                    used = n;
                    break;
                }
            }
            idx += used;
            if term.is_none() && query.filter_word(word) {
                continue;
            }
            if term.is_none() && word.starts_with('#') {
                // Malformed or non-palette hex color fails closed instead of becoming a tag.
                query.conflict = true;
                continue;
            }
            let term = term.unwrap_or_else(|| Term {
                name: transliterate(word),
                tag_id: None,
                entity: true,
                original: Some(word.into()),
            });
            if !query.terms.contains(&term) {
                query.terms.push(term);
            }
        }
        query
    }
}

/// Normalize `text` into `(word, negated)` pairs, preserving a leading `-` (including fullwidth
/// `\u{FF0D}`) per raw token before punctuation stripping turns it into a separator.
fn normalized_tokens(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for raw in text.split_whitespace() {
        let folded = prefold_search_text(raw);
        let (negated, body) = match folded.strip_prefix('-') {
            Some(rest) if !rest.is_empty() => (true, rest),
            _ => (false, folded.as_str()),
        };
        for word in normalize(body).split_whitespace() {
            out.push((word.to_string(), negated));
        }
    }
    out
}

/// Lightweight RU -> EN helper for Wallhaven natural-language queries.
///
/// Translates Cyrillic keywords via the bilingual concept/entity tables, strips local filter
/// tokens (`2k`, `16:9`, colors, etc. that are sent as URL params), and preserves Wallhaven
/// native syntax prefixes (`+tag`, `-tag`, `id:`, `like:`). Never blocks or rejects a query.
pub fn wallhaven_translate(text: &str) -> String {
    if text.trim().is_empty() || text.len() > 4096 {
        return String::new();
    }
    let lowered = prefold_search_text(text);
    let mut tokens: Vec<(String, String)> = Vec::new();
    for raw in lowered.split_whitespace() {
        if is_disallowed_selector_token(raw) {
            continue;
        }
        let (prefix, body) = split_wallhaven_prefix(raw);
        if is_disallowed_selector_token(body) {
            continue;
        }
        // Expand internal hyphens so hyphenated compounds match bilingual concept phrases.
        for piece in body.split('-').filter(|p| !p.is_empty()) {
            let cleaned = clean_wallhaven_token(piece);
            if cleaned.is_empty() || is_disallowed_selector_token(&cleaned) {
                continue;
            }
            tokens.push((prefix.to_string(), cleaned));
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let (prefix, body) = (&tokens[i].0, &tokens[i].1);
        // Preserve native Wallhaven selectors verbatim (`id:123`, `like:abc`, `@user`).
        if prefix.is_empty()
            && (body.starts_with("id:") || body.starts_with("like:") || body.starts_with('@'))
        {
            out.push(body.clone());
            i += 1;
            continue;
        }
        // Greedy longest phrase match (up to 4 tokens) BEFORE filter-token stripping so
        // phrases starting with a color word (`black hole`, `черная дыра`, `black and white`)
        // are not truncated to a bare color filter.
        let mut matched = false;
        if prefix.is_empty() {
            let max_n = tokens.len().saturating_sub(i).min(4);
            for n in (1..=max_n).rev() {
                if tokens[i..i + n].iter().any(|(p, _)| !p.is_empty()) {
                    continue;
                }
                let joined = tokens[i..i + n]
                    .iter()
                    .map(|(_, b)| b.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                if let Some(eng) = entity_search_form(&joined) {
                    out.push(eng.to_string());
                    i += n;
                    matched = true;
                    break;
                }
                if let Some(eng) = concept(&joined) {
                    out.push(naturalize_concept(eng).to_string());
                    i += n;
                    matched = true;
                    break;
                }
            }
        }
        if matched {
            continue;
        }
        if prefix.is_empty() && is_filter_token(body) {
            i += 1;
            continue;
        }
        // Single-token translation.
        let translated = if let Some(tone) = tone_search_term(body) {
            tone.to_string()
        } else if let Some(eng) = entity_search_form(body) {
            eng.to_string()
        } else if let Some(eng) = concept(body) {
            naturalize_concept(eng).to_string()
        } else if body.chars().any(|c| ('а'..='я').contains(&c)) {
            transliterate(body)
        } else {
            body.clone()
        };
        if translated.is_empty() {
            i += 1;
            continue;
        }
        out.push(format!("{prefix}{translated}"));
        i += 1;
    }
    // Order-invariant deterministic q= for cache-hit stability (Wallhaven ANDs terms).
    out.sort();
    out.join(" ")
}

fn is_disallowed_selector_token(raw: &str) -> bool {
    let (decoded, converged) = crate::url::percent_decode_fixpoint_checked(raw.trim());
    if !converged {
        return true;
    }
    let normalized: String = prefold_search_text(&decoded)
        .chars()
        .map(|c| match c {
            '\u{FF1A}' | '\u{A789}' | '\u{2236}' => ':',
            other => other,
        })
        .collect();
    let stripped = normalized.trim_start_matches(['+', '-', '~']);
    let Some((key, _)) = stripped.split_once(':') else {
        return false;
    };
    matches!(key, "rating" | "purity" | "score" | "order")
}

fn clean_wallhaven_token(tok: &str) -> String {
    tok.trim_matches(|c: char| !c.is_alphanumeric() && c != ':' && c != '@')
        .to_string()
}

/// Naturalize a few singular concept canonicals to the plural Wallhaven search phrasing.
fn naturalize_concept(name: &str) -> &str {
    match name {
        "mountain" => "mountains",
        "tree" => "trees",
        "flower" => "flowers",
        "cloud" => "clouds",
        "star" => "stars",
        "wave" => "waves",
        "forest" => "forests",
        _ => name,
    }
}

fn split_wallhaven_prefix(tok: &str) -> (&str, &str) {
    let mut idx = 0;
    for (i, c) in tok.char_indices() {
        if c == '+' || c == '-' {
            idx = i + c.len_utf8();
        } else {
            break;
        }
    }
    (&tok[..idx], &tok[idx..])
}

/// Shortest ASCII alias of an entity (e.g. `гоку` -> `goku`, `аниме` -> `anime`).
fn entity_search_form(phrase: &str) -> Option<&'static str> {
    for (forms, _) in ENTITIES {
        if forms.split('|').any(|f| f.eq_ignore_ascii_case(phrase)) {
            let mut best: Option<&'static str> = None;
            for alias in forms.split('|') {
                if alias.is_ascii() && best.is_none_or(|b| alias.len() < b.len()) {
                    best = Some(alias);
                }
            }
            if let Some(b) = best {
                return Some(b);
            }
            return forms.split('|').next();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorted_unique_bilingual_concepts_round_trip() {
        let mut prev = "";
        let mut seen = std::collections::BTreeSet::new();
        assert!(CONCEPTS.len() >= 150);
        for row in CONCEPTS {
            let name = row.split('|').next().unwrap();
            assert!(prev < name, "{prev} before {name}");
            assert!(row.contains(|c: char| ('а'..='я').contains(&c)));
            prev = name;
            for alias in row.split('|') {
                assert!(seen.insert(alias));
                assert_eq!(Query::parse(alias).terms()[0].name, name);
            }
        }
        for (forms, id) in ENTITIES {
            for alias in forms.split('|') {
                let q = Query::parse(alias);
                assert_eq!(q.terms().len(), 1);
                assert_eq!(q.terms()[0].tag_id, *id);
                assert_eq!(q.terms()[0].name, forms.split('|').next().unwrap());
            }
        }
    }

    #[test]
    fn normalizes_nfd_cyrillic_combining_marks_fullwidth_zwsp_and_encoded_selectors() {
        // NFD Russian й (и + U+0306) and ё (е + U+0308), Latin combining accent, fullwidth, ZWSP.
        assert_eq!(normalize("синии\u{0306}"), "синий");
        assert_eq!(normalize("те\u{0308}мные"), "темные");
        assert_eq!(normalize("cafe\u{0301}"), "cafe");
        assert_eq!(
            normalize("\u{ff14}\u{ff4b} \u{ff11}\u{ff16}\u{ff1a}\u{ff19} \u{ff03}\u{ff43}\u{ff43}\u{ff10}\u{ff10}\u{ff10}\u{ff10}"),
            "4k 16:9 #cc0000"
        );
        assert_eq!(normalize("го\u{200b}ку"), "гоку");

        let q = Query::parse("го\u{200b}ку \u{ff14}\u{ff4b} \u{ff11}\u{ff16}\u{ff1a}\u{ff19} синии\u{0306}");
        assert_eq!(q.resolution, Some(Resolution::FourK));
        assert_eq!(q.aspect, Some(Aspect::Wide));
        assert_eq!(q.color, Some(0x0066cc));
        assert_eq!(q.terms().len(), 1);
        assert_eq!(q.terms()[0].tag_id, Some(17286));

        // Double/triple percent-encoded and fullwidth colon selectors are stripped; fullwidth
        // minus matches ASCII negation consistently across `Query::parse` and `wallhaven_translate`.
        assert_eq!(
            wallhaven_translate("rating%253Aexplicit rating%25253Ansfw rating\u{ff1a}sfw горы"),
            "mountains"
        );
        let fw_neg = Query::parse("\u{ff0d}blue");
        assert_eq!(fw_neg.color, None);
        assert_eq!(fw_neg.wallhaven_query(), "-blue");
    }
}
