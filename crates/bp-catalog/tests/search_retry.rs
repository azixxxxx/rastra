//! Separate process so the process-wide cooldown cannot block other tests.
use bp_catalog::{
    connectors::wallhaven::{Client, Search, Transport},
    CatalogError, FetchRequest, FetchResponse,
};
use std::time::Duration;

#[test]
fn retry_after_blocks_all_clients_and_endpoints() {
    struct Throttled(u8);
    impl Transport for Throttled {
        fn get(
            &mut self,
            _: &FetchRequest,
        ) -> Result<(FetchResponse, Option<Duration>), CatalogError> {
            self.0 += 1;
            Ok((
                FetchResponse {
                    status: 429,
                    body: vec![],
                    final_url: String::new(),
                },
                Some(Duration::from_secs(120)),
            ))
        }
    }
    let mut api = Throttled(0);
    assert!(Client::new(true, None)
        .unwrap()
        .search(&mut api, Search::new("anime", 1))
        .unwrap_err()
        .to_string()
        .contains("429"));
    assert!(Client::new(true, None)
        .unwrap()
        .tag(&mut api, 1)
        .unwrap_err()
        .to_string()
        .contains("cooldown"));
    assert_eq!(api.0, 1);
}
