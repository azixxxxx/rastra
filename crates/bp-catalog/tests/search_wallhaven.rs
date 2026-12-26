use bp_catalog::connectors::{
    byok,
    wallhaven::{Category, Client, Edits, Purity, Search, Sorting, Transport, DEBOUNCE},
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
    assert_eq!(s.url(),"https://wallhaven.cc/api/v1/search?q=id:17286&categories=010&purity=100&sorting=favorites&page=1&atleast=2560x1440&ratios=16x10&colors=0066cc");
    assert!(Search::new("аниме", 2)
        .url()
        .contains("q=id:1&categories=010&purity=100"));
    assert!(Search::new("Жужа аниме", 1)
        .url()
        .contains("q=zhuzha&categories=010"));
    assert!(Search::new("gojo", 1).url().contains("q=Satoru%20Gojo&"));
    let url = byok::wallhaven_url("гоку", 1, Some("private_mock_key"));
    assert_eq!(url, byok::wallhaven_url("гоку", 1, None));
    assert!(!url.contains("apikey"));
    assert!(Client::new(true, Some("evil\r\nX-Test: injected")).is_err());
    assert!(Client::new(false, None).is_err());
}

#[test]
fn visible_proofs_are_lazy_bound_to_card_cached_and_cancellable() {
    let mut client = Client::new(true, Some("private_mock_key")).unwrap();
    let mut api = Fake::default();
    let search = Search::new("гоку аниме 2к 16:10 blue", 1);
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
    assert!(client.page(&mut api, stale).is_err());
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
    assert!(client.verify(&mut api, &page, 0).is_err());
}

#[test]
fn unauthorized_drops_key_and_non_safe_access_without_retries() {
    let mut api = Fake::default();
    api.push(401, "private_mock_key");
    api.push(200, r#"{"data":{"id":1,"name":"anime"}}"#);
    let mut client = Client::new(true, Some("private_mock_key")).unwrap();
    let mut search = Search::new("anime", 1);
    search.purity = Purity::IncludeSketchy;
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
fn impossible_constraints_issue_no_requests() {
    let mut api = Fake::default();
    let mut client = Client::new(true, None).unwrap();
    for text in [
        "scene",
        "video",
        "shader",
        "dark",
        "light",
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
        .search(&mut api, Search::new("Жужа", 1))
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
