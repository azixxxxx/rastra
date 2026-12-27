use bp_catalog::search::{
    normalize, transliterate, Aspect, Kind, Query, Resolution, SearchItem, SearchOutcome,
};

fn row<'a>(tags: &'a [&'a str]) -> SearchItem<'a> {
    SearchItem {
        width: 3840,
        height: 2160,
        kind: Kind::Image,
        luma: Some(0.3),
        colors: &[0x0066cc],
        category: Some("anime"),
        tags,
    }
}

#[test]
fn goku_rejects_black_jr_dragon_ball_landscapes_and_museum_art() {
    let target = SearchItem {
        width: 1920,
        height: 1080,
        ..row(&["Son Goku"])
    };
    let others = [
        row(&["Goku Black"]),
        row(&["Goku Jr."]),
        row(&["Son Goku Jr."]),
        row(&["Dragon Ball"]),
        row(&["landscape"]),
        row(&["museum", "art"]),
        row(&["son", "goku"]),
        row(&["goku"]),
        row(&[]),
    ];
    for text in ["гоку", "GOKU", "Son Goku", "Сон Гоку"] {
        let q = Query::parse(text);
        assert_eq!(q.terms()[0].tag_id, Some(17286));
        for other in others {
            assert!(!q.admits(&other), "{text}: {:?}", other.tags);
        }
        assert_eq!(
            q.search(&others, false),
            SearchOutcome::NoExactMatches {
                suggest_wallhaven: true
            }
        );
        assert_eq!(
            q.search(&others, true),
            SearchOutcome::NoExactMatches {
                suggest_wallhaven: false
            }
        );
        assert_eq!(
            q.search(&[others[0], target, others[1]], false),
            SearchOutcome::Matches(vec![1])
        );
    }
}

#[test]
fn anime_rejects_wrong_and_missing_category_even_with_tag() {
    for text in ["аниме", "anime"] {
        let q = Query::parse(text);
        assert_eq!(q.terms()[0].tag_id, Some(1));
        for category in [None, Some("general"), Some("people"), Some("anime art")] {
            assert!(!q.admits(&SearchItem {
                category,
                ..row(&["anime"])
            }));
        }
        assert!(q.admits(&row(&[])));
    }
}

#[test]
fn built_in_index_cannot_supply_unverified_characters() {
    let index = bp_catalog::builtin_index().unwrap();
    let rows: Vec<_> = index
        .entries
        .iter()
        .map(|e| SearchItem {
            width: e.width,
            height: e.height,
            luma: Some(e.luma),
            kind: Kind::Image,
            category: None,
            tags: &[],
            colors: &[],
        })
        .collect();
    assert!(!rows.is_empty());
    for text in ["гоку", "аниме", "гоку аниме", "Zelda"] {
        assert_eq!(
            Query::parse(text).search(&rows, false),
            SearchOutcome::NoExactMatches {
                suggest_wallhaven: true
            }
        );
    }
}

#[test]
fn normalization_and_longest_match_preserve_filters() {
    assert_eq!(
        normalize(" ТЁМНЫЕ, 16:9 / 16:10 21:9 1080p+ 2К+ 4K+ #Ab12eF"),
        "темные 16:9 16:10 21:9 1080p 2к 4k #ab12ef"
    );
    for (text, expected) in [
        ("черная дыра", "black hole"),
        ("BLACK AND WHITE", "monochrome"),
        ("северное сияние", "aurora borealis"),
        ("Goku Black", "Goku Black"),
        ("ночное небо", "night sky"),
    ] {
        let q = Query::parse(text);
        assert_eq!(q.terms().len(), 1);
        assert_eq!(q.terms()[0].name, expected);
        assert_eq!(q.color, None);
        assert!(q.admits(&row(&[expected])));
    }
    assert!(Query::parse("лес горы").admits(&row(&["forest", "mountains"])));
    assert!(!Query::parse("лес горы").admits(&row(&["forest"])));
}

#[test]
fn transliteration_never_drops_unknown_terms() {
    assert_eq!(transliterate("Щука Ёж Юля Яша"), "shchuka ezh yulya yasha");
    let q = Query::parse("Гоку аниме Жужа");
    assert_eq!(q.terms().len(), 3);
    assert!(!q.admits(&row(&["Son Goku"])));
    assert!(!q.admits(&row(&["Son Goku", "Zhuzha Black"])));
    assert!(q.admits(&row(&["Son Goku", "Zhuzha"])));
    assert!(q.admits(&row(&["Son Goku", "жужа"])));
    assert!(!q.admits(&SearchItem {
        category: Some("general"),
        ..row(&["Son Goku", "Zhuzha"])
    }));
    for name in [
        "наруто",
        "Berserk",
        "gojo",
        "luffy",
        "Sasuke",
        "Ichigo",
        "Miku",
        "Evangelion",
        "Zelda",
    ] {
        let q = Query::parse(name);
        assert!(q.terms()[0].tag_id.is_none());
        assert!(!q.admits(&row(&["anime"])));
    }
}

#[test]
fn resolution_and_aspect_use_actual_axes() {
    for (text, size) in [
        ("1080p+", Resolution::FullHd),
        ("2К", Resolution::TwoK),
        ("2k+", Resolution::TwoK),
        ("4к+", Resolution::FourK),
        ("4K 2к", Resolution::FourK),
    ] {
        let q = Query::parse(text);
        let (width, height) = size.dimensions();
        assert_eq!(q.resolution, Some(size));
        assert!(q.admits(&SearchItem {
            width,
            height,
            ..row(&[])
        }));
        assert!(!q.admits(&SearchItem {
            width: width - 1,
            height,
            ..row(&[])
        }));
        assert!(!q.admits(&SearchItem {
            width,
            height: height - 1,
            ..row(&[])
        }));
    }
    for (w, h) in [(2560, 1080), (3440, 1440)] {
        assert!(Aspect::Ultrawide.matches(w, h));
    }
    assert!(Aspect::Tall.matches(2560, 1600));
    assert!(Aspect::Wide.matches(1920, 1080));
    assert!(Aspect::Tall.matches(1616, 1000));
    assert!(!Aspect::Tall.matches(1617, 1000));
    assert!(!Aspect::Wide.matches(0, 0));
    assert!(!Aspect::Wide.matches(u32::MAX, 1));
}

#[test]
fn missing_filters_and_contradictions_fail_closed() {
    let item = row(&["Son Goku"]);
    assert!(Query::parse("гоку аниме синие тёмные 16:9 4К+").admits(&item));
    assert!(Query::parse("dark #0066CC image").admits(&item));
    for text in [
        "светлые",
        "light",
        "red",
        "#0066cd",
        "16:10",
        "21:9",
        "video",
        "сцена",
        "шейдер",
        "dark light",
        "16:10 16:9",
        "blue red",
        "scene image",
        "!!!",
        &"x".repeat(1025),
    ] {
        assert!(!Query::parse(text).admits(&item), "{text}");
    }
    for (word, kind) in [
        ("video", Kind::Video),
        ("сцена", Kind::Scene),
        ("shader", Kind::Shader),
    ] {
        assert!(Query::parse(word).admits(&SearchItem { kind, ..item }));
    }
    for luma in [None, Some(f64::NAN), Some(-0.2), Some(1.1)] {
        for word in ["dark", "light"] {
            assert!(!Query::parse(word).admits(&SearchItem { luma, ..item }));
        }
    }
    assert!(!Query::parse("blue").admits(&SearchItem {
        colors: &[],
        ..item
    }));
}

#[test]
fn rank_only_eligible_rows_with_stable_ties() {
    let small = SearchItem {
        width: 1920,
        height: 1080,
        ..row(&["Son Goku"])
    };
    assert_eq!(
        Query::parse("гоку").search(
            &[small, row(&["landscape"]), row(&["Son Goku"]), small],
            true
        ),
        SearchOutcome::Matches(vec![2, 0, 3])
    );
}

#[test]
fn ten_thousand_rows_never_pad_a_single_verified_hit() {
    let mut rows = vec![row(&["dragon ball", "goku black", "goku jr", "landscape"]); 10_000];
    rows[9999] = row(&["son goku"]);
    assert_eq!(
        Query::parse("Гоку").search(&rows, false),
        SearchOutcome::Matches(vec![9999])
    );
}

#[test]
fn wallhaven_cards_without_luma_pass_dark_and_light_hard_filters() {
    let card = SearchItem {
        width: 3840,
        height: 2160,
        kind: Kind::Image,
        luma: None,
        colors: &[],
        category: Some("general"),
        tags: &[],
    };
    for q in ["dark", "light", "темные", "светлые", "dark forest"] {
        let parsed = Query::parse(q);
        assert!(parsed.matches_filters(&card), "{q} must not drop Wallhaven cards");
    }
    // Local verified search still requires measured luma for dark/light.
    assert!(!Query::parse("dark").admits(&card));
    assert!(!Query::parse("light").admits(&card));
}

#[test]
fn leading_hex_color_preserves_hash_and_fails_closed_on_invalid() {
    assert_eq!(normalize("#cc0000"), "#cc0000");
    let red = Query::parse("#cc0000");
    assert_eq!(red.color, Some(0xcc0000));
    let red_item = SearchItem {
        colors: &[0xcc0000],
        ..row(&["landscape"])
    };
    assert!(red.admits(&red_item));

    for bad in ["#0066cd", "#zzzzzz"] {
        assert_eq!(normalize(bad), bad);
        let q = Query::parse(bad);
        assert_eq!(q.color, None, "{bad}");
        assert!(q.terms().is_empty(), "{bad} must not become a tag term");
        assert!(!q.admits(&row(&["landscape"])), "{bad} must fail closed");
        assert!(!q.matches_filters(&SearchItem {
            luma: None,
            ..row(&["landscape"])
        }));
    }
}

#[test]
fn negated_tokens_never_create_positive_filters() {
    for (text, expected_q) in [
        ("-blue", "-blue"),
        ("-4k", "-4k"),
        ("-anime", "-anime"),
        ("-dark", "-dark"),
    ] {
        let q = Query::parse(text);
        assert_eq!(q.color, None, "{text}");
        assert_eq!(q.resolution, None, "{text}");
        assert!(!q.anime, "{text}");
        assert_eq!(q.dark, None, "{text}");
        assert!(q.terms().is_empty(), "{text}");
        assert_eq!(q.wallhaven_query(), expected_q, "{text}");
    }
    // Mixed negation keeps positive tokens working.
    let q = Query::parse("-anime -4k mountains");
    assert!(!q.anime);
    assert_eq!(q.resolution, None);
    assert_eq!(q.terms().len(), 1);
    assert_eq!(q.terms()[0].name, "mountain");
    assert_eq!(q.wallhaven_query(), "-4k -anime mountains");
}

#[test]
fn wallhaven_translate_matches_color_leading_phrases_before_filters() {
    assert_eq!(bp_catalog::search::wallhaven_translate("черная дыра"), "black hole");
    assert_eq!(bp_catalog::search::wallhaven_translate("black hole"), "black hole");
    assert_eq!(
        bp_catalog::search::wallhaven_translate("black and white"),
        "monochrome"
    );
    assert_eq!(
        bp_catalog::search::wallhaven_translate("черно-белые"),
        "monochrome"
    );
    assert_eq!(
        bp_catalog::search::wallhaven_translate("северное сияние, 4k"),
        "aurora borealis"
    );
}
