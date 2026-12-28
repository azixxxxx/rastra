//! Offline unit tests and live smoke verification for Rastra v2.1 extra sources:
//! Alpha Coders API v4.0, Konachan.net, Poly Haven API, and ESA/Webb + ESA/Hubble + ESO feeds.

#![forbid(unsafe_code)]

use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bp_catalog::connectors::alphacoders::{
    self, AlphaCodersCategory, AlphaCodersClient, AlphaCodersEndpoint, AlphaCodersFilter,
    AlphaCodersRateLimiter, AlphaCodersSort, AlphaCodersTransport, RateLimitHeaders,
    ALPHACODERS_LICENSE, ALPHACODERS_SOURCE,
};
use bp_catalog::connectors::konachan::{
    self, KonachanClient, KonachanQuery, KonachanRateLimiter, KonachanSort, KONACHAN_LICENSE,
    KONACHAN_SOURCE,
};
use bp_catalog::connectors::polyhaven::{
    self, PolyHavenClient, ASSETS_URL as POLYHAVEN_ASSETS_URL, POLYHAVEN_CREDIT, POLYHAVEN_LICENSE,
    POLYHAVEN_SOURCE,
};
use bp_catalog::connectors::space_feeds::{
    self, SpaceFeedsClient, SpaceImageVariant, SpaceObservatory, ESA_HUBBLE_FEED_URL,
    ESA_WEBB_FEED_URL, ESO_FEED_URL, MAX_FEED_BYTES, SPACE_LICENSE,
};
use bp_catalog::fetcher::{FetchRequest, FetchResponse, HttpFetcher, MemoryFetcher};
use bp_catalog::url::{
    is_alphacoders_asset_url, is_catalog_asset_url, is_konachan_asset_url, is_polyhaven_asset_url,
    is_space_cdn_url, redact_url_for_log,
};
use bp_catalog::{
    is_license_allowed, CatalogError, ExtraSourceConfig, ExtraSourceDiscovery, ExtraSourceKind,
    ExtraSourceQuery, Origin,
};

// ============================================================================
// 1. Alpha Coders API v4.0 Tests
// ============================================================================

#[test]
fn alphacoders_urls_endpoints_and_category_presets() {
    let key = "ac_personal_key_123456";
    let contents_url = alphacoders::build_url(
        key,
        &AlphaCodersEndpoint::Contents { sort: AlphaCodersSort::HighestRated, page: 2 },
    )
    .unwrap();
    assert!(contents_url.starts_with("https://api.alphacoders.com/4.0/contents?"));
    assert!(contents_url.contains("content_type=wallpaper"));
    assert!(contents_url.contains("sort=highest_rated"));
    assert!(contents_url.contains("page=2"));
    // Redaction must hide auth parameter completely.
    let redacted = redact_url_for_log(&contents_url);
    assert!(!redacted.contains(key), "key leaked: {redacted}");
    assert!(redacted.contains("auth=[REDACTED]"), "{redacted}");

    let search_url = alphacoders::build_url(
        key,
        &AlphaCodersEndpoint::Search { term: "cyberpunk city".into(), page: 1 },
    )
    .unwrap();
    assert!(search_url.starts_with("https://api.alphacoders.com/4.0/search?"));
    assert!(search_url.contains("term=cyberpunk%20city"));

    let random_url = alphacoders::build_url(key, &AlphaCodersEndpoint::Random).unwrap();
    assert!(random_url.starts_with("https://api.alphacoders.com/4.0/random?"));

    // All 6 curated categories must produce valid search URLs.
    assert_eq!(AlphaCodersCategory::ALL.len(), 6);
    for cat in AlphaCodersCategory::ALL {
        let u = alphacoders::build_url(
            key,
            &AlphaCodersEndpoint::Search { term: cat.search_term().into(), page: 1 },
        )
        .unwrap();
        assert!(u.contains("term="), "{u}");
    }

    // Invalid keys and search terms rejected without echoing key.
    let bad_key_err = alphacoders::build_url("bad key!", &AlphaCodersEndpoint::Random)
        .unwrap_err()
        .to_string();
    assert!(!bad_key_err.contains("bad key!"), "{bad_key_err}");
    assert!(alphacoders::build_url(
        key,
        &AlphaCodersEndpoint::Search { term: "   ".into(), page: 1 },
    )
    .is_err());
    assert!(alphacoders::build_url(
        key,
        &AlphaCodersEndpoint::Search { term: "a".repeat(129), page: 1 },
    )
    .is_err());
    assert!(alphacoders::build_url(
        key,
        &AlphaCodersEndpoint::Search { term: "bad\nterm".into(), page: 1 },
    )
    .is_err());
}

#[test]
fn alphacoders_parsing_landscape_sfw_ssrf_and_pagination() {
    let payload = br#"{
        "success": true,
        "query_time": 0.012,
        "total_match": 90,
        "contents": [
            {
                "content_id": 1001,
                "content_type": "wallpaper",
                "name": "Neon Skyline 4K",
                "width": 3840,
                "height": 2160,
                "file_size": 2400000,
                "src": "https://images8.alphacoders.com/100/1001.jpg",
                "thumb_800": "https://images8.alphacoders.com/100/thumb-800-1001.webp",
                "submitted_by": { "id": 7, "name": "CyberArtist" }
            },
            {
                "content_id": 1002,
                "content_type": "wallpaper",
                "alt_text": "Portrait Phone Wallpaper",
                "width": 2160,
                "height": 3840,
                "src": "https://images2.alphacoders.com/100/1002.jpg"
            },
            {
                "content_id": 1003,
                "content_type": "wallpaper",
                "name": "Too Small",
                "width": 1280,
                "height": 720,
                "src": "https://images3.alphacoders.com/100/1003.jpg"
            },
            {
                "content_id": 1004,
                "content_type": "wallpaper",
                "name": "NSFW Blocked",
                "nsfw": true,
                "width": 3840,
                "height": 2160,
                "src": "https://images4.alphacoders.com/100/1004.jpg"
            },
            {
                "content_id": 1005,
                "content_type": "wallpaper",
                "name": "SSRF Spoofed Host",
                "width": 3840,
                "height": 2160,
                "src": "https://images8.alphacoders.com.evil.com/100/1005.jpg"
            },
            {
                "content_id": 1006,
                "content_type": "mobile_wallpaper",
                "name": "Wrong Content Type",
                "width": 2560,
                "height": 1440,
                "src": "https://images5.alphacoders.com/100/1006.jpg"
            },
            {
                "content_id": 1007,
                "content_type": "wallpaper",
                "tags": [{"name": "Supercar"}, {"name": "Night"}],
                "width": 2560,
                "height": 1440,
                "src": "https://images12.alphacoders.com/100/1007.jpg",
                "thumb_800": "https://evil.example/spoof.webp",
                "thumb": "https://mfiles.alphacoders.com/100/thumb-1007.jpg"
            }
        ]
    }"#;

    let endpoint = AlphaCodersEndpoint::Contents { sort: AlphaCodersSort::HighestRated, page: 1 };
    let page = alphacoders::parse_page(payload, &endpoint, AlphaCodersFilter::default(), None).unwrap();
    assert_eq!(page.source, ExtraSourceKind::AlphaCoders);
    assert_eq!(page.page, 1);
    assert!(page.has_more);
    assert_eq!(page.total, Some(90));
    assert_eq!(page.items.len(), 2);

    let first = &page.items[0];
    assert_eq!(first.id, "alphacoders-1001");
    assert_eq!(first.title, "Neon Skyline 4K");
    assert_eq!(first.width, 3840);
    assert_eq!(first.height, 2160);
    assert_eq!(first.source, ALPHACODERS_SOURCE);
    assert_eq!(first.license, ALPHACODERS_LICENSE);
    assert!(first.attribution.contains("CyberArtist"));
    assert_ne!(first.origin, Origin::Builtin);
    assert!(is_alphacoders_asset_url(&first.master_url));
    assert!(is_alphacoders_asset_url(&first.thumb_url));

    // Second item must ignore spoofed thumb_800 and fall back to verified mfiles thumb.
    let second = &page.items[1];
    assert_eq!(second.id, "alphacoders-1007");
    assert_eq!(second.title, "Supercar, Night");
    assert_eq!(second.thumb_url, "https://mfiles.alphacoders.com/100/thumb-1007.jpg");

    // 4K filter excludes the 2560x1440 item.
    let page_4k = alphacoders::parse_page(payload, &endpoint, AlphaCodersFilter::four_k(), None).unwrap();
    assert_eq!(page_4k.items.len(), 1);
    assert_eq!(page_4k.items[0].id, "alphacoders-1001");

    // Random endpoint always reports has_more = false.
    let rand_page =
        alphacoders::parse_page(payload, &AlphaCodersEndpoint::Random, AlphaCodersFilter::default(), None)
            .unwrap();
    assert!(!rand_page.has_more);
}

#[test]
fn alphacoders_key_redaction_and_rate_limit_headers_and_poison_recovery() {
    let secret = "AC_SuperSecretKey_998877";
    let limiter = Arc::new(Mutex::new(AlphaCodersRateLimiter::default()));
    let client = AlphaCodersClient::with_limiter(secret, limiter.clone()).unwrap();

    // Debug output must never leak the API key.
    let dbg = format!("{client:?}");
    assert!(!dbg.contains(secret), "client Debug leaked key: {dbg}");
    assert!(dbg.contains("<redacted>"));

    let cfg = ExtraSourceConfig {
        alphacoders_api_key: Some(secret.to_string()),
        konachan_opt_in: false,
        space_variant: SpaceImageVariant::Large,
    };
    let cfg_dbg = format!("{cfg:?}");
    assert!(!cfg_dbg.contains(secret), "config Debug leaked key: {cfg_dbg}");

    // Transport error containing raw key, uppercased key, URL auth param, and Authorization header.
    struct FailingTransport(String);
    impl AlphaCodersTransport for FailingTransport {
        fn get(
            &mut self,
            _req: &FetchRequest,
        ) -> Result<(FetchResponse, RateLimitHeaders), CatalogError> {
            Err(CatalogError::Fetch(self.0.clone()))
        }
    }
    let mut failing = FailingTransport(format!(
        "TLS error for https://api.alphacoders.com/4.0/contents?auth={secret}&page=1 with {}\r\nAuthorization: Bearer {secret}",
        secret.to_ascii_uppercase()
    ));
    let err = client
        .fetch_with_transport(
            &mut failing,
            &AlphaCodersEndpoint::Contents { sort: AlphaCodersSort::Newest, page: 1 },
        )
        .unwrap_err()
        .to_string();
    assert!(!err.contains(secret), "key leaked in error: {err}");
    assert!(
        !err.to_ascii_lowercase().contains(&secret.to_ascii_lowercase()),
        "case-folded key leaked: {err}"
    );
    assert!(!err.to_ascii_lowercase().contains("authorization:"), "header leaked: {err}");

    // Edge case: key containing "redacted" must terminate in O(n) without looping.
    let self_ref = alphacoders::sanitize_error_text("failed with REDACTED key", "redacted");
    assert_eq!(self_ref, "failed with [REDACTED] key");

    // Header parsing & enforcement: server lowers X-RateLimit-Limit to 2 and triggers 429 Retry-After.
    let parsed_hdrs = alphacoders::parse_rate_limit_headers(&[
        ("X-RateLimit-Limit".into(), "2".into()),
        ("X-RateLimit-Remaining".into(), "1".into()),
        ("Retry-After".into(), "15".into()),
    ]);
    assert_eq!(parsed_hdrs.limit, Some(2));
    assert_eq!(parsed_hdrs.remaining, Some(1));
    assert_eq!(parsed_hdrs.retry_after, Some(Duration::from_secs(15)));

    let mut rl = AlphaCodersRateLimiter::default();
    let t0 = Instant::now();
    assert!(rl.try_reserve_at(t0).is_ok());
    rl.record_response(t0, 200, RateLimitHeaders { limit: Some(2), remaining: Some(1), retry_after: None });
    assert_eq!(rl.limit_per_min(), 2);
    assert!(rl.try_reserve_at(t0 + Duration::from_secs(1)).is_ok());
    // 3rd request within 60s must fail immediately (non-blocking) with wait duration.
    let wait = rl.try_reserve_at(t0 + Duration::from_secs(2)).unwrap_err();
    assert!(wait >= Duration::from_secs(57));
    // After 429 with Retry-After: 30s, cooldown blocks immediately until t + 30s.
    rl.record_response(
        t0 + Duration::from_secs(61),
        429,
        RateLimitHeaders { limit: None, remaining: Some(0), retry_after: Some(Duration::from_secs(30)) },
    );
    assert!(rl.try_reserve_at(t0 + Duration::from_secs(70)).is_err());
    assert!(rl.try_reserve_at(t0 + Duration::from_secs(92)).is_ok());

    // Poison recovery on custom limiter AND process-wide global limiter.
    let poisoned_ref = limiter.clone();
    let _ = std::thread::spawn(move || {
        let _guard = poisoned_ref.lock().unwrap();
        panic!("intentional alphacoders limiter poison");
    })
    .join();
    assert!(limiter.lock().is_err(), "mutex should be poisoned");
    // Client must recover cleanly without panicking.
    let mut mem = MemoryFetcher::default();
    let endpoint = AlphaCodersEndpoint::Random;
    let url = alphacoders::build_url(secret, &endpoint).unwrap();
    mem.insert(&url, 200, br#"{"success":true,"contents":[]}"#.to_vec());
    let page = client.fetch(&mut mem, &endpoint).unwrap();
    assert!(page.items.is_empty());

    // Also prove process-wide global limiter recovers cleanly after poison.
    alphacoders::with_global_rate_limiter(|g| g.reset());
    let _ = std::thread::spawn(|| {
        alphacoders::with_global_rate_limiter(|_| panic!("poison global alphacoders"));
    })
    .join();
    alphacoders::with_global_rate_limiter(|g| {
        g.reset();
        assert!(g.try_reserve_at(Instant::now()).is_ok());
        g.reset();
    });
}

// ============================================================================
// 2. Konachan.net Tests
// ============================================================================

#[test]
fn konachan_query_sanitization_sfw_injection_and_opt_in() {
    // Opt-in is strictly required.
    assert!(matches!(KonachanClient::new(false), Err(CatalogError::License(_))));

    // Injection & unsafe rating override attempts must be stripped cleanly.
    let q = KonachanQuery::new(
        "rating:explicit -rating:safe scenery&limit=999 nsfw hentai sky?foo=1 order:random width:100 jdm_cars",
        2,
    )
    .with_sort(KonachanSort::Score)
    .with_limit(25);
    let url = q.url();
    assert!(url.starts_with("https://konachan.net/post.json?tags="), "{url}");
    assert!(url.contains("rating%3Asafe+width%3A%3E%3D1920+order%3Ascore"), "{url}");
    assert!(!url.contains("explicit"), "unsafe rating leaked: {url}");
    assert!(!url.contains("nsfw"), "{url}");
    assert!(!url.contains("hentai"), "{url}");
    assert!(!url.contains("limit=999"), "query injection leaked: {url}");
    assert!(!url.contains("foo=1"), "query injection leaked: {url}");
    assert!(url.contains("jdm_cars"), "{url}");
    assert!(url.ends_with("&limit=25&page=2"), "{url}");

    // Minimum width cannot be lowered below 1920.
    let clamped = KonachanQuery::new("scenery", 1).with_min_resolution(640, 480);
    assert!(clamped.url().contains("width%3A%3E%3D1920"));
}

#[test]
fn konachan_parsing_landscape_sfw_ssrf_and_rate_limiter() {
    let payload = br#"[
        {
            "id": 220877,
            "tags": "scenery night_sky stars landscape",
            "score": 1718,
            "file_size": 3111826,
            "file_url": "https://konachan.net/image/09d2/220877.png",
            "sample_url": "https://konachan.net/sample/09d2/220877.jpg",
            "preview_url": "https://konachan.net/data/preview/09/d2/220877.jpg",
            "rating": "s",
            "status": "active",
            "is_held": false,
            "width": 2560,
            "height": 1440
        },
        {
            "id": 220878,
            "tags": "scenery",
            "score": 900,
            "file_url": "https://konachan.net/image/aaaa/220878.png",
            "rating": "q",
            "status": "active",
            "width": 3840,
            "height": 2160
        },
        {
            "id": 220879,
            "tags": "portrait",
            "score": 800,
            "file_url": "https://konachan.net/image/bbbb/220879.png",
            "rating": "s",
            "status": "active",
            "width": 1920,
            "height": 2560
        },
        {
            "id": 220880,
            "tags": "spoofed",
            "score": 700,
            "file_url": "https://evil.konachan.net/image/cccc/220880.png",
            "rating": "s",
            "status": "active",
            "width": 3840,
            "height": 2160
        },
        {
            "id": 220881,
            "tags": "jdm_car city_lights",
            "score": 512,
            "file_url": "https://konachan.com/image/dddd/220881.jpg",
            "sample_url": "https://evil.example/bad.jpg",
            "preview_url": "https://konachan.com/data/preview/dd/dd/220881.jpg",
            "rating": "s",
            "status": "active",
            "width": 3840,
            "height": 2160
        }
    ]"#;

    let query = KonachanQuery::new("scenery", 1).with_limit(5);
    let page = konachan::parse_posts(payload, &query).unwrap();
    assert_eq!(page.raw_count, 5);
    assert!(page.has_more);
    assert_eq!(page.items.len(), 2);

    assert_eq!(page.items[0].id, "konachan-220877");
    assert_eq!(page.items[0].source, KONACHAN_SOURCE);
    assert_eq!(page.items[0].license, KONACHAN_LICENSE);
    assert_eq!(page.items[0].origin, Origin::OptInKonachan);
    assert!(is_konachan_asset_url(&page.items[0].master_url));
    assert_eq!(page.items[0].thumb_url, "https://konachan.net/sample/09d2/220877.jpg");
    assert!(page.items[0].attribution.contains("score 1718"));

    // Item 220881 drops spoofed sample_url and falls back to verified preview_url.
    assert_eq!(page.items[1].id, "konachan-220881");
    assert_eq!(page.items[1].thumb_url, "https://konachan.com/data/preview/dd/dd/220881.jpg");

    // Non-blocking 1 req/s limiter + User-Agent header + poison recovery.
    let mut rl = KonachanRateLimiter::default();
    let t0 = Instant::now();
    assert!(rl.try_reserve_at(t0).is_ok());
    assert!(rl.try_reserve_at(t0 + Duration::from_millis(500)).is_err());
    assert!(rl.try_reserve_at(t0 + Duration::from_secs(1)).is_ok());
    rl.record_status(t0 + Duration::from_secs(1), 429);
    assert!(rl.try_reserve_at(t0 + Duration::from_secs(3)).is_err());
    assert!(rl.try_reserve_at(t0 + Duration::from_secs(7)).is_ok());

    let limiter = Arc::new(Mutex::new(KonachanRateLimiter::default()));
    let poisoned = limiter.clone();
    let _ = std::thread::spawn(move || {
        let _g = poisoned.lock().unwrap();
        panic!("intentional konachan limiter poison");
    })
    .join();
    let client = KonachanClient::with_limiter(true, limiter).unwrap();
    let mut fetcher = MemoryFetcher::default();
    fetcher.insert(&query.url(), 200, payload.to_vec());
    let fetched = client.fetch(&mut fetcher, &query).unwrap();
    assert_eq!(fetched.items.len(), 2);
    assert!(fetcher.requests[0]
        .headers
        .iter()
        .any(|(k, v)| k == "User-Agent" && v == konachan::USER_AGENT));
    // Immediate second call hits non-blocking 1 req/s rate limit.
    let second_err = client.fetch(&mut fetcher, &query).unwrap_err();
    assert!(matches!(second_err, CatalogError::Fetch(_)));
}

// ============================================================================
// 3. Poly Haven API Tests
// ============================================================================

#[test]
fn polyhaven_backplates_only_cc0_attribution_ssrf_and_caching() {
    let assets_json = br#"{
        "hdri_only_no_bp": {
            "name": "Equirectangular Only",
            "categories": ["nature"],
            "tags": ["sky"],
            "backplates": false,
            "download_count": 99999,
            "thumbnail_url": "https://cdn.polyhaven.com/asset_img/thumbs/hdri_only.png"
        },
        "aarfontein_dirt_road": {
            "name": "Aarfontein Dirt Road",
            "categories": ["outdoor", "nature"],
            "tags": ["sun", "desert", "backplates"],
            "authors": { "Jarod Guest": "backplates", "Dario Barresi": "all" },
            "backplates": true,
            "download_count": 7243,
            "thumbnail_url": "https://cdn.polyhaven.com/asset_img/thumbs/aarfontein_dirt_road.png?width=256"
        },
        "kloppenheim_06": {
            "name": "Kloppenheim Sunset",
            "categories": ["skies", "nature"],
            "tags": ["sunset", "clouds"],
            "authors": { "Greg Zaal": "all" },
            "backplates": true,
            "download_count": 15000,
            "thumbnail_url": "https://cdn.polyhaven.org/asset_img/thumbs/kloppenheim_06.png"
        }
    }"#;

    let files_kloppenheim = br#"{
        "hdri": {
            "8k": { "exr": { "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/exr/8k/kloppenheim_06_8k.exr", "size": 90000000 } }
        },
        "tonemapped": {
            "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Tonemapped%20JPG/kloppenheim_06.jpg"
        },
        "backplates": {
            "10": {
                "jpg_plain": { "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/kloppenheim_06/jpg_plain/10.jpg", "size": 12000000 },
                "jpg_pretty": { "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/kloppenheim_06/jpg_pretty/10.jpg", "size": 11500000 }
            },
            "2": {
                "jpg_pretty": { "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/kloppenheim_06/jpg_pretty/2.jpg", "size": 10200000 }
            },
            "99": {
                "jpg_pretty": { "url": "https://evil.polyhaven.org/spoofed/99.jpg", "size": 1000000 }
            }
        }
    }"#;

    let files_aarfontein = br#"{
        "hdri": {
            "4k": { "hdr": { "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/hdr/4k/aarfontein.hdr" } }
        },
        "backplates": {
            "1": {
                "jpg_pretty": { "url": "https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/aarfontein_dirt_road/jpg_pretty/1.jpg", "size": 15078554 }
            }
        }
    }"#;

    // Equirectangular-only files response must yield ZERO items.
    let no_bp = polyhaven::parse_backplate_files(
        "hdri_only_no_bp",
        br#"{"hdri":{"4k":{"exr":{"url":"https://dl.polyhaven.org/x.exr"}}},"tonemapped":{"url":"https://dl.polyhaven.org/t.jpg"}}"#,
    )
    .unwrap();
    assert!(no_bp.is_empty(), "must never return equirectangular HDRIs");

    // Path traversal asset_id must be rejected.
    assert!(polyhaven::files_url("../etc/passwd").is_err());

    let mut fetcher = MemoryFetcher::default();
    fetcher.insert(POLYHAVEN_ASSETS_URL, 200, assets_json.to_vec());
    fetcher.insert(
        "https://api.polyhaven.com/files/kloppenheim_06",
        200,
        files_kloppenheim.to_vec(),
    );
    fetcher.insert(
        "https://api.polyhaven.com/files/aarfontein_dirt_road",
        200,
        files_aarfontein.to_vec(),
    );

    let mut client = PolyHavenClient::new();
    // Page 1 (1 set per page): highest download_count first (kloppenheim_06).
    let p1 = client.fetch_page(&mut fetcher, "", 1, 1, 5).unwrap();
    assert_eq!(p1.source, ExtraSourceKind::PolyHaven);
    assert_eq!(p1.page, 1);
    assert!(p1.has_more);
    assert_eq!(p1.total, Some(2));
    assert_eq!(p1.items.len(), 2, "spoofed shot 99 must be dropped");
    // Numeric shot ordering: shot 2 before shot 10.
    assert!(p1.items[0].master_url.ends_with("/jpg_pretty/2.jpg"));
    assert!(p1.items[1].master_url.ends_with("/jpg_pretty/10.jpg"));
    for item in &p1.items {
        assert_eq!(item.source, POLYHAVEN_SOURCE);
        assert_eq!(item.license, POLYHAVEN_LICENSE);
        assert_eq!(item.origin, Origin::Builtin);
        assert!(is_license_allowed(&item.license));
        assert!(is_catalog_asset_url(&item.master_url));
        assert!(is_polyhaven_asset_url(&item.master_url));
        assert!(is_polyhaven_asset_url(&item.thumb_url));
        assert!(item.attribution.contains(POLYHAVEN_CREDIT));
        assert!(item.attribution.contains(POLYHAVEN_LICENSE));
        assert!(item.attribution.contains("Greg Zaal"));
    }

    // Page 2 must reuse cached assets?t=hdris (only 1 new HTTP fetch for files/aarfontein_dirt_road).
    let reqs_before_p2 = fetcher.requests.len();
    let p2 = client.fetch_page(&mut fetcher, "", 2, 1, 2).unwrap();
    assert_eq!(fetcher.requests.len(), reqs_before_p2 + 1);
    assert!(!p2.has_more);
    assert_eq!(p2.items.len(), 1);
    assert!(p2.items[0].attribution.contains("Jarod Guest"));
    assert!(p2.items[0].attribution.contains(POLYHAVEN_CREDIT));
    // Every Poly Haven request carries the mandatory descriptive User-Agent.
    for req in &fetcher.requests {
        assert!(req
            .headers
            .iter()
            .any(|(k, v)| k == "User-Agent" && v == polyhaven::USER_AGENT));
    }
}

// ============================================================================
// 4. ESA/Webb + ESA/Hubble + ESO Space Feeds Tests
// ============================================================================

#[test]
fn space_feeds_rss_parser_entities_cdata_malformed_and_ssrf() {
    // Entity unescaping: single-pass, numeric decimal/hex, CDATA, invalid codepoints.
    assert_eq!(
        space_feeds::unescape_xml("ESA/Webb, NASA &amp; CSA &mdash; &#8217;&#x2605; &amp;lt;tag&gt; &quot;ok&quot;"),
        "ESA/Webb, NASA & CSA \u{2014} \u{2019}\u{2605} &lt;tag> \"ok\""
    );
    // NUL and surrogate numeric refs must not panic or decode to invalid chars.
    assert_eq!(space_feeds::unescape_xml("a&#0;b&#xD800;c&unknown;"), "a&#0;b&#xD800;c&unknown;");

    // Malformed XML inputs must never panic.
    for malformed in [
        b"" as &[u8],
        b"<rss><channel><item><title>unclosed",
        b"<item><title><![CDATA[unclosed cdata</item>",
        b"<item><enclosure url=\"unclosed",
        b"<<<<>>>>&&&&&;;;<item><!-- unclosed comment",
        b"<item><title>ok</title><enclosure url='https://cdn.eso.org/images/screen/a.jpg'/>",
    ] {
        let _ = space_feeds::parse_rss_items(malformed).unwrap();
    }

    // Oversized XML (> 2 MiB) rejected with SizeCap.
    let huge = vec![b' '; MAX_FEED_BYTES + 1];
    assert!(matches!(
        space_feeds::parse_rss_items(&huge),
        Err(CatalogError::SizeCap { .. })
    ));

    // Invalid UTF-8 rejected cleanly.
    assert!(matches!(
        space_feeds::parse_rss_items(&[0xff, 0xfe, 0xfd]),
        Err(CatalogError::Invalid(_))
    ));

    // Realistic ESA/Webb RSS with CDATA, entities, custom credit, and SSRF-spoofed item.
    let webb_xml = br#"<?xml version="1.0" encoding="utf-8"?>
    <rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/">
      <channel>
        <title>ESAWebb Images</title>
        <!-- comment with <item>ignored</item> -->
        <item>
          <title><![CDATA[Carina Nebula Cliffs & Cosmic Dust]]></title>
          <link>https://esawebb.org/images/weic2623a/</link>
          <description>&lt;p&gt;Infrared view of young stars.&lt;/p&gt;</description>
          <pubDate>Fri, 18 Dec 2026 14:00:00 +0100</pubDate>
          <enclosure url="https://cdn.esawebb.org/archives/images/screen/weic2623a.jpg" length="120000" type="image/jpeg"></enclosure>
        </item>
        <item>
          <title>Spoofed Enclosure</title>
          <link>https://esawebb.org/images/bad1/</link>
          <enclosure url="https://evil.example/archives/images/screen/bad1.jpg" type="image/jpeg" />
        </item>
        <item>
          <title>Cross-Observatory Host Rejected</title>
          <link>https://esawebb.org/images/bad2/</link>
          <enclosure url="https://cdn.eso.org/images/screen/bad2.jpg" type="image/jpeg" />
        </item>
      </channel>
    </rss>"#;

    let hubble_xml = br#"<?xml version="1.0" encoding="utf-8"?>
    <rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/">
      <channel>
        <item>
          <title>DS Tucanae A System</title>
          <link>https://esahubble.org/images/heic2615a/</link>
          <description>Hubble observation of an exoplanet.</description>
          <enclosure length="124615" type="image/jpeg" url="https://cdn.esahubble.org/archives/images/screen/heic2615a.jpg" />
        </item>
      </channel>
    </rss>"#;

    let eso_xml = r#"<?xml version="1.0" encoding="utf-8"?>
    <rss version="2.0" xmlns:media="http://search.yahoo.com/mrss/">
      <channel>
        <item>
          <title>Paranal Laser Guide Star</title>
          <link>https://www.eso.org/public/images/potw2649a/</link>
          <description>&lt;p&gt;Atacama night sky.&lt;/p&gt;&lt;p&gt;Credit: ESO/P. Horálek&lt;/p&gt;</description>
          <enclosure url="https://cdn.eso.org/images/screen/potw2649a.jpg" length="179000" type="image/jpeg"></enclosure>
        </item>
      </channel>
    </rss>"#
    .as_bytes();

    let webb_items = space_feeds::parse_observatory_feed(SpaceObservatory::EsaWebb, webb_xml).unwrap();
    assert_eq!(webb_items.len(), 1, "spoofed and cross-host enclosures must be dropped");
    assert_eq!(webb_items[0].title, "Carina Nebula Cliffs & Cosmic Dust");
    assert_eq!(
        webb_items[0].large_url,
        "https://cdn.esawebb.org/archives/images/large/weic2623a.jpg"
    );
    assert_eq!(
        webb_items[0].wallpaper5_url,
        "https://cdn.esawebb.org/archives/images/wallpaper5/weic2623a.jpg"
    );
    assert_eq!(webb_items[0].credit, "ESA/Webb, NASA & CSA");

    let hubble_items =
        space_feeds::parse_observatory_feed(SpaceObservatory::EsaHubble, hubble_xml).unwrap();
    assert_eq!(hubble_items.len(), 1);
    assert_eq!(
        hubble_items[0].large_url,
        "https://cdn.esahubble.org/archives/images/large/heic2615a.jpg"
    );
    assert_eq!(hubble_items[0].credit, "ESA/Hubble & NASA");

    let eso_items = space_feeds::parse_observatory_feed(SpaceObservatory::Eso, eso_xml).unwrap();
    assert_eq!(eso_items.len(), 1);
    assert_eq!(eso_items[0].large_url, "https://cdn.eso.org/images/large/potw2649a.jpg");
    assert_eq!(eso_items[0].wallpaper5_url, "https://cdn.eso.org/images/wallpaper5/potw2649a.jpg");
    // Verbatim Credit: line from description must be preserved unaltered!
    assert_eq!(eso_items[0].credit, "ESO/P. Horálek");

    // Test SpaceFeedsClient interleaving, caching, variant selection, and license checks.
    let mut fetcher = MemoryFetcher::default();
    fetcher.insert(ESA_WEBB_FEED_URL, 200, webb_xml.to_vec());
    fetcher.insert(ESA_HUBBLE_FEED_URL, 200, hubble_xml.to_vec());
    fetcher.insert(ESO_FEED_URL, 200, eso_xml.to_vec());

    let mut client = SpaceFeedsClient::new();
    let page = client
        .fetch_page(&mut fetcher, &SpaceObservatory::ALL, "", 1, 10, SpaceImageVariant::Large)
        .unwrap();
    assert_eq!(page.source, ExtraSourceKind::SpaceFeeds);
    assert_eq!(page.items.len(), 3);
    assert_eq!(page.total, Some(3));
    assert!(!page.has_more);
    for item in &page.items {
        assert_eq!(item.license, SPACE_LICENSE);
        assert_eq!(item.origin, Origin::Builtin);
        assert!(is_license_allowed(&item.license));
        assert!(is_catalog_asset_url(&item.master_url));
        assert!(is_space_cdn_url(&item.master_url));
        assert!(is_space_cdn_url(&item.thumb_url));
    }

    // Second call uses cached RSS feeds (zero extra fetches) and supports Wallpaper5 variant + keyword search.
    let req_count = fetcher.requests.len();
    let wp5 = client
        .fetch_page(
            &mut fetcher,
            &SpaceObservatory::ALL,
            "atacama",
            1,
            10,
            SpaceImageVariant::Wallpaper5,
        )
        .unwrap();
    assert_eq!(fetcher.requests.len(), req_count);
    assert_eq!(wp5.items.len(), 1);
    assert!(wp5.items[0].master_url.contains("/wallpaper5/potw2649a.jpg"));
}

// ============================================================================
// 5. Unified ExtraSourceDiscovery Facade Tests
// ============================================================================

#[test]
fn unified_discovery_facade_dispatches_and_enforces_policies() {
    assert_eq!(ExtraSourceKind::ALL.len(), 4);
    assert!(ExtraSourceKind::AlphaCoders.requires_api_key());
    assert!(ExtraSourceKind::AlphaCoders.requires_opt_in());
    assert!(!ExtraSourceKind::AlphaCoders.is_builtin_mit_safe());
    assert!(!ExtraSourceKind::Konachan.requires_api_key());
    assert!(ExtraSourceKind::Konachan.requires_opt_in());
    assert!(!ExtraSourceKind::Konachan.is_builtin_mit_safe());
    assert!(ExtraSourceKind::PolyHaven.is_builtin_mit_safe());
    assert_eq!(
        ExtraSourceKind::PolyHaven.required_attribution_banner(),
        Some(POLYHAVEN_CREDIT)
    );
    assert!(ExtraSourceKind::SpaceFeeds.is_builtin_mit_safe());
    assert!(ExtraSourceKind::SpaceFeeds.required_attribution_banner().is_some());

    let mut discovery = ExtraSourceDiscovery::new(ExtraSourceConfig::default());
    let mut fetcher = MemoryFetcher::default();

    // Missing Alpha Coders key and disabled Konachan opt-in must refuse cleanly with License error.
    assert!(matches!(
        discovery.fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &ExtraSourceQuery::default()),
        Err(CatalogError::License(_))
    ));
    assert!(matches!(
        discovery.fetch_page(&mut fetcher, ExtraSourceKind::Konachan, &ExtraSourceQuery::default()),
        Err(CatalogError::License(_))
    ));
    assert!(fetcher.requests.is_empty());

    // Zero-key built-in sources work immediately through the unified facade.
    fetcher.insert(
        POLYHAVEN_ASSETS_URL,
        200,
        br#"{"sky_set":{"name":"Alpine Sky","backplates":true,"download_count":10,"thumbnail_url":"https://cdn.polyhaven.com/asset_img/thumbs/sky_set.png"}}"#.to_vec(),
    );
    fetcher.insert(
        "https://api.polyhaven.com/files/sky_set",
        200,
        br#"{"backplates":{"01":{"jpg_pretty":{"url":"https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/sky_set/jpg_pretty/01.jpg","size":9000000}}}}"#.to_vec(),
    );
    let ph = discovery
        .fetch_page(&mut fetcher, ExtraSourceKind::PolyHaven, &ExtraSourceQuery::new("alpine", 1))
        .unwrap();
    assert_eq!(ph.items.len(), 1);
    assert_eq!(ph.items[0].license, "CC0-1.0");
}

#[test]
fn extra_source_discovery_propagates_alphacoders_429_retry_after_and_rate_limit_headers() {
    let secret = "AC_DiscoveryHeaderTest_221";
    let limiter = Arc::new(Mutex::new(AlphaCodersRateLimiter::default()));
    let mut discovery = ExtraSourceDiscovery::new(ExtraSourceConfig {
        alphacoders_api_key: Some(secret.to_string()),
        konachan_opt_in: false,
        space_variant: SpaceImageVariant::Large,
    })
    .with_alphacoders_limiter(limiter.clone());

    let url = alphacoders::build_url(
        secret,
        &AlphaCodersEndpoint::Contents { sort: AlphaCodersSort::HighestRated, page: 1 },
    )
    .unwrap();
    let mut fetcher = MemoryFetcher::default();
    fetcher.insert_with_headers(
        &url,
        429,
        Vec::new(),
        vec![
            ("X-RateLimit-Limit".into(), "4".into()),
            ("X-RateLimit-Remaining".into(), "0".into()),
            ("Retry-After".into(), "120".into()),
        ],
    );

    let err1 = discovery
        .fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &ExtraSourceQuery::default())
        .unwrap_err()
        .to_string();
    assert!(
        err1.contains("HTTP 429") && err1.contains("retry after 120s"),
        "expected server Retry-After: 120s to propagate through ExtraSourceDiscovery, got: {err1}"
    );
    assert_eq!(fetcher.requests.len(), 1);
    assert_eq!(limiter.lock().unwrap().limit_per_min(), 4);

    // Immediate follow-up request must be blocked locally by the cooldown without hitting the network.
    let err2 = discovery
        .fetch_page(&mut fetcher, ExtraSourceKind::AlphaCoders, &ExtraSourceQuery::default())
        .unwrap_err()
        .to_string();
    assert!(
        err2.contains("rate limit active"),
        "expected active cooldown on follow-up call, got: {err2}"
    );
    assert_eq!(
        fetcher.requests.len(),
        1,
        "cooldown must suppress network I/O before retry window expires"
    );

    // Also verify direct AlphaCodersTransport path with HTTP 200 + X-RateLimit-Remaining: 0.
    let limiter2 = Arc::new(Mutex::new(AlphaCodersRateLimiter::default()));
    let discovery2 = ExtraSourceDiscovery::new(ExtraSourceConfig {
        alphacoders_api_key: Some(secret.to_string()),
        konachan_opt_in: false,
        space_variant: SpaceImageVariant::Large,
    })
    .with_alphacoders_limiter(limiter2.clone());

    struct CountingHeaderTransport {
        calls: usize,
        headers: RateLimitHeaders,
    }
    impl AlphaCodersTransport for CountingHeaderTransport {
        fn get(
            &mut self,
            req: &FetchRequest,
        ) -> Result<(FetchResponse, RateLimitHeaders), CatalogError> {
            self.calls += 1;
            Ok((
                FetchResponse {
                    status: 200,
                    body: br#"{"success":true,"contents":[]}"#.to_vec(),
                    final_url: req.url.clone(),
                },
                self.headers,
            ))
        }
    }
    let mut transport = CountingHeaderTransport {
        calls: 0,
        headers: RateLimitHeaders {
            limit: Some(3),
            remaining: Some(0),
            retry_after: Some(Duration::from_secs(45)),
        },
    };
    let page = discovery2
        .fetch_alphacoders_with_transport(&mut transport, &ExtraSourceQuery::new("nebula", 1))
        .unwrap();
    assert!(page.items.is_empty());
    assert_eq!(transport.calls, 1);
    assert_eq!(limiter2.lock().unwrap().limit_per_min(), 3);

    let throttled = discovery2
        .fetch_alphacoders_with_transport(&mut transport, &ExtraSourceQuery::new("nebula", 1))
        .unwrap_err()
        .to_string();
    assert!(throttled.contains("rate limit active"), "{throttled}");
    assert_eq!(transport.calls, 1);
}

// ============================================================================
// 6. Live Network Smoke Verification (Run Explicitly via `-- --ignored`)
// ============================================================================

struct CurlFetcher;

impl HttpFetcher for CurlFetcher {
    fn fetch(&mut self, req: &FetchRequest) -> Result<FetchResponse, CatalogError> {
        let mut cmd = Command::new("curl");
        cmd.args([
            "-q",
            "--silent",
            "--show-error",
            "--max-time",
            "15",
            "--max-filesize",
            &req.max_bytes.to_string(),
            "-w",
            "%{http_code}",
        ]);
        for (name, value) in &req.headers {
            cmd.arg("-H").arg(format!("{name}: {value}"));
        }
        cmd.arg(&req.url);
        let output = cmd.output()?;
        if !output.status.success() {
            return Err(CatalogError::Fetch(format!(
                "curl failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )));
        }
        let mut body = output.stdout;
        if body.len() < 3 {
            return Err(CatalogError::Fetch("short curl response".into()));
        }
        let code_bytes = body.split_off(body.len() - 3);
        let status = std::str::from_utf8(&code_bytes)
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or_else(|| CatalogError::Fetch("invalid HTTP status code".into()))?;
        Ok(FetchResponse { status, body, final_url: req.url.clone() })
    }
}

#[test]
#[ignore = "live network smoke for Konachan, Poly Haven, ESA/Hubble/ESO, and Alpha Coders endpoint"]
fn live_konachan_polyhaven_space_feeds() {
    let mut fetcher = CurlFetcher;

    // 1. Konachan.net zero-key SFW landscape check
    konachan::with_global_rate_limiter(|g| g.reset());
    let k_client = KonachanClient::new(true).unwrap();
    let k_page = k_client
        .fetch(&mut fetcher, &KonachanQuery::new("", 1).with_limit(10))
        .expect("live Konachan request failed");
    println!("Konachan live: {} SFW landscape items (raw {})", k_page.items.len(), k_page.raw_count);
    assert!(!k_page.items.is_empty(), "expected >= 1 Konachan SFW landscape wallpaper");
    for item in &k_page.items {
        assert!(item.width >= 1920 && item.width > item.height);
        assert!(is_konachan_asset_url(&item.master_url));
    }

    // 2. Poly Haven zero-key CC0-1.0 rectilinear backplates check
    let mut ph_client = PolyHavenClient::new();
    let ph_page = ph_client
        .fetch_page(&mut fetcher, "", 1, 2, 2)
        .expect("live Poly Haven request failed");
    println!(
        "Poly Haven live: {} rectilinear backplates across {:?} total sets",
        ph_page.items.len(),
        ph_page.total
    );
    assert!(ph_page.total.unwrap_or(0) >= 100, "expected >= 100 backplate sets");
    assert!(!ph_page.items.is_empty());
    for item in &ph_page.items {
        assert_eq!(item.license, "CC0-1.0");
        assert!(item.attribution.contains(POLYHAVEN_CREDIT));
        assert!(item.master_url.contains("/Backplates/") && item.master_url.contains("/jpg_pretty/"));
        assert!(is_polyhaven_asset_url(&item.master_url));
    }

    // 3. ESA/Webb + ESA/Hubble + ESO zero-key CC-BY-4.0 RSS feeds check
    let mut sp_client = SpaceFeedsClient::new();
    for obs in SpaceObservatory::ALL {
        let items = sp_client
            .fetch_observatory(&mut fetcher, obs)
            .unwrap_or_else(|e| panic!("live {} feed failed: {e}", obs.display_name()));
        println!(
            "{} live: {} items (first: {} -> {})",
            obs.display_name(),
            items.len(),
            items[0].image_id,
            items[0].large_url
        );
        assert!(items.len() >= 5, "expected >= 5 items from {}", obs.display_name());
        assert!(is_space_cdn_url(&items[0].large_url));
        assert!(is_space_cdn_url(&items[0].wallpaper5_url));
        assert!(is_space_cdn_url(&items[0].screen_url));
        assert!(!items[0].credit.is_empty());
    }
    let merged = sp_client
        .fetch_page(&mut fetcher, &SpaceObservatory::ALL, "", 1, 12, SpaceImageVariant::Large)
        .unwrap();
    assert_eq!(merged.items.len(), 12);

    // 4. Alpha Coders API v4.0 live endpoint reachability + invalid_auth redaction proof
    let probe_key = "probe_invalid_key_000000";
    let ac_client = AlphaCodersClient::with_limiter(
        probe_key,
        Arc::new(Mutex::new(AlphaCodersRateLimiter::default())),
    )
    .unwrap();
    let ac_err = ac_client
        .contents(&mut fetcher, AlphaCodersSort::HighestRated, 1)
        .unwrap_err()
        .to_string();
    println!("Alpha Coders live probe response error: {ac_err}");
    assert!(ac_err.contains("invalid API key"), "unexpected response: {ac_err}");
    assert!(!ac_err.contains(probe_key), "probe key leaked: {ac_err}");
}

// ============================================================================
// 7. Regression Tests for D10/D11 Fixes
// ============================================================================

#[test]
fn space_feeds_rss_parser_is_linear_on_malformed_open_tags_and_handles_self_closing_items() {
    let payload = "<item ".repeat(512 * 1024 / 6);
    let start = Instant::now();
    let items = space_feeds::parse_rss_items(payload.as_bytes()).unwrap();
    let elapsed = start.elapsed();
    assert!(items.is_empty());
    assert!(elapsed < Duration::from_millis(100), "quadratic parse took {elapsed:?}");

    let xml = b"<rss><item/><item><title>ok</title><link>https://esawebb.org/images/weic2623a/</link></item></rss>";
    let parsed = space_feeds::parse_rss_items(xml).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].title, "ok");
}

#[test]
fn space_feeds_isolates_single_feed_failures_and_never_uses_large_enclosure_as_screen() {
    let webb = br#"<rss><channel><item><title>Webb Nebula One</title><link>https://esawebb.org/images/weic2623a/</link><enclosure url="https://cdn.esawebb.org/archives/images/large/weic2623a.jpg" type="image/jpeg"/></item></channel></rss>"#;
    let hubble = br#"<rss><channel><item><title>Hubble Galaxy One</title><link>https://esahubble.org/images/heic2615a/</link><enclosure url="https://cdn.esahubble.org/archives/images/screen/heic2615a.jpg" type="image/jpeg"/></item></channel></rss>"#;

    let parsed = space_feeds::parse_observatory_feed(SpaceObservatory::EsaWebb, webb).unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].screen_url, "https://cdn.esawebb.org/archives/images/screen/weic2623a.jpg");
    assert_ne!(parsed[0].screen_url, parsed[0].large_url);

    // ESO feed missing -> Webb + Hubble must still be returned.
    let mut fetcher = MemoryFetcher::default();
    fetcher.insert(ESA_WEBB_FEED_URL, 200, webb.to_vec());
    fetcher.insert(ESA_HUBBLE_FEED_URL, 200, hubble.to_vec());
    let mut client = SpaceFeedsClient::new();
    let page = client
        .fetch_page(&mut fetcher, &SpaceObservatory::ALL, "", 1, 10, SpaceImageVariant::Large)
        .unwrap();
    assert_eq!(page.items.len(), 2);

    // All feeds failing must still return Err.
    let mut empty = MemoryFetcher::default();
    let mut client2 = SpaceFeedsClient::new();
    assert!(client2
        .fetch_page(&mut empty, &SpaceObservatory::ALL, "", 1, 10, SpaceImageVariant::Large)
        .is_err());
}

#[test]
fn polyhaven_isolates_single_asset_manifest_failures() {
    let assets = br#"{
        "a_one": {"name":"Alpha","backplates":true,"download_count":20,"thumbnail_url":"https://cdn.polyhaven.com/asset_img/thumbs/a_one.png"},
        "b_two": {"name":"Beta","backplates":true,"download_count":10,"thumbnail_url":"https://cdn.polyhaven.com/asset_img/thumbs/b_two.png"}
    }"#;
    let b_files = br#"{"backplates":{"01":{"jpg_pretty":{"url":"https://dl.polyhaven.org/file/ph-assets/HDRIs/extra/Backplates/b_two/jpg_pretty/01.jpg","size":9000000}}}}"#;
    let mut fetcher = MemoryFetcher::default();
    fetcher.insert(POLYHAVEN_ASSETS_URL, 200, assets.to_vec());
    fetcher.insert("https://api.polyhaven.com/files/b_two", 200, b_files.to_vec());
    // files/a_one missing -> individual error isolated.
    let mut client = PolyHavenClient::new();
    let page = client.fetch_page(&mut fetcher, "", 1, 6, 2).unwrap();
    assert_eq!(page.items.len(), 1);
    assert!(page.items[0].id.contains("b-two"));

    // All asset manifests failing must still return Err.
    let mut fetcher_all_fail = MemoryFetcher::default();
    fetcher_all_fail.insert(POLYHAVEN_ASSETS_URL, 200, assets.to_vec());
    let mut client2 = PolyHavenClient::new();
    assert!(client2.fetch_page(&mut fetcher_all_fail, "", 1, 6, 2).is_err());
}

#[test]
fn alphacoders_secondary_sfw_filter_and_restricted_sort_enum() {
    let payload = br#"{
        "success": true,
        "contents": [
            {"content_id":2001,"content_type":"wallpaper","name":"Sunset Ridge","width":3840,"height":2160,"src":"https://images8.alphacoders.com/100/2001.jpg"},
            {"content_id":2002,"content_type":"wallpaper","name":"Nude Study","width":3840,"height":2160,"src":"https://images8.alphacoders.com/100/2002.jpg"},
            {"content_id":2003,"content_type":"wallpaper","name":"Clean Title","tags":[{"name":"nude"}],"width":3840,"height":2160,"src":"https://images8.alphacoders.com/100/2003.jpg"},
            {"content_id":2004,"content_type":"wallpaper","alt_text":"Explicit Beach","width":3840,"height":2160,"src":"https://images8.alphacoders.com/100/2004.jpg"},
            {"content_id":2005,"content_type":"wallpaper","name":"Quiet Lake","tags":[{"name":"Sunset"}],"width":3840,"height":2160,"src":"https://images8.alphacoders.com/100/2005.jpg"}
        ]
    }"#;
    let endpoint = AlphaCodersEndpoint::Contents { sort: AlphaCodersSort::Newest, page: 1 };
    let page = alphacoders::parse_page(payload, &endpoint, AlphaCodersFilter::default(), None).unwrap();
    let ids: Vec<&str> = page.items.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["alphacoders-2001", "alphacoders-2005"]);
    // Exhaustive match proves only documented sort values exist.
    match AlphaCodersSort::HighestRated {
        AlphaCodersSort::HighestRated | AlphaCodersSort::Newest => {}
    }
    assert_eq!(AlphaCodersSort::HighestRated.as_param(), "highest_rated");
    assert_eq!(AlphaCodersSort::Newest.as_param(), "newest");
}

#[test]
fn konachan_sanitization_cyrillic_unmatched_and_height_constraint() {
    assert_eq!(
        konachan::sanitize_user_tags("~rating:explicit +rating:explicit -rating:safe rating:explicit scenery"),
        vec!["scenery".to_string()]
    );
    assert_eq!(
        konachan::sanitize_user_tags("-scenery +night ~sky"),
        vec!["scenery".to_string(), "night".to_string(), "sky".to_string()]
    );

    let url = KonachanQuery::new("scenery", 1).url();
    assert!(url.contains("height%3A%3E%3D1080"), "{url}");
    let hi = KonachanQuery::new("scenery", 1).with_min_resolution(3840, 2160).url();
    assert!(hi.contains("width%3A%3E%3D3840"), "{hi}");
    assert!(hi.contains("height%3A%3E%3D2160"), "{hi}");

    let anime = KonachanQuery::new("аниме", 1);
    assert_eq!(anime.user_tags, vec!["anime".to_string()]);
    assert!(!anime.unmatched_tags);
    assert!(anime.url().contains("anime"));
    let hole = KonachanQuery::new("черная дыра", 1);
    assert_eq!(hole.user_tags, vec!["black".to_string(), "hole".to_string()]);

    let filtered = KonachanQuery::new("~rating:explicit", 1);
    assert!(filtered.unmatched_tags);
    let client = KonachanClient::new(true).unwrap();
    let mut fetcher = MemoryFetcher::default();
    let page = client.fetch(&mut fetcher, &filtered).unwrap();
    assert!(page.items.is_empty());
    assert!(fetcher.requests.is_empty(), "unmatched query must not hit unfiltered feed");

    let color_only = KonachanQuery::new("синие", 1);
    assert!(color_only.unmatched_tags);
}
