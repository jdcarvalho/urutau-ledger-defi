use super::*;
use chrono::Duration as CDuration;
use rust_decimal_macros::dec;
use serde_json::json;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn coins(n: usize) -> Vec<CoinRef> {
    (0..n)
        .map(|i| CoinRef {
            coin_id: format!("coin-{i}"),
            symbol: format!("C{i}"),
        })
        .collect()
}

fn market_json(ids: &[CoinRef]) -> serde_json::Value {
    json!(ids
        .iter()
        .map(|c| json!({
            "id": c.coin_id, "symbol": c.symbol.to_lowercase(), "current_price": 2.5,
            "market_cap": 1000000, "total_volume": 5000,
            "price_change_percentage_1h_in_currency": 0.1,
            "price_change_percentage_24h_in_currency": -1.25,
            "price_change_percentage_7d_in_currency": 3,
            "sparkline_in_7d": {"price": [1.0, 2.0, 2.5]},
            "image": "https://img/x.png"
        }))
        .collect::<Vec<_>>())
}

async fn mount_fx(server: &MockServer) {
    Mock::given(method("GET"))
        .and(path("/simple/price"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"bitcoin": {"usd": 100000, "brl": 500000}})),
        )
        .mount(server)
        .await;
}

#[tokio::test]
async fn hundred_assets_in_one_request_with_fiat_prices() {
    let server = MockServer::start().await;
    let cs = coins(100);
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .and(query_param("vs_currency", "usd"))
        .respond_with(ResponseTemplate::new(200).set_body_json(market_json(&cs)))
        .expect(1)
        .mount(&server)
        .await;
    mount_fx(&server).await;
    let svc = QuoteService::new(Box::new(CoinGecko::with_base(server.uri(), None)), None);
    let started = std::time::Instant::now();
    let out = svc
        .refresh(&cs, &["BRL".into()], &FxTable::default(), Utc::now())
        .await;
    assert!(started.elapsed().as_secs() < 3);
    assert_eq!(out.quotes.len(), 100);
    assert!(out.failed.is_empty());
    let q = &out.quotes[0];
    assert_eq!(q.prices["usd"], dec!(2.5));
    assert_eq!(q.prices["brl"], dec!(12.5));
    assert_eq!(q.change_24h, Some(dec!(-1.25)));
    assert_eq!(q.sparkline_7d.len(), 3);
    assert_eq!(out.fx.unwrap().per_usd["BRL"], dec!(5));
}

#[tokio::test]
async fn paginates_every_250_ids() {
    let server = MockServer::start().await;
    let cs = coins(300);
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(2)
        .mount(&server)
        .await;
    let cg = CoinGecko::with_base(server.uri(), None);
    cg.markets(&cs).await.unwrap();
}

#[tokio::test]
async fn reuses_cache_within_60_seconds() {
    let server = MockServer::start().await;
    let svc = QuoteService::new(Box::new(CoinGecko::with_base(server.uri(), None)), None);
    let now = Utc::now();
    svc.set_last_success(Some(now - CDuration::seconds(30)));
    let out = svc.refresh(&coins(1), &[], &FxTable::default(), now).await;
    assert!(out.from_cache);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn rate_limit_backs_off_and_keeps_cache() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "42"))
        .expect(1)
        .mount(&server)
        .await;
    let svc = QuoteService::new(Box::new(CoinGecko::with_base(server.uri(), None)), None);
    let now = Utc::now();
    let out = svc.refresh(&coins(2), &[], &FxTable::default(), now).await;
    assert_eq!(
        out.error,
        Some(QuoteError::RateLimited {
            retry_after_secs: 42
        })
    );
    assert_eq!(out.retry_after_secs, Some(42));
    assert_eq!(out.failed.len(), 2);
    assert!(
        out.quotes.is_empty(),
        "no quotes returned means the cache is untouched"
    );
    // Within the backoff window the provider is not called again.
    let again = svc
        .refresh(
            &coins(2),
            &[],
            &FxTable::default(),
            now + CDuration::seconds(10),
        )
        .await;
    assert_eq!(
        again.error.as_ref().map(|e| e.code()),
        Some("quotes.rate_limited")
    );
    assert!(again.retry_after_secs.unwrap() <= 32);
}

#[tokio::test]
async fn rate_limit_without_header_doubles_from_60s() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let svc = QuoteService::new(Box::new(CoinGecko::with_base(server.uri(), None)), None);
    let t0 = Utc::now();
    assert_eq!(
        svc.refresh(&coins(1), &[], &FxTable::default(), t0)
            .await
            .retry_after_secs,
        Some(60)
    );
    let t1 = t0 + CDuration::seconds(61);
    assert_eq!(
        svc.refresh(&coins(1), &[], &FxTable::default(), t1)
            .await
            .retry_after_secs,
        Some(120)
    );
}

#[tokio::test]
async fn falls_back_to_binance_with_cached_fx() {
    let cg = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&cg)
        .await;
    let bn = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/ticker/24hr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"symbol": "BTCUSDT", "lastPrice": "100000.00", "openPrice": "80000.00"},
            {"symbol": "ETHBTC", "lastPrice": "0.03", "openPrice": "0.03"}
        ])))
        .mount(&bn)
        .await;
    let svc = QuoteService::new(
        Box::new(CoinGecko::with_base(cg.uri(), None)),
        Some(Box::new(Binance::with_base(bn.uri()))),
    );
    let cs = vec![
        CoinRef {
            coin_id: "bitcoin".into(),
            symbol: "BTC".into(),
        },
        CoinRef {
            coin_id: "tether".into(),
            symbol: "USDT".into(),
        },
        CoinRef {
            coin_id: "obscure".into(),
            symbol: "OBS".into(),
        },
    ];
    let fx = FxTable::default().with("BRL", dec!(5));
    let out = svc.refresh(&cs, &["BRL".into()], &fx, Utc::now()).await;
    assert!(out.used_fallback);
    assert_eq!(out.error, Some(QuoteError::Http(500)));
    assert_eq!(out.failed, vec!["obscure".to_string()]);
    let btc = out.quotes.iter().find(|q| q.coin_id == "bitcoin").unwrap();
    assert_eq!(btc.prices["brl"], dec!(500000.00));
    assert_eq!(btc.change_24h, Some(dec!(25)));
}

#[tokio::test]
async fn history_and_chart() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/bitcoin/history"))
        .and(query_param("date", "15-01-2026"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"market_data": {"current_price": {"usd": 60000.5}}})),
        )
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/coins/bitcoin/market_chart"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"prices": [[1767225600000i64, 1.5], [1767312000000i64, 2]]})),
        )
        .mount(&server)
        .await;
    let cg = CoinGecko::with_base(server.uri(), Some("demo".into()));
    let p = cg
        .history_usd("bitcoin", NaiveDate::from_ymd_opt(2026, 1, 15).unwrap())
        .await
        .unwrap();
    assert_eq!(p, Some(dec!(60000.5)));
    let c = cg.chart("bitcoin", "BRL", 7).await.unwrap();
    assert_eq!(c.len(), 2);
    assert_eq!(c[1].p, dec!(2));
    let reqs = server.received_requests().await.unwrap();
    assert_eq!(reqs[0].headers.get("x-cg-demo-api-key").unwrap(), "demo");
}

#[tokio::test]
async fn catalog_merges_logos() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/list"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"id": "bitcoin", "symbol": "btc", "name": "Bitcoin"},
            {"id": "x", "symbol": "x", "name": "X"}
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!([{"id": "bitcoin", "image": "https://b.png", "market_cap_rank": 1}]),
        ))
        .mount(&server)
        .await;
    let cat = CoinGecko::with_base(server.uri(), None)
        .catalog()
        .await
        .unwrap();
    let btc = cat.iter().find(|c| c.id == "bitcoin").unwrap();
    assert_eq!(btc.symbol, "BTC");
    assert_eq!(btc.rank, Some(1));
    assert_eq!(btc.image.as_deref(), Some("https://b.png"));
}

#[tokio::test]
async fn coinmarketcap_requires_key_and_maps_by_symbol() {
    assert_eq!(
        CoinMarketCap::new(None)
            .markets(&coins(1))
            .await
            .unwrap_err(),
        QuoteError::MissingKey
    );
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/v2/cryptocurrency/quotes/latest"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"data": {"BTC": [
            {"id": 1, "cmc_rank": 1, "quote": {"USD": {"price": 99000.1, "percent_change_24h": 1.5, "market_cap": 2e12}}},
            {"id": 999, "cmc_rank": 3000, "quote": {"USD": {"price": 0.01}}}
        ]}})))
        .mount(&server)
        .await;
    let cmc = CoinMarketCap::with_base(server.uri(), Some("k".into()));
    let q = cmc
        .markets(&[CoinRef {
            coin_id: "bitcoin".into(),
            symbol: "BTC".into(),
        }])
        .await
        .unwrap();
    assert_eq!(q[0].coin_id, "bitcoin");
    assert_eq!(q[0].prices["usd"], dec!(99000.1));
}

/// Real network: `cargo test -p portfolio-quotes -- --ignored`
#[tokio::test]
#[ignore]
async fn live_coingecko_and_binance() {
    let cs = vec![
        CoinRef {
            coin_id: "bitcoin".into(),
            symbol: "BTC".into(),
        },
        CoinRef {
            coin_id: "ethereum".into(),
            symbol: "ETH".into(),
        },
    ];
    let svc = QuoteService::coingecko(None);
    let out = svc
        .refresh(
            &cs,
            &["BRL".into(), "EUR".into()],
            &FxTable::default(),
            Utc::now(),
        )
        .await;
    assert!(out.error.is_none(), "{:?}", out.error);
    assert_eq!(out.quotes.len(), 2);
    let btc = out.quotes.iter().find(|q| q.coin_id == "bitcoin").unwrap();
    assert!(btc.prices["brl"] > btc.prices["usd"]);
    assert!(!btc.sparkline_7d.is_empty());
    println!(
        "BTC usd={} brl={} 24h={:?}",
        btc.prices["usd"], btc.prices["brl"], btc.change_24h
    );
    let bn = Binance::new().markets(&cs).await.unwrap();
    assert_eq!(bn.len(), 2);
    println!("Binance BTC usd={}", bn[0].prices["usd"]);
}

#[tokio::test]
async fn binance_chart_uses_usdt_candles_close_price() {
    let bn = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .and(query_param("symbol", "BTCUSDT"))
        .and(query_param("interval", "4h"))
        .and(query_param("limit", "180"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            [
                1764892800000_i64,
                "90000.0",
                "91000.0",
                "89000.0",
                "90500.5",
                "10"
            ],
            [
                1764907200000_i64,
                "90500.5",
                "92000.0",
                "90000.0",
                "91800.0",
                "12"
            ]
        ])))
        .mount(&bn)
        .await;
    let pts = Binance::with_base(bn.uri())
        .chart_usd("btc", 30)
        .await
        .unwrap();
    assert_eq!(pts.len(), 2);
    assert_eq!(pts[0].p, dec!(90500.5));
    assert_eq!(pts[1].t.timestamp_millis(), 1764907200000);
}

#[tokio::test]
async fn quote_one_ignores_reuse_window_for_a_new_coin() {
    let server = MockServer::start().await;
    let cs = coins(2);
    // Batch with coin 0 only; then a single request for the new coin 1.
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .and(query_param("ids", cs[1].coin_id.as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(market_json(&cs[1..])))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(market_json(&cs[..1])))
        .mount(&server)
        .await;
    mount_fx(&server).await;
    let svc = QuoteService::new(Box::new(CoinGecko::with_base(server.uri(), None)), None);
    let now = Utc::now();
    svc.refresh(&cs[..1], &["BRL".into()], &FxTable::default(), now)
        .await;
    // Same second: a batch refresh would reuse the cache, the single quote does not.
    let q = svc
        .quote_one(&cs[1], &["BRL".into()], &FxTable::default(), now)
        .await
        .unwrap();
    assert_eq!(q.coin_id, cs[1].coin_id);
    assert_eq!(q.prices["usd"], dec!(2.5));
    assert_eq!(q.prices["brl"], dec!(12.5));
}

#[tokio::test]
async fn quote_one_uses_binance_first_without_touching_coingecko() {
    let cg = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .expect(0)
        .mount(&cg)
        .await;
    let bn = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/ticker/24hr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            {"symbol": "BTCUSDT", "lastPrice": "100000.00", "openPrice": "80000.00"}
        ])))
        .mount(&bn)
        .await;
    let svc = QuoteService::new(
        Box::new(CoinGecko::with_base(cg.uri(), None)),
        Some(Box::new(Binance::with_base(bn.uri()))),
    );
    let btc = CoinRef {
        coin_id: "bitcoin".into(),
        symbol: "BTC".into(),
    };
    let fx = FxTable::default().with("BRL", dec!(5));
    let q = svc
        .quote_one(&btc, &["BRL".into()], &fx, Utc::now())
        .await
        .unwrap();
    assert_eq!(q.prices["usd"], dec!(100000));
    assert_eq!(q.prices["brl"], dec!(500000));
}

#[tokio::test]
async fn quote_one_without_binance_pair_uses_coingecko_and_respects_backoff() {
    let cg = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "90"))
        .expect(1)
        .mount(&cg)
        .await;
    let bn = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/ticker/24hr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&bn)
        .await;
    let svc = QuoteService::new(
        Box::new(CoinGecko::with_base(cg.uri(), None)),
        Some(Box::new(Binance::with_base(bn.uri()))),
    );
    let coin = CoinRef {
        coin_id: "obscure-coin".into(),
        symbol: "OBSC".into(),
    };
    let now = Utc::now();
    for _ in 0..2 {
        // Second call: CoinGecko is in backoff and is not called again (expect(1)).
        let err = svc
            .quote_one(&coin, &[], &FxTable::default(), now)
            .await
            .unwrap_err();
        assert!(matches!(err, QuoteError::RateLimited { .. }));
    }
}

#[tokio::test]
async fn refresh_without_fiat_list_skips_the_fx_request() {
    let server = MockServer::start().await;
    let cs = coins(2);
    Mock::given(method("GET"))
        .and(path("/coins/markets"))
        .respond_with(ResponseTemplate::new(200).set_body_json(market_json(&cs)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/simple/price"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(0)
        .mount(&server)
        .await;
    let svc = QuoteService::new(Box::new(CoinGecko::with_base(server.uri(), None)), None);
    let cached = FxTable::default().with("BRL", dec!(5));
    let out = svc.refresh(&cs, &[], &cached, Utc::now()).await;
    assert!(out.fx.is_none());
    // Fiat prices still come from the cached FX table.
    assert_eq!(out.quotes[0].prices["brl"], dec!(12.5));
}

#[tokio::test]
async fn binance_candles_have_ohlcv_and_page_back() {
    use portfolio_core::api::CandleInterval;
    let bn = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/v3/klines"))
        .and(query_param("symbol", "BTCUSDT"))
        .and(query_param("interval", "1w"))
        .and(query_param("endTime", "1764892799999"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([[
            1764288000000_i64,
            "90000.0",
            "91000.0",
            "89000.0",
            "90500.5",
            "10.5"
        ]])))
        .mount(&bn)
        .await;
    let before = chrono::DateTime::from_timestamp_millis(1764892800000);
    let c = Binance::with_base(bn.uri())
        .candles_usd("btc", CandleInterval::W1, before)
        .await
        .unwrap();
    assert_eq!(c.len(), 1);
    assert_eq!((c[0].open, c[0].high), (dec!(90000), dec!(91000)));
    assert_eq!((c[0].low, c[0].close), (dec!(89000), dec!(90500.5)));
    assert_eq!(c[0].volume, Some(dec!(10.5)));
}

#[tokio::test]
async fn coingecko_candles_are_stamped_with_the_opening_time() {
    use portfolio_core::api::CandleInterval;
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/coins/bitcoin/ohlc"))
        .and(query_param("days", "30"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([[
            1764907200000i64,
            1.0,
            4.0,
            0.5,
            2.0
        ]])))
        .mount(&server)
        .await;
    let cg = CoinGecko::with_base(server.uri(), None);
    let c = cg.candles_usd("bitcoin", CandleInterval::H4).await.unwrap();
    assert_eq!(c[0].t.timestamp_millis(), 1764892800000);
    assert_eq!((c[0].high, c[0].low), (dec!(4), dec!(0.5)));
    assert_eq!(c[0].volume, None);
    // The free plan has no daily candles.
    assert!(cg.candles_usd("bitcoin", CandleInterval::D1).await.is_err());
}
