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

/// Lowercase, fold Russian yo and separate punctuation without splitting ratios or hex colors.
pub fn normalize(text: &str) -> String {
    let lower = text.to_lowercase().replace('ё', "е");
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
            if c == '#' {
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
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        match c {
            'а'..='я' => out.push_str(TABLE[c as usize - 'а' as usize]),
            'ё' => out.push('e'),
            _ => out.push(c),
        }
    }
    if out.is_empty() {
        text.to_lowercase()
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

fn color(word: &str) -> Option<u32> {
    Some(match word {
        "red" | "красный" | "красные" | "красная" | "красное" => {
            0xcc0000
        }
        "blue" | "синий" | "синие" | "синяя" | "синее" => 0x0066cc,
        "cyan" | "голубой" | "голубые" | "голубая" => 0x0099cc,
        "green" | "зеленый" | "зеленые" | "зеленая" | "зеленое" => {
            0x669900
        }
        "yellow" | "желтый" | "желтые" | "желтая" => 0xffff00,
        "pink" | "розовый" | "розовые" | "розовая" => 0xea4c88,
        "orange" | "оранжевый" | "оранжевые" | "оранжевая" => 0xff9900,
        "purple" | "violet" | "фиолетовый" | "фиолетовые" | "фиолетовая" => {
            0x663399
        }
        "brown" | "коричневый" | "коричневые" => 0x996633,
        "white" | "белый" | "белые" | "белая" | "белое" => 0xffffff,
        "gray" | "grey" | "серый" | "серые" | "серая" => 0x999999,
        "black" | "черный" | "черные" | "черная" | "черное" => 0,
        _ => {
            let rgb = word.strip_prefix('#')?;
            if rgb.len() != 6 {
                return None;
            }
            u32::from_str_radix(rgb, 16).ok()?
        }
    })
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
            "1080p" => Some(Resolution::FullHd),
            "2k" | "2к" => Some(Resolution::TwoK),
            "4k" | "4к" => Some(Resolution::FourK),
            _ => None,
        };
        if size.is_some() {
            self.resolution = self.resolution.max(size);
            return true;
        }
        self.conflict |= match word {
            "16:9" => conflicts(&mut self.aspect, Aspect::Wide),
            "16:10" => conflicts(&mut self.aspect, Aspect::Tall),
            "21:9" => conflicts(&mut self.aspect, Aspect::Ultrawide),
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
        let normalized = normalize(text);
        let words: Vec<_> = normalized.split_whitespace().collect();
        if words.is_empty() && !text.trim().is_empty() {
            query.conflict = true;
        }
        let mut remaining = words.as_slice();
        while !remaining.is_empty() {
            let word = remaining[0];
            let mut used = 1;
            let mut term = None;
            for n in (1..=remaining.len().min(4)).rev() {
                let phrase = remaining[..n].join(" ");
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
            remaining = &remaining[used..];
            if term.is_none() && query.filter_word(word) {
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
}
