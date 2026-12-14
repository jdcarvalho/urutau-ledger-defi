//! Integration tests against a mock GraphQL API and a mock JSON-RPC node, using the real
//! responses captured from the AaveKit API (tests/fixtures).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use alloy_primitives::{Address, U256};
use alloy_sol_types::{SolCall, SolValue};
use portfolio_core::defi::{Classification, DefiEventType};
use portfolio_defi::rpc::{
    IAaveOracle, IERC20Meta, IEnsRegistry, IEnsResolver, IPool, IPoolAddressesProvider,
    IUiPoolDataProviderV3,
};
use portfolio_defi::{AaveService, DefiError};
use rust_decimal_macros::dec;
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const USER: &str = "0x5e7a0c1d9b3f24e86a1c0d4b7f92e3a8c6b1d0f4";
const MAIN_MARKET: &str = "0x87870Bca3F3fD6335C3F4ce8392D69350B4fA4E2";

fn fixture(name: &str) -> Value {
    let p = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn body(req: &Request) -> Value {
    serde_json::from_slice(&req.body).unwrap()
}

fn rpc_result(id: &Value, hex: String) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "jsonrpc": "2.0", "id": id, "result": hex }))
}

fn hex(bytes: Vec<u8>) -> String {
    format!(
        "0x{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// GraphQL mock answering with the spike fixtures; history only for the main market.
async fn mount_graphql(server: &MockServer, history_calls: Arc<Mutex<Vec<Value>>>) {
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(move |req: &Request| {
            let b = body(req);
            let q = b["query"].as_str().unwrap_or_default();
            let r = &b["variables"]["r"];
            let resp = if q.contains("MarketsRequest") {
                fixture("markets.json")
            } else if q.contains("UserSuppliesRequest") {
                fixture("supplies.json")
            } else if q.contains("UserBorrowsRequest") {
                fixture("borrows.json")
            } else if q.contains("UserMarketStateRequest") {
                fixture("market_state.json")
            } else if q.contains("UserTransactionHistoryRequest") {
                history_calls.lock().unwrap().push(r.clone());
                if r["market"].as_str().unwrap().eq_ignore_ascii_case(MAIN_MARKET) {
                    fixture("history.json")
                } else {
                    json!({ "data": { "userTransactionHistory": { "items": [], "pageInfo": { "next": null, "prev": null } } } })
                }
            } else {
                json!({ "errors": [{ "message": "unknown query" }] })
            };
            ResponseTemplate::new(200).set_body_json(resp)
        })
        .mount(server)
        .await;
}

async fn mount_block_number(server: &MockServer) {
    Mock::given(method("POST"))
        .and(path("/rpc"))
        .respond_with(|req: &Request| {
            let b = body(req);
            rpc_result(&b["id"], "0x1955b23".into())
        })
        .mount(server)
        .await;
}

fn service(server: &MockServer) -> AaveService {
    let rpc: BTreeMap<String, String> =
        [("ethereum".to_string(), format!("{}/rpc", server.uri()))].into();
    AaveService::new(Some(format!("{}/graphql", server.uri())), rpc)
}

#[tokio::test]
async fn snapshot_maps_api_fixtures() {
    let server = MockServer::start().await;
    mount_graphql(&server, Default::default()).await;
    mount_block_number(&server).await;
    let snap = service(&server)
        .fetch_snapshot("acc", USER, &["ethereum".into()])
        .await
        .unwrap();

    assert_eq!(snap.source, "api");
    assert_eq!(snap.account_id, "acc");
    assert_eq!(snap.supplies.len(), 1);
    let s = &snap.supplies[0];
    assert_eq!(
        (s.asset.as_str(), s.amount, s.chain.as_str()),
        ("WBTC", dec!(0.84401386), "ethereum")
    );
    assert!(s.is_collateral);
    assert_eq!(s.market_name, "AaveV3Ethereum");
    let b = &snap.borrows[0];
    assert_eq!((b.asset.as_str(), b.amount), ("USDC", dec!(16875.72456)));
    assert_eq!(b.apy.round_dp(4), dec!(0.0419));

    assert_eq!(
        snap.markets.len(),
        1,
        "state only for markets with positions"
    );
    let m = &snap.markets[0];
    assert_eq!(m.health_factor.unwrap().round_dp(4), dec!(1.8059));
    assert_eq!(m.ltv, dec!(0.81));
    assert_eq!(m.liquidation_threshold, dec!(0.85));
    assert_eq!(m.total_debt_usd.round_dp(2), dec!(16872.19));
    assert_eq!(snap.blocks.get("ethereum"), Some(&0x1955b23));
    assert_eq!(snap.min_health_factor().unwrap().round_dp(2), dec!(1.81));
}

#[tokio::test]
async fn history_maps_fixture_and_is_idempotent() {
    let server = MockServer::start().await;
    let calls = Arc::new(Mutex::new(vec![]));
    mount_graphql(&server, calls.clone()).await;
    let svc = service(&server);

    let raw = fixture("history.json");
    let items = raw["data"]["userTransactionHistory"]["items"]
        .as_array()
        .unwrap();
    let non_collateral = items
        .iter()
        .filter(|i| i["__typename"] != "UserUsageAsCollateralTransaction")
        .count();
    assert_eq!(items.len(), 22);

    let evs = svc
        .fetch_history("acc", USER, &["ethereum".into()], None)
        .await
        .unwrap();
    assert_eq!(evs.len(), non_collateral);
    assert!(evs
        .iter()
        .all(|e| e.value_usd_at_date.is_none() && !e.reviewed && e.account_id == "acc"));
    assert!(
        evs.windows(2).all(|w| w[0].date <= w[1].date),
        "oldest first"
    );
    let first = &evs[0];
    assert_eq!(first.event_type, DefiEventType::Supply);
    assert_eq!(first.asset, "WBTC");
    assert_eq!(first.amount, dec!(0.7111778));
    assert_eq!(first.classification, Classification::Leverage);
    assert!(first.market.eq_ignore_ascii_case(MAIN_MARKET));
    let borrow = evs
        .iter()
        .find(|e| e.event_type == DefiEventType::Borrow)
        .unwrap();
    assert_eq!(borrow.classification, Classification::Leverage);
    assert_eq!(borrow.asset, "USDC");

    // Natural keys are unique and identical on re-sync (ids are new, keys are not).
    let keys: Vec<_> = evs.iter().map(|e| e.natural_key()).collect();
    let unique: std::collections::HashSet<_> = keys.iter().cloned().collect();
    assert_eq!(unique.len(), keys.len());
    let again = svc
        .fetch_history("acc", USER, &["ethereum".into()], None)
        .await
        .unwrap();
    assert_eq!(
        again.iter().map(|e| e.natural_key()).collect::<Vec<_>>(),
        keys
    );

    // Every Ethereum market of the fixture was queried, full history in ascending order.
    let calls = calls.lock().unwrap();
    assert_eq!(calls.len(), 8);
    assert!(calls
        .iter()
        .all(|c| c["orderBy"]["date"] == "ASC" && c["pageSize"] == "FIFTY" && c["user"] == USER));
}

fn tx_item(typename: &str, hash: &str, ts: &str, symbol: &str, addr: &str, amount: &str) -> Value {
    json!({
        "__typename": typename, "txHash": hash, "timestamp": ts,
        "amount": { "usdPerToken": "0", "usd": "0", "amount": { "value": amount, "decimals": 8, "raw": "0" } },
        "reserve": { "underlyingToken": { "symbol": symbol, "address": addr, "decimals": 8 } }
    })
}

fn page(items: Vec<Value>, next: Option<&str>) -> Value {
    json!({ "data": { "userTransactionHistory": { "items": items, "pageInfo": { "next": next, "prev": null } } } })
}

fn one_market() -> Value {
    json!({ "data": { "markets": [{ "name": "AaveV3Ethereum", "address": MAIN_MARKET, "chain": { "chainId": 1, "name": "Ethereum" } }] } })
}

#[tokio::test]
async fn history_paginates_with_cursor_and_filters_since() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(|req: &Request| {
            let b = body(req);
            let q = b["query"].as_str().unwrap();
            let r = &b["variables"]["r"];
            let resp = if q.contains("MarketsRequest") {
                one_market()
            } else if r["orderBy"]["date"] == "ASC" {
                match r.get("cursor").and_then(Value::as_str) {
                    None => page(
                        vec![
                            tx_item(
                                "UserSupplyTransaction",
                                "0xAA",
                                "2026-01-01T00:00:00+00:00",
                                "WBTC",
                                "0x01",
                                "1",
                            ),
                            // Two supplies of different assets in one transaction.
                            tx_item(
                                "UserSupplyTransaction",
                                "0xbb",
                                "2026-01-02T00:00:00+00:00",
                                "WBTC",
                                "0x01",
                                "2",
                            ),
                            tx_item(
                                "UserSupplyTransaction",
                                "0xbb",
                                "2026-01-02T00:00:00+00:00",
                                "USDC",
                                "0x02",
                                "5",
                            ),
                        ],
                        Some("c1"),
                    ),
                    Some("c1") => page(
                        vec![tx_item(
                            "UserWithdrawTransaction",
                            "0xcc",
                            "2026-02-01T00:00:00+00:00",
                            "WBTC",
                            "0x01",
                            "0.5",
                        )],
                        None,
                    ),
                    Some(_) => json!({ "errors": [{ "message": "bad cursor" }] }),
                }
            } else {
                // DESC: newest first; the second page must never be requested.
                match r.get("cursor").and_then(Value::as_str) {
                    None => page(
                        vec![
                            tx_item(
                                "UserWithdrawTransaction",
                                "0xcc",
                                "2026-02-01T00:00:00+00:00",
                                "WBTC",
                                "0x01",
                                "0.5",
                            ),
                            tx_item(
                                "UserBorrowTransaction",
                                "0xdd",
                                "2026-01-20T00:00:00+00:00",
                                "USDC",
                                "0x02",
                                "100",
                            ),
                            tx_item(
                                "UserSupplyTransaction",
                                "0xbb",
                                "2026-01-02T00:00:00+00:00",
                                "WBTC",
                                "0x01",
                                "2",
                            ),
                        ],
                        Some("d1"),
                    ),
                    Some(_) => json!({ "errors": [{ "message": "should have stopped" }] }),
                }
            };
            ResponseTemplate::new(200).set_body_json(resp)
        })
        .mount(&server)
        .await;
    let svc = service(&server);

    let all = svc
        .fetch_history("acc", USER, &["ethereum".into()], None)
        .await
        .unwrap();
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].tx_hash, "0xaa", "hashes are lowercased");
    let in_bb: Vec<_> = all
        .iter()
        .filter(|e| e.tx_hash == "0xbb")
        .map(|e| (e.asset.clone(), e.log_index))
        .collect();
    assert_eq!(in_bb.len(), 2);
    assert_ne!(
        in_bb[0].1, in_bb[1].1,
        "same tx and type get distinct log indexes"
    );

    let since = chrono::DateTime::parse_from_rfc3339("2026-01-15T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let recent = svc
        .fetch_history("acc", USER, &["ethereum".into()], Some(since))
        .await
        .unwrap();
    assert_eq!(
        recent.iter().map(|e| e.event_type).collect::<Vec<_>>(),
        vec![DefiEventType::Borrow, DefiEventType::Withdraw]
    );
}

#[tokio::test]
async fn has_history_reads_one_page_per_market() {
    let server = MockServer::start().await;
    let calls = Arc::new(Mutex::new(vec![]));
    mount_graphql(&server, calls.clone()).await;
    assert!(service(&server)
        .has_history(USER, &["ethereum".into()])
        .await
        .unwrap());
    assert!(
        calls
            .lock()
            .unwrap()
            .iter()
            .all(|r| r.get("cursor").is_none()),
        "never pages further"
    );

    let empty = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(|req: &Request| {
            let q = body(req)["query"].as_str().unwrap_or_default().to_string();
            let resp = if q.contains("MarketsRequest") {
                fixture("markets.json")
            } else {
                json!({ "data": { "userTransactionHistory": { "items": [], "pageInfo": { "next": null, "prev": null } } } })
            };
            ResponseTemplate::new(200).set_body_json(resp)
        })
        .mount(&empty)
        .await;
    assert!(!service(&empty)
        .has_history(USER, &["ethereum".into()])
        .await
        .unwrap());
}

#[tokio::test]
async fn rate_limit_maps_retry_after() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(429).insert_header("Retry-After", "7"))
        .mount(&server)
        .await;
    let err = service(&server)
        .fetch_history("acc", USER, &["ethereum".into()], None)
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            DefiError::RateLimited {
                retry_after_secs: 7
            }
        ),
        "{err:?}"
    );
    assert_eq!(err.code(), "defi.rate_limited");
}

#[tokio::test]
async fn graphql_errors_and_bad_input() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "errors": [{ "message": "boom" }] })),
        )
        .mount(&server)
        .await;
    let svc = service(&server);
    let err = svc
        .fetch_history("acc", USER, &["ethereum".into()], None)
        .await
        .unwrap_err();
    assert!(matches!(&err, DefiError::Api(m) if m == "boom"));
    assert_eq!(err.code(), "defi.api_unavailable");
    assert!(matches!(
        svc.fetch_history("acc", "0x12", &["ethereum".into()], None)
            .await,
        Err(DefiError::InvalidAddress(_))
    ));
    assert!(matches!(
        svc.fetch_history("acc", USER, &["solana".into()], None)
            .await,
        Err(DefiError::UnsupportedChain(_))
    ));
}

const WBTC: &str = "0x2260fac5e5542a773aa44fbcfedf7c193bc2c599";
const USDC: &str = "0xa0b86991c6218b36c1d19d4a2e9eb0ce3606eb48";
const ORACLE: &str = "0x54586be62e3c3580375ae3723c145253060ca0c2";

fn ray(n: u64, d: u64) -> U256 {
    U256::from(10u64).pow(U256::from(27)) * U256::from(n) / U256::from(d)
}

/// JSON-RPC node that answers the calls of the fallback path for one WBTC supply and one
/// USDC borrow, with canned ABI-encoded responses.
async fn mount_chain(server: &MockServer, seen: Arc<Mutex<Vec<String>>>) {
    Mock::given(method("POST"))
        .and(path("/rpc"))
        .respond_with(move |req: &Request| {
            let b = body(req);
            let id = &b["id"];
            if b["method"] == "eth_blockNumber" {
                return rpc_result(id, "0x10".into());
            }
            let to = b["params"][0]["to"].as_str().unwrap().to_lowercase();
            let data = b["params"][0]["data"].as_str().unwrap();
            let sel: [u8; 4] = {
                let h = &data[2..10];
                let v: Vec<u8> = (0..4).map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).unwrap()).collect();
                v.try_into().unwrap()
            };
            let wbtc: Address = WBTC.parse().unwrap();
            let usdc: Address = USDC.parse().unwrap();
            let arg_is = |a: &str| data.to_lowercase().contains(&a[2..]);
            let out: Vec<u8> = if sel == IUiPoolDataProviderV3::getUserReservesDataCall::SELECTOR {
                seen.lock().unwrap().push("getUserReservesData".into());
                let rs: Vec<(Address, U256, bool, U256)> = vec![
                    (wbtc, U256::from(100_000_000u64), true, U256::ZERO),
                    (usdc, U256::ZERO, false, U256::from(1_000_000_000u64)),
                    (Address::repeat_byte(9), U256::ZERO, false, U256::ZERO),
                ];
                (rs, U256::ZERO).abi_encode_params()
            } else if sel == IPoolAddressesProvider::getPriceOracleCall::SELECTOR {
                ORACLE.parse::<Address>().unwrap().abi_encode()
            } else if sel == IERC20Meta::symbolCall::SELECTOR {
                (if to == WBTC { "WBTC" } else { "USDC" }.to_string(),).abi_encode_params()
            } else if sel == IERC20Meta::nameCall::SELECTOR {
                (if to == WBTC { "Wrapped BTC" } else { "USD Coin" }.to_string(),).abi_encode_params()
            } else if sel == IERC20Meta::decimalsCall::SELECTOR {
                U256::from(if to == WBTC { 8u8 } else { 6u8 }).abi_encode()
            } else if sel == IAaveOracle::getAssetPriceCall::SELECTOR {
                assert_eq!(to, ORACLE);
                U256::from(if arg_is(WBTC) { 6_000_000_000_000u64 } else { 100_000_000u64 }).abi_encode()
            } else if sel == IPool::getReserveDataCall::SELECTOR {
                (U256::ZERO, ray(1, 1), ray(1, 100), ray(1, 1), ray(5, 100)).abi_encode_params()
            } else if sel == IPool::getReserveNormalizedIncomeCall::SELECTOR {
                ray(101, 100).abi_encode()
            } else if sel == IPool::getReserveNormalizedVariableDebtCall::SELECTOR {
                ray(11, 10).abi_encode()
            } else if sel == IPool::getUserAccountDataCall::SELECTOR {
                seen.lock().unwrap().push("getUserAccountData".into());
                (
                    U256::from(6_060_000_000_000u64),
                    U256::from(110_000_000_000u64),
                    U256::ZERO,
                    U256::from(8500u64),
                    U256::from(8100u64),
                    U256::from(46_827_272_727_272_727_272u128),
                )
                    .abi_encode_params()
            } else if sel == IEnsRegistry::resolverCall::SELECTOR {
                Address::repeat_byte(0x42).abi_encode()
            } else if sel == IEnsResolver::addrCall::SELECTOR {
                USER.parse::<Address>().unwrap().abi_encode()
            } else {
                return ResponseTemplate::new(200).set_body_json(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": "execution reverted" } }));
            };
            rpc_result(id, hex(out))
        })
        .mount(server)
        .await;
}

#[tokio::test]
async fn api_down_falls_back_to_rpc() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;
    let seen = Arc::new(Mutex::new(vec![]));
    mount_chain(&server, seen.clone()).await;

    let snap = service(&server)
        .fetch_snapshot("acc", USER, &["ethereum".into()])
        .await
        .unwrap();
    assert_eq!(snap.source, "rpc");
    assert!(seen
        .lock()
        .unwrap()
        .contains(&"getUserReservesData".to_string()));
    assert_eq!(snap.supplies.len(), 1, "empty reserves are skipped");
    let s = &snap.supplies[0];
    assert_eq!(
        (s.asset.as_str(), s.amount, s.usd_per_token),
        ("WBTC", dec!(1.01), dec!(60000))
    );
    assert_eq!(s.usd, dec!(60600));
    assert!(s.is_collateral);
    assert_eq!(s.apy.round_dp(4), dec!(0.0101), "1% APR ≈ 1.005% APY");
    let b = &snap.borrows[0];
    assert_eq!(
        (b.asset.as_str(), b.amount, b.usd),
        ("USDC", dec!(1100), dec!(1100))
    );
    let m = &snap.markets[0];
    assert_eq!(m.market_name, "AaveV3Ethereum");
    assert_eq!(
        (m.total_collateral_usd, m.total_debt_usd, m.net_worth_usd),
        (dec!(60600), dec!(1100), dec!(59500))
    );
    assert_eq!((m.ltv, m.liquidation_threshold), (dec!(0.81), dec!(0.85)));
    assert_eq!(m.health_factor.unwrap().round_dp(2), dec!(46.83));
    assert_eq!(snap.blocks.get("ethereum"), Some(&16));
}

#[tokio::test]
async fn resolves_ens_and_validates_addresses() {
    let server = MockServer::start().await;
    mount_chain(&server, Default::default()).await;
    let svc = service(&server);
    assert_eq!(svc.resolve_address("vitalik.eth").await.unwrap(), USER);
    assert_eq!(
        svc.resolve_address("0x5e7A0c1d9b3F24E86a1c0d4B7f92e3a8c6B1d0f4")
            .await
            .unwrap(),
        USER
    );
    assert!(matches!(
        svc.resolve_address("0x5e7a").await,
        Err(DefiError::InvalidAddress(_))
    ));
    assert!(matches!(
        svc.resolve_address("not an address").await,
        Err(DefiError::InvalidAddress(_))
    ));
}

/// Live check against the public API with an account that has an Aave V3 position on Ethereum:
/// `URUTAU_LIVE_AAVE_ADDRESS=0x… cargo test -p portfolio-defi -- --ignored`.
#[tokio::test]
#[ignore]
async fn live_aave_api() {
    let Ok(user) = std::env::var("URUTAU_LIVE_AAVE_ADDRESS") else {
        eprintln!("URUTAU_LIVE_AAVE_ADDRESS not set: skipping the live Aave check");
        return;
    };
    let user = user.as_str();
    let svc = AaveService::new(None, BTreeMap::new());
    let snap = svc
        .fetch_snapshot("live", user, &["ethereum".into()])
        .await
        .unwrap();
    assert_eq!(snap.source, "api");
    println!(
        "supplies={:?}\nborrows={:?}\nmarkets={:?}",
        snap.supplies, snap.borrows, snap.markets
    );
    let evs = svc
        .fetch_history("live", user, &["ethereum".into()], None)
        .await
        .unwrap();
    assert!(!evs.is_empty());
    let lines = portfolio_core::defi::reconcile(&evs, &[]);
    println!("events={} reconciliation lines={}", evs.len(), lines.len());
}
