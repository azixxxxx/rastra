//! Explicit read-only smoke. No credentials, redirects, retries or media downloads.
use bp_catalog::connectors::wallhaven::{Client, Edits, Search, Transport};
use bp_catalog::{json, search::SearchOutcome, CatalogError, FetchRequest, FetchResponse};
use std::process::Command;
use std::time::{Duration, Instant};

#[derive(Default)]
struct PublicApi {
    starts: Vec<Instant>,
    count: usize,
}

impl Transport for PublicApi {
    fn get(
        &mut self,
        req: &FetchRequest,
    ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
        assert!(req.headers.is_empty());
        assert!(req.url.starts_with("https://wallhaven.cc/api/v1/search?"));
        assert!(self.starts.len() < 4);
        let now = Instant::now();
        if let Some(last) = self.starts.last() {
            assert!(now.duration_since(*last) >= Duration::from_millis(1500));
        }
        self.starts.push(now);
        let response = Command::new("curl")
            .args([
                "-q",
                "--silent",
                "--show-error",
                "--max-time",
                "15",
                "--max-filesize",
                &req.max_bytes.to_string(),
                "-w",
                "%{http_code}",
                &req.url,
            ])
            .output()?;
        assert!(
            response.status.success(),
            "curl exited with {}",
            response.status
        );
        let mut body = response.stdout;
        let code = body.split_off(body.len() - 3);
        assert_eq!(code, b"200", "HTTP {}", String::from_utf8_lossy(&code));
        let root = json::parse(&body)?;
        let rows = root.get("data").unwrap().as_array().unwrap();
        self.count = rows.len();
        let meta = root.get("meta").unwrap();
        println!(
            "{} HTTP 200 meta.query={} rows={} anime={} sfw={}",
            req.url,
            meta.get("query").unwrap().to_compact(),
            rows.len(),
            rows.iter()
                .filter(|v| v.str_field("category") == Some("anime"))
                .count(),
            rows.iter()
                .filter(|v| v.str_field("purity") == Some("sfw"))
                .count()
        );
        Ok((
            FetchResponse {
                status: 200,
                body,
                final_url: req.url.clone(),
            },
            None,
        ))
    }
}

#[test]
#[ignore = "live public Wallhaven requests, run explicitly"]
fn live_multi_word_and_toplist_are_single_request() {
    use bp_catalog::connectors::wallhaven::{Category, Purity, Sorting};
    use bp_catalog::search::Resolution;
    let mut client = Client::new(true, None).unwrap();
    let mut api = PublicApi::default();
    let t0 = Instant::now();
    let search = Search::new("cyberpunk city", 1);
    assert!(search.url().contains("q=city%20cyberpunk&"), "{}", search.url());
    let SearchOutcome::Matches(items) = client.search(&mut api, search).unwrap() else {
        panic!("no cyberpunk city results")
    };
    println!("cyberpunk city: admitted {} in {:?}", items.len(), t0.elapsed());
    assert!(!items.is_empty());
    assert_eq!(items.len(), api.count);
    assert_eq!(api.starts.len(), 1, "single search request only");

    let mut top = Search::new("", 1);
    top.category = Category::All;
    top.purity = Purity::Safe;
    top.sorting = Sorting::Toplist;
    top.query.resolution = Some(Resolution::FullHd);
    assert!(
        top.url().contains("q=&categories=111&purity=100&sorting=toplist&page=1&topRange=1M&atleast=1920x1080"),
        "{}",
        top.url()
    );
    let t1 = Instant::now();
    let SearchOutcome::Matches(items) = client.search(&mut api, top).unwrap() else {
        panic!("empty toplist feed")
    };
    println!("toplist: admitted {} in {:?}", items.len(), t1.elapsed());
    assert_eq!(items.len(), 24);
    assert_eq!(api.starts.len(), 2, "zero /w/{{id}} proof calls");
}

#[test]
#[ignore = "live public Wallhaven pagination and dark query test, run explicitly"]
fn live_pagination_page1_page2_and_dark_query() {
    use bp_catalog::connectors::wallhaven::{Category, Purity, Sorting, TopRange};
    use bp_catalog::search::Resolution;
    use std::collections::HashSet;

    let mut client = Client::new(true, None).unwrap();
    let mut api = PublicApi::default();
    let edits = Edits::default();

    let mut p1_search = Search::new("", 1).with_top_range(TopRange::Month1);
    p1_search.category = Category::All;
    p1_search.purity = Purity::Safe;
    p1_search.sorting = Sorting::Toplist;
    p1_search.query.resolution = Some(Resolution::FullHd);

    let p1 = client.page(&mut api, edits.schedule_immediate(p1_search.clone())).unwrap();
    assert!(!p1.is_empty(), "page 1 must not be empty");
    assert_eq!(p1.meta().current_page, 1);
    assert!(p1.meta().last_page > 1, "expected last_page > 1, got {:?}", p1.meta());
    assert!(p1.meta().total > 24, "expected total > 24, got {:?}", p1.meta());
    assert!(p1.has_next());
    let mut ids1 = HashSet::new();
    for i in 0..p1.len() {
        let card = client.verify_card(&mut api, &p1, i).unwrap().unwrap();
        ids1.insert(card.item.id);
    }

    let mut p2_search = p1_search;
    p2_search.page = 2;
    let p2 = client.page(&mut api, edits.schedule_immediate(p2_search)).unwrap();
    assert!(!p2.is_empty(), "page 2 must not be empty");
    assert_eq!(p2.meta().current_page, 2);
    assert!(p2.meta().last_page > 1);
    let mut ids2 = HashSet::new();
    for i in 0..p2.len() {
        let card = client.verify_card(&mut api, &p2, i).unwrap().unwrap();
        ids2.insert(card.item.id);
    }
    let overlap: usize = ids1.intersection(&ids2).count();
    assert!(overlap < ids2.len(), "page 1 and page 2 must return distinct cards");
    println!(
        "live pagination: page1={} cards, page2={} cards, overlap={}, last_page={}, total={}",
        ids1.len(),
        ids2.len(),
        overlap,
        p2.meta().last_page,
        p2.meta().total
    );

    // Verify `"dark"` query returns real Wallhaven results (v2.1 fix).
    let dark = Search::new("dark", 1);
    assert!(dark.url().contains("q=dark&"), "{}", dark.url());
    let dark_page = client.page(&mut api, edits.schedule_immediate(dark)).unwrap();
    assert!(!dark_page.is_empty(), "dark query must return real wallpapers");
    assert!(dark_page.meta().last_page > 1, "dark last_page={:?}", dark_page.meta());
    println!(
        "live dark query: {} cards, last_page={}, total={}",
        dark_page.len(),
        dark_page.meta().last_page,
        dark_page.meta().total
    );
}

#[test]
#[ignore = "two public Wallhaven requests, run explicitly"]
fn live_verified_goku_and_anime() {
    let mut client = Client::new(true, None).unwrap();
    let mut api = PublicApi::default();
    for (text, anchor) in [("гоку", "q=goku&"), ("аниме", "q=anime&categories=010&")] {
        let search = Search::new(text, 1);
        assert!(search.url().contains(anchor), "{}", search.url());
        let SearchOutcome::Matches(items) = client.search(&mut api, search).unwrap() else {
            panic!("no verified cards")
        };
        println!("{text}: admitted {}", items.len());
        assert_eq!(items.len(), api.count);
        assert!(!items.is_empty());
    }
    assert_eq!(api.starts.len(), 2);
}
