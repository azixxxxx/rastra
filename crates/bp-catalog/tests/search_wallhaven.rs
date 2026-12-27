use bp_catalog::connectors::{
    byok,
    wallhaven::{
        Categories, Category, Client, Edits, PageMeta, Purity, Search, Sorting, TopRange,
        Transport, DEBOUNCE,
    },
};
use bp_catalog::{search::SearchOutcome, CatalogError, FetchRequest, FetchResponse};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

const CARD: &str = r##"{"id":"abc123","category":"anime","purity":"sfw","dimension_x":2560,"dimension_y":1600,"colors":["#0066cc"],"path":"https://w.wallhaven.cc/full/ab/wallhaven-abc123.jpg"}"##;
const META: &str = r#"{"query":{"id":17286,"tag":"Son Goku"}}"#;

#[derive(Default)]
struct Fake {
    replies: VecDeque<(u16, String)>,
    requests: Vec<FetchRequest>,
}

impl Fake {
    fn push(&mut self, status: u16, body: &str) {
        self.replies.push_back((status, body.into()));
    }
}

impl Transport for Fake {
    fn get(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
        self.requests.push(req.clone());
        let Some((status, body)) = self.replies.pop_front() else {
            return Err(CatalogError::Fetch("unexpected mock request".into()));
        };
        Ok((
            FetchResponse {
                status,
                body: body.into_bytes(),
                final_url: req.url.clone(),
            },
            None,
        ))
    }
}

#[test]
fn typed_parameters_and_credential_free_wrappers() {
    let mut s = Search::new("Гоку аниме 2К+ 16:10 синие", 0);
    s.sorting = Sorting::Favorites;
    assert_eq!(s.url(),"https://wallhaven.cc/api/v1/search?q=anime%20goku&categories=010&purity=100&sorting=favorites&page=1&atleast=2560x1440&ratios=16x10&colors=0066cc");
    assert!(Search::new("аниме", 2)
        .url()
        .contains("q=anime&categories=010&purity=100"));
    assert!(Search::new("Жужа аниме", 1)
        .url()
        .contains("q=anime%20zhuzha&categories=010"));
    assert!(Search::new("gojo", 1).url().contains("q=gojo&"));
    // Natural multi-word queries pass ALL terms directly to q= (never a single anchor word).
    let multi = Search::new("cyberpunk neon city", 1).url();
    assert!(multi.contains("q=city%20cyberpunk%20neon&"), "{multi}");
    assert_eq!(
        Search::new("mountains lake", 1).url(),
        Search::new("lake mountains", 1).url()
    );
    // Default empty-query toplist feed is one single request with atleast=1920x1080.
    let mut top = Search::new("", 1);
    top.sorting = Sorting::Toplist;
    top.query.resolution = Some(bp_catalog::search::Resolution::FullHd);
    let top_url = top.url();
    assert!(
        top_url.contains("q=&categories=111&purity=100&sorting=toplist&page=1&topRange=1M&atleast=1920x1080"),
        "{top_url}"
    );
    let url = byok::wallhaven_url("гоку", 1, Some("private_mock_key"));
    assert_eq!(url, byok::wallhaven_url("гоку", 1, None));
    assert!(!url.contains("apikey"));
    assert!(Client::new(true, Some("evil\r\nX-Test: injected")).is_err());
    assert!(Client::new(false, None).is_err());
}

#[test]
fn default_search_is_instant_one_request_with_zero_proof_calls() {
    let mut client = Client::new(true, Some("private_mock_key")).unwrap();
    let mut api = Fake::default();
    api.push(200, &format!(r#"{{"meta":{{"query":{{"id":0,"tag":"any"}}}},"data":[{CARD}]}}"#));
    let edits = Edits::default();
    let job = edits.schedule(Search::new("cyberpunk city", 1));
    let page = client.page(&mut api, job).unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(api.requests.len(), 1, "search must be a single request");
    let card = client.verify_card(&mut api, &page, 0).unwrap().unwrap();
    assert_eq!(card.item.id, "wallhaven-abc123");
    assert_eq!(card.category, "anime");
    assert_eq!(card.colors, vec![0x0066cc]);
    assert_eq!(api.requests.len(), 1, "default mode must issue zero /w/{{id}} calls");
}

#[test]
fn visible_proofs_are_lazy_bound_to_card_cached_and_cancellable() {
    let mut client = Client::new(true, Some("private_mock_key")).unwrap();
    let mut api = Fake::default();
    let search = Search::new("гоку аниме 2к 16:10 blue", 1).with_exact_tags(true);
    api.push(200, &format!(r#"{{"meta":{META},"data":[{CARD},{CARD}]}}"#));
    let detail = CARD.replace(
        "}",
        r#","tags":[{"id":17286,"name":"Son Goku"},{"id":1,"name":"anime"}]}"#,
    );
    api.push(200, &format!(r#"{{"data":{detail}}}"#));
    let edits = Edits::default();
    let stale = edits.schedule(Search::new("жужа", 1));
    let start = Instant::now();
    let fresh = edits.schedule(search.clone());
    assert!(matches!(client.page(&mut api, stale), Err(CatalogError::Cancelled)));
    assert!(api.requests.is_empty());
    let page = client.page(&mut api, fresh).unwrap();
    assert!(start.elapsed() >= DEBOUNCE);
    assert_eq!(page.len(), 1);
    assert_eq!(api.requests.len(), 1);
    let card = client.verify(&mut api, &page, 0).unwrap().unwrap();
    assert_eq!(card.id, "wallhaven-abc123");
    assert_eq!(api.requests[1].url, "https://wallhaven.cc/api/v1/w/abc123");
    assert!(matches!(
        client.search(&mut api, search).unwrap(),
        SearchOutcome::Matches(_)
    ));
    assert_eq!(api.requests.len(), 2);
    for req in &api.requests {
        assert!(req.url.starts_with("https://wallhaven.cc/api/v1/"));
        assert!(!req.url.contains("private_mock_key"));
        assert_eq!(
            req.headers,
            [("X-API-Key".into(), "private_mock_key".into())]
        );
    }
    edits.cancel();
    assert!(matches!(
        client.verify(&mut api, &page, 0),
        Err(CatalogError::Cancelled)
    ));
}

#[test]
fn unauthorized_drops_key_and_nsfw_access_without_retries() {
    let mut api = Fake::default();
    api.push(401, "private_mock_key");
    api.push(200, r#"{"data":{"id":1,"name":"anime"}}"#);
    let mut client = Client::new(true, Some("private_mock_key")).unwrap();
    let mut search = Search::new("anime", 1);
    search.purity = Purity::IncludeNsfw;
    let err = client
        .search(&mut api, search.clone())
        .unwrap_err()
        .to_string();
    assert!(err.contains("401") && !err.contains("private_mock_key"));
    assert!(!client.authenticated());
    assert!(client.search(&mut api, search).is_err());
    assert_eq!(api.requests.len(), 1);
    assert_eq!(client.tag(&mut api, 1).unwrap(), "anime");
    assert!(api.requests[1].headers.is_empty());
}

#[test]
fn purity_policy_allows_sfw_and_sketchy_without_key_and_gates_nsfw_on_api_key() {
    let mut api = Fake::default();
    let sfw_card = CARD;
    let sketchy_card = CARD.replace("abc123", "ske123").replace("sfw", "sketchy");
    let nsfw_card = CARD.replace("abc123", "nsf123").replace("sfw", "nsfw");
    let body = format!(
        r#"{{"meta":{{"current_page":1,"last_page":2,"total":3,"seed":null}},"data":[{sfw_card},{sketchy_card},{nsfw_card}]}}"#
    );

    // Without API key: SFW works, Sketchy works, NSFW is rejected before any network call.
    let mut anon = Client::with_api_key(true, Some("   ".to_string())).unwrap();
    assert!(!anon.authenticated());
    let mut s_nsfw = Search::new("anime", 1);
    s_nsfw.purity = Purity::IncludeNsfw;
    assert!(anon.search(&mut api, s_nsfw.clone()).is_err());
    assert!(api.requests.is_empty(), "NSFW without API key must not hit network");

    api.push(200, &body);
    let mut s_sketchy = Search::new("anime", 1);
    s_sketchy.purity = Purity::IncludeSketchy;
    let SearchOutcome::Matches(items) = anon.search(&mut api, s_sketchy).unwrap() else {
        panic!("expected SFW+Sketchy matches");
    };
    assert_eq!(items.len(), 2, "NSFW card must be filtered out under IncludeSketchy");
    assert_eq!(api.requests[0].headers, Vec::new());

    // With personal API key: NSFW succeeds and sends X-API-Key header (never in URL or Debug).
    let secret = "wh_personal_key_XYZ987";
    let mut authed = Client::with_api_key(true, Some(secret.to_string())).unwrap();
    assert!(authed.authenticated());
    assert!(!format!("{authed:?}").contains(secret), "Client Debug leaked API key");
    api.push(200, &body);
    let SearchOutcome::Matches(all_items) = authed.search(&mut api, s_nsfw).unwrap() else {
        panic!("expected NSFW matches with API key");
    };
    assert_eq!(all_items.len(), 3);
    assert!(!api.requests[1].url.contains(secret));
    assert_eq!(api.requests[1].headers, vec![("X-API-Key".into(), secret.into())]);

    // Clearing the API key revokes NSFW access immediately.
    authed.set_api_key(None).unwrap();
    assert!(!authed.authenticated());
    let mut s_nsfw2 = Search::new("anime", 1);
    s_nsfw2.purity = Purity::IncludeNsfw;
    assert!(authed.search(&mut api, s_nsfw2).is_err());
}

#[test]
fn page_meta_top_range_all_sortings_categories_bitmask_and_random_seed() {
    // TopRange params & all 7 official sortings.
    for (range, expected) in [
        (TopRange::Day1, "1d"),
        (TopRange::Day3, "3d"),
        (TopRange::Week1, "1w"),
        (TopRange::Month1, "1M"),
        (TopRange::Month3, "3M"),
        (TopRange::Month6, "6M"),
        (TopRange::Year1, "1y"),
    ] {
        let mut s = Search::new("", 1).with_top_range(range);
        s.sorting = Sorting::Toplist;
        assert!(s.url().contains(&format!("&topRange={expected}")), "{}", s.url());
        assert_eq!(TopRange::parse(expected), Some(range));
    }
    assert_eq!(Sorting::DateAdded, Sorting::Latest);
    assert_eq!(Sorting::DateAdded, Sorting::Newest);
    for (sort, expected) in [
        (Sorting::Toplist, "toplist"),
        (Sorting::Hot, "hot"),
        (Sorting::DateAdded, "date_added"),
        (Sorting::Views, "views"),
        (Sorting::Favorites, "favorites"),
        (Sorting::Random, "random"),
        (Sorting::Relevance, "relevance"),
    ] {
        let mut s = Search::new("nebula", 2);
        s.sorting = sort;
        assert!(s.url().contains(&format!("&sorting={expected}&page=2")), "{}", s.url());
    }

    // Categories bitmask + atleast + ratios + color + seed (emitted ONLY for Random).
    let mask = Categories::GENERAL | Categories::ANIME;
    assert_eq!(mask.mask(), "110");
    let mut rand_s = Search::new("", 2)
        .with_categories(mask)
        .with_atleast(2560, 1440)
        .with_ratios("16x9,16x10")
        .with_color(0x0066cc)
        .with_seed("XyZ987");
    rand_s.sorting = Sorting::Random;
    let url = rand_s.url();
    assert!(url.contains("categories=110"), "{url}");
    assert!(url.contains("sorting=random&page=2"), "{url}");
    assert!(url.contains("atleast=2560x1440"), "{url}");
    assert!(url.contains("ratios=16x9,16x10"), "{url}");
    assert!(url.contains("colors=0066cc"), "{url}");
    assert!(url.contains("&seed=XyZ987"), "{url}");
    assert!(!url.contains("topRange="), "{url}");

    // Seed must not be emitted on non-Random sorting.
    let mut hot_s = rand_s.clone();
    hot_s.sorting = Sorting::Hot;
    assert!(!hot_s.url().contains("seed="));

    // schedule_immediate skips the 350 ms input debounce (verified on an offline impossible query
    // so the check never contends with the process-wide 1.5 s rate limiter in parallel tests).
    let mut api = Fake::default();
    let gen_card = CARD.replace("anime", "general").replace("abc123", "gen111");
    let ppl_card = CARD.replace("anime", "people").replace("abc123", "ppl222");
    api.push(
        200,
        &format!(
            r#"{{"meta":{{"current_page":2,"last_page":42,"total":1008,"seed":"XyZ987"}},"data":[{CARD},{gen_card},{ppl_card}]}}"#
        ),
    );
    let mut client = Client::new(true, None).unwrap();
    let edits = Edits::default();
    let start = Instant::now();
    let empty = client
        .page(&mut api, edits.schedule_immediate(Search::new("scene", 1)))
        .unwrap();
    assert!(empty.is_empty());
    assert!(
        start.elapsed() < DEBOUNCE,
        "schedule_immediate must not wait 350ms debounce"
    );

    // PageMeta parses current_page, last_page, total, seed.
    let page = client.page(&mut api, edits.schedule_immediate(rand_s)).unwrap();
    // People card dropped by 110 mask; General + Anime admitted.
    assert_eq!(page.len(), 2);
    assert!(page.has_next());
    assert_eq!(
        page.meta(),
        &PageMeta {
            current_page: 2,
            last_page: 42,
            total: 1008,
            seed: Some("XyZ987".into()),
        }
    );
}

#[test]
fn dark_and_light_queries_reach_wallhaven_and_admit_cards() {
    let mut api = Fake::default();
    let dark_card = CARD.replace("anime", "general").replace("abc123", "drk001");
    let body = format!(
        r#"{{"meta":{{"current_page":1,"last_page":10,"total":240,"seed":null}},"data":[{dark_card}]}}"#
    );
    let mut client = Client::new(true, None).unwrap();
    for (text, expected_q) in [
        ("dark", "q=dark&"),
        ("темные", "q=dark&"),
        ("light", "q=light&"),
        ("светлые", "q=light&"),
        ("dark cyberpunk", "q=cyberpunk%20dark&"),
    ] {
        let s = Search::new(text, 1);
        assert!(s.url().contains(expected_q), "{text} -> {}", s.url());
        api.push(200, &body);
        let SearchOutcome::Matches(items) = client.search(&mut api, s).unwrap() else {
            panic!("expected Wallhaven matches for {text:?}");
        };
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, "wallhaven-drk001");
    }
}

#[test]
fn impossible_constraints_issue_no_requests() {
    let mut api = Fake::default();
    let mut client = Client::new(true, None).unwrap();
    for text in [
        "scene",
        "video",
        "shader",
        "dark light",
        "16:10 16:9",
        "аниме",
    ] {
        let mut s = Search::new(text, 1);
        s.category = Category::General;
        assert_eq!(
            client.search(&mut api, s).unwrap(),
            SearchOutcome::NoExactMatches {
                suggest_wallhaven: false
            }
        );
    }
    // Empty category bitmask is also unsatisfiable.
    let empty_cats = Search::new("mountains", 1).with_categories(Categories::NONE);
    assert_eq!(
        client.search(&mut api, empty_cats).unwrap(),
        SearchOutcome::NoExactMatches {
            suggest_wallhaven: false
        }
    );
    assert!(api.requests.is_empty());
}

#[test]
fn unknown_entity_needs_exact_tag_even_when_server_returns_candidates() {
    let mut api = Fake::default();
    api.push(200, &format!(r#"{{"data":[{CARD}]}}"#));
    let detail = CARD.replace("}", r#","tags":[{"name":"Zhuzha Black"}]}"#);
    api.push(200, &format!(r#"{{"data":{detail}}}"#));
    let outcome = Client::new(true, None)
        .unwrap()
        .search(&mut api, Search::new("Жужа", 1).with_exact_tags(true))
        .unwrap();
    assert_eq!(
        outcome,
        SearchOutcome::NoExactMatches {
            suggest_wallhaven: false
        }
    );
    assert_eq!(api.requests.len(), 2);
}

#[test]
fn empty_page_without_anchor_metadata_is_a_real_empty_state() {
    let mut api = Fake::default();
    api.push(200, r#"{"data":[]}"#);
    let mut client = Client::new(true, None).unwrap();
    assert_eq!(
        client.search(&mut api, Search::new("гоку", 1)).unwrap(),
        SearchOutcome::NoExactMatches {
            suggest_wallhaven: false
        }
    );
    // Opt-in exact_tags mode still validates pinned `meta.query` on empty pages.
    let mut strict = Fake::default();
    strict.push(200, r#"{"data":[]}"#);
    let mut client2 = Client::new(true, None).unwrap();
    assert!(matches!(
        client2.search(&mut strict, Search::new("гоку", 1).with_exact_tags(true)),
        Err(CatalogError::Invalid(_))
    ));
    let mut ok = Fake::default();
    ok.push(200, &format!(r#"{{"meta":{META},"data":[]}}"#));
    let mut client3 = Client::new(true, None).unwrap();
    assert_eq!(
        client3
            .search(&mut ok, Search::new("гоку", 1).with_exact_tags(true))
            .unwrap(),
        SearchOutcome::NoExactMatches {
            suggest_wallhaven: false
        }
    );
}

#[test]
fn all_named_colors_match_wallhaven_29_color_palette() {
    // Official Wallhaven API v1 documented 29-color palette (wallhaven.cc/help/api).
    const PALETTE_29: [u32; 29] = [
        0x660000, 0x990000, 0xcc0000, 0xcc3333, 0xea4c88, 0x993399, 0x663399, 0x333399, 0x0066cc,
        0x0099cc, 0x66cccc, 0x77cc33, 0x669900, 0x336600, 0x666600, 0x999900, 0xcccc33, 0xffff00,
        0xffcc33, 0xff9900, 0xff6600, 0xcc6633, 0x996633, 0x663300, 0x000000, 0x999999, 0xcccccc,
        0xffffff, 0x424153,
    ];
    for (word, expected) in [
        ("red", 0xcc0000),
        ("blue", 0x0066cc),
        ("cyan", 0x0099cc),
        ("green", 0x669900),
        ("yellow", 0xffff00),
        ("pink", 0xea4c88),
        ("orange", 0xff9900),
        ("оранжевый", 0xff9900),
        ("purple", 0x663399),
        ("brown", 0x996633),
        ("коричневый", 0x996633),
        ("white", 0xffffff),
        ("gray", 0x999999),
        ("black", 0x000000),
    ] {
        let search = Search::new(word, 1);
        assert_eq!(search.query.color, Some(expected), "{word}");
        assert!(
            PALETTE_29.contains(&expected),
            "{word} -> {expected:06x} missing from Wallhaven 29-color palette"
        );
        assert!(
            search.url().contains(&format!("&colors={expected:06x}")),
            "{word}: {}",
            search.url()
        );
    }
}
