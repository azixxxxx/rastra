# Precision search and Wallhaven

The contract is [ADR-0009, sections 2 and 4](../adr/0009-catalog-v2-precision-search-and-virtualized-library.md). The search and connector modules use only the standard library and existing catalog helpers. No Wallhaven content belongs in a curated index.

## Local search

Parse once with `bp_catalog::search::Query::parse(text)`. Pass borrowed `SearchItem` rows to `query.search(&rows, wallhaven_enabled)`. Map the returned indices back to stable asset IDs before publishing a new UI generation. Use whole verified tags and source categories. Leave missing evidence empty. The bundled v1 entries have no verified character tags. Never infer those from titles, collections, attribution or substring matches.

* Unicode lowercase and Russian yo folding precede longest-phrase lookup. The sorted dictionary contains 187 concepts with explicit RU/EN forms. For example, “черная дыра” selects a single black hole tag. Unknown tokens each require a whole tag in the original spelling or deterministic transliteration. Only “wallpaper”, “wallpapers” and “обои” are filler. A blank query browses the catalog. Contradictions, punctuation-only input and queries over 1024 UTF-8 bytes fail closed.
* Both dimensions must meet the chosen minimum. 1080p, 2K and 4K mean 1920×1080, 2560×1440 and 3840×2160 respectively. Multiple minima select the largest. Ratios use actual width divided by height, with relative tolerances of 1% at 1.778 and 1.600 and 3% at 2.370.
* Kind is image, shader, video or scene. Dark means measured luma below 0.5. Light starts at 0.5. Named colors map to [Wallhaven palette](https://wallhaven.cc/help/api) entries. Both named colors and `#RRGGBB` require exact palette membership.
* “гоку” requires the canonical whole tag `Son Goku`. “аниме” requires verified category `anime`. For “гоку аниме” both must hold. Ranking by descending pixel count only runs on admitted rows, preserving source order on ties.
* Show `NO EXACT MATCHES` for `SearchOutcome::NoExactMatches`. Offer an inline enable action when `suggest_wallhaven` is true. Keep transport and invalid-response errors distinct from a successful empty search.

## Live worker integration

Wallhaven is off by default. Label it **Unverified Community Source**. Create a single `connectors::wallhaven::Client::new(enabled, optional_key)` per opt-in session and discard it when disabled or credentials change. Do not log request headers, request Debug values, response bodies or credentials.

1. Keep one `Edits` handle for the search field. Send `edits.schedule(Search::new(text, page))` to a background worker on edits. Set typed category, sorting and purity before scheduling. Call `edits.cancel()` on close. The worker debounces for 350 ms, checks generation before dispatch and discards stale completions. A synchronous in-flight GET may finish. Check the UI generation again before publishing.
2. Call `client.page(transport, job)` and schedule `client.verify(transport, &page, index)` only for visible positions. A page exposes candidate count only. Display only `Ok(Some(item))`. The blocking `client.search` convenience verifies a whole page and bypasses typing debounce.
3. Single verified anchors require matching numeric ID and name in `meta.query`. Only Son Goku (17286) and anime (1) have pinned IDs. Anime also forces `categories=010`. Multi-term and text anchors require exact tags on the same asset from `/w/{id}`. The worker rechecks dimensions, category, purity, palette and CDN hosts. Wallhaven provides no measured mean luma, so a luma constraint returns no remote cards. Non-image kinds also return none.
4. Implement `wallhaven::Transport::get` with the host's extended bounded GET. Pass the original HTTP status and optional `Retry-After` duration even for errors. Disable redirects and automatic retries. Enforce the supplied 512 KiB cap while streaming. Forward `X-API-Key` only to HTTPS on exact host `wallhaven.cc`. Download media separately without credentials. Public requests default to SFW. Sketchy and NSFW require explicit selection and authentication.
5. Search, detail and tag calls share a process-wide 1500 ms minimum spacing and rolling 45/minute ceiling. HTTP 429 blocks new dispatches for the supplied delay (60 s fallback). HTTP 401 clears the session key and cache and invalidates outstanding pages. No automatic retries. The session deduplicates responses by public URL in a bounded memory cache (128 entries, 2 MiB total, 15 minutes for search, 24 hours for proofs). Disk persistence and the application transport adapter are integration-owned.

The legacy BYOK functions delegate to the connector with a 4K minimum and default 16:9 ratio. The URL helper ignores its key argument. The one-shot wrapper uses `HttpFetcher`, which lacks Retry-After in the ADR base and cannot retain authentication state between calls. Use the session API for UI integration. The standalone parser handles unqueried SFW General metadata only.

## Verification

Run `cargo test -p bp-catalog` offline. The separately invoked `cargo test -p bp-catalog --test search_live -- --ignored --nocapture` uses curl with no credentials, redirects or retries. It issues exactly two search GETs on success, checks both anchors and every returned candidate, and downloads no image files. Run it under the project process-group timeout. Verification covers API evidence, not visual inspection of community uploads.
