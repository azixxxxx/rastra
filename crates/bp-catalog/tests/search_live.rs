//! Explicit read-only smoke. No credentials, redirects, retries or media downloads.
use bp_catalog::connectors::wallhaven::{Client, Search, Transport};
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
        assert!(self.starts.len() < 2);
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
