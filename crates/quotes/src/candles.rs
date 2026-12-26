//! Candles for the asset chart, sparing the public APIs: a closed candle never changes, so what
//! was downloaded is reused for the whole session and only the latest page is asked again, at a
//! pace that follows its interval. One request at a time, and none to a source that asked to wait.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use portfolio_core::api::{Candle, CandleInterval, CandleSeries};
use rust_decimal::Decimal;

use crate::{Binance, CoinGecko, QuoteError, QuoteProvider, QuoteResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Source {
    Binance,
    CoinGecko,
}

/// Coin, source, interval and, for an older page, the time it ends.
type Key = (String, Source, CandleInterval, Option<DateTime<Utc>>);

/// Pages kept in memory (up to 500 candles each); the oldest downloads leave first.
const MAX_PAGES: usize = 150;
/// How long a coin found missing on Binance goes straight to CoinGecko.
const UNLISTED_FOR: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
struct State {
    pages: HashMap<Key, (Instant, CandleSeries)>,
    unlisted: HashMap<String, Instant>,
    /// Until when a source is left alone, and the error that caused it.
    paused: HashMap<Source, (Instant, QuoteError)>,
}

pub struct CandleService {
    binance: Binance,
    gecko: CoinGecko,
    state: Mutex<State>,
    /// Requests go one at a time: a repeated one finds the answer of the first in the cache.
    fetching: tokio::sync::Mutex<()>,
}

impl CandleService {
    pub fn new(coingecko_key: Option<String>) -> Self {
        Self::with_sources(Binance::new(), CoinGecko::new(coingecko_key))
    }

    pub fn with_sources(binance: Binance, gecko: CoinGecko) -> Self {
        CandleService {
            binance,
            gecko,
            state: Mutex::default(),
            fetching: tokio::sync::Mutex::new(()),
        }
    }

    /// The latest USD candles: Binance by symbol, or CoinGecko by id (fixed intervals, no older
    /// pages) for a coin that isn't there. `quote_usd` is the coin's current price, to tell it
    /// from another one with the same symbol. When a source fails, the last series is shown.
    /// `fresh`: the quotes were just refreshed and the chart should follow.
    pub async fn latest(
        &self,
        coin_id: &str,
        symbol: Option<&str>,
        interval: CandleInterval,
        quote_usd: Option<Decimal>,
        fresh: bool,
    ) -> QuoteResult<CandleSeries> {
        let s = self
            .latest_page(coin_id, symbol, interval, quote_usd, fresh)
            .await?;
        Ok(if s.source == "coingecko" {
            with_quote(s, quote_usd, Utc::now())
        } else {
            s
        })
    }

    async fn latest_page(
        &self,
        coin_id: &str,
        symbol: Option<&str>,
        interval: CandleInterval,
        quote_usd: Option<Decimal>,
        fresh: bool,
    ) -> QuoteResult<CandleSeries> {
        // An interval chosen on a coin from the other source (30m, 4D) becomes the closest one.
        let on_binance = closest_interval(interval, Binance::INTERVALS);
        let on_gecko = closest_interval(interval, CoinGecko::INTERVALS);
        let binance_key = (coin_id.to_string(), Source::Binance, on_binance, None);
        let gecko_key = (coin_id.to_string(), Source::CoinGecko, on_gecko, None);

        let _one = self.fetching.lock().await;
        if let Some(sym) = symbol.filter(|s| !s.is_empty() && !self.is_unlisted(coin_id)) {
            if let Some(s) = self.cached(
                &binance_key,
                Some(latest_ttl(Source::Binance, on_binance, fresh)),
            ) {
                return Ok(s);
            }
            let result = match self.pause(Source::Binance) {
                Some(e) => Err(e),
                None => {
                    let r = self.binance.candles_usd(sym, on_binance, None).await;
                    self.note(Source::Binance, r)
                }
            };
            match result {
                // A coin listed recently has a single monthly candle.
                Ok(c) if !c.is_empty() && same_price(quote_usd, c.last().map(|c| c.close)) => {
                    return Ok(self.save(binance_key, binance_series(c, on_binance)));
                }
                // Not a pair there, or the symbol of another coin.
                Ok(_) | Err(QuoteError::Http(400)) => {
                    let mut st = self.state.lock().unwrap();
                    st.unlisted.insert(coin_id.to_string(), Instant::now());
                }
                Err(_) => {
                    if let Some(s) = self.cached(&binance_key, None) {
                        return Ok(s);
                    }
                }
            }
        }

        if let Some(s) = self.cached(
            &gecko_key,
            Some(latest_ttl(Source::CoinGecko, on_gecko, fresh)),
        ) {
            return Ok(s);
        }
        let result = match self.pause(Source::CoinGecko) {
            Some(e) => Err(e),
            None => {
                let r = self.gecko.candles_usd(coin_id, on_gecko).await;
                self.note(Source::CoinGecko, r)
            }
        };
        match result {
            Ok(candles) if candles.len() > 1 => Ok(self.save(
                gecko_key,
                CandleSeries {
                    candles,
                    interval: on_gecko,
                    intervals: CoinGecko::INTERVALS.to_vec(),
                    currency: "USD".into(),
                    rate: Decimal::ONE,
                    source: "coingecko".into(),
                    has_more: false,
                },
            )),
            Ok(_) => Err(QuoteError::NoPrice),
            Err(e) => self.cached(&gecko_key, None).ok_or(e),
        }
    }

    /// Candles that opened before `before`, for a series from Binance (`has_more`). They are
    /// closed, so each page is downloaded once.
    pub async fn older(
        &self,
        coin_id: &str,
        symbol: &str,
        interval: CandleInterval,
        before: DateTime<Utc>,
    ) -> QuoteResult<CandleSeries> {
        let interval = closest_interval(interval, Binance::INTERVALS);
        let key = (coin_id.to_string(), Source::Binance, interval, Some(before));
        let _one = self.fetching.lock().await;
        if let Some(s) = self.cached(&key, None) {
            return Ok(s);
        }
        if let Some(e) = self.pause(Source::Binance) {
            return Err(e);
        }
        let r = self
            .binance
            .candles_usd(symbol, interval, Some(before))
            .await;
        let candles = self.note(Source::Binance, r)?;
        Ok(self.save(key, binance_series(candles, interval)))
    }

    fn cached(&self, key: &Key, max_age: Option<Duration>) -> Option<CandleSeries> {
        let st = self.state.lock().unwrap();
        let (at, s) = st.pages.get(key)?;
        max_age.is_none_or(|m| at.elapsed() < m).then(|| s.clone())
    }

    fn save(&self, key: Key, s: CandleSeries) -> CandleSeries {
        let mut st = self.state.lock().unwrap();
        st.pages.insert(key, (Instant::now(), s.clone()));
        if st.pages.len() > MAX_PAGES {
            let oldest = st.pages.iter().min_by_key(|(_, (at, _))| *at);
            if let Some(k) = oldest.map(|(k, _)| k.clone()) {
                st.pages.remove(&k);
            }
        }
        s
    }

    fn is_unlisted(&self, coin_id: &str) -> bool {
        let st = self.state.lock().unwrap();
        st.unlisted
            .get(coin_id)
            .is_some_and(|at| at.elapsed() < UNLISTED_FOR)
    }

    fn pause(&self, source: Source) -> Option<QuoteError> {
        let st = self.state.lock().unwrap();
        let (until, e) = st.paused.get(&source)?;
        (Instant::now() < *until).then(|| e.clone())
    }

    /// Leaves the source alone for a while after an error that asks for it.
    fn note<T>(&self, source: Source, r: QuoteResult<T>) -> QuoteResult<T> {
        let secs = match &r {
            Err(QuoteError::RateLimited { retry_after_secs }) => (*retry_after_secs).max(60),
            // Binance bans an address that insists after a 429.
            Err(QuoteError::Http(418 | 403)) => 10 * 60,
            Err(QuoteError::Network(_)) => 5,
            Err(QuoteError::Http(500..)) => 30,
            _ => 0,
        };
        if let (Err(e), true) = (&r, secs > 0) {
            let until = Instant::now() + Duration::from_secs(secs);
            let mut st = self.state.lock().unwrap();
            st.paused.insert(source, (until, e.clone()));
        }
        r
    }
}

fn binance_series(candles: Vec<Candle>, interval: CandleInterval) -> CandleSeries {
    CandleSeries {
        has_more: candles.len() >= Binance::CANDLES_PAGE,
        candles,
        interval,
        intervals: Binance::INTERVALS.to_vec(),
        currency: "USD".into(),
        rate: Decimal::ONE,
        source: "binance".into(),
    }
}

/// How long the latest page is reused. Binance includes the open candle and has room for a
/// request a minute, which only happens with a chart open; right after a quote refresh only a
/// repeated request is spared. CoinGecko only has closed candles and a monthly quota: half the
/// interval, from 15 min to 6 h, always (the open candle comes from the quote, [`with_quote`]).
fn latest_ttl(source: Source, interval: CandleInterval, fresh: bool) -> Duration {
    Duration::from_secs(match source {
        Source::Binance if fresh => 5,
        Source::Binance => 55,
        Source::CoinGecko => (interval.minutes() as u64 * 30).clamp(15 * 60, 6 * 3600),
    })
}

/// CoinGecko's candles are closed: the current one is drawn from the last close to the coin's
/// quote, without another request.
fn with_quote(mut s: CandleSeries, quote: Option<Decimal>, now: DateTime<Utc>) -> CandleSeries {
    let (Some(q), Some(last)) = (quote, s.candles.last_mut()) else {
        return s;
    };
    let step = chrono::Duration::minutes(s.interval.minutes());
    match (now - last.t).num_seconds() / step.num_seconds() {
        0 => {
            last.close = q;
            last.high = last.high.max(q);
            last.low = last.low.min(q);
        }
        // Older than that, the source has been failing: no candle to continue.
        n @ 1..=2 => {
            let open = last.close;
            let candle = Candle {
                t: last.t + step * n as i32,
                open,
                high: open.max(q),
                low: open.min(q),
                close: q,
                volume: None,
            };
            s.candles.push(candle);
        }
        _ => {}
    }
    s
}

/// The available interval closest to the requested one, by ratio (1d → 4d, not 4h).
fn closest_interval(wanted: CandleInterval, available: &[CandleInterval]) -> CandleInterval {
    let distance = |i: &CandleInterval| {
        let (a, b) = (wanted.minutes(), i.minutes());
        a.max(b) * 1000 / a.min(b)
    };
    available
        .iter()
        .copied()
        .min_by_key(distance)
        .unwrap_or(wanted)
}

/// A symbol can belong to another coin on Binance: its last price must be near the coin's
/// current quote. Without a quote to compare, the symbol is trusted.
pub fn same_price(quote: Option<Decimal>, last: Option<Decimal>) -> bool {
    match (quote, last) {
        (Some(q), Some(last)) if !q.is_zero() => ((last - q) / q).abs() < Decimal::new(15, 2),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;
    use serde_json::json;
    use wiremock::matchers::{path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};
    use CandleInterval::*;

    fn service(bn: &MockServer, cg: &MockServer) -> CandleService {
        CandleService::with_sources(
            Binance::with_base(bn.uri()),
            CoinGecko::with_base(cg.uri(), None),
        )
    }

    fn klines(n: usize) -> ResponseTemplate {
        let rows: Vec<_> = (0..n as i64)
            .map(|i| json!([1764892800000 + i * 900000, "100", "110", "90", "105", "7"]))
            .collect();
        ResponseTemplate::new(200).set_body_json(rows)
    }

    fn ohlc() -> ResponseTemplate {
        ResponseTemplate::new(200).set_body_json(json!([
            [1764892800000_i64, 1.0, 2.0, 0.5, 1.5],
            [1764894600000_i64, 1.5, 2.0, 1.0, 1.8]
        ]))
    }

    async fn requests(s: &MockServer) -> usize {
        s.received_requests().await.unwrap().len()
    }

    #[tokio::test]
    async fn a_single_monthly_candle_stays_on_binance() {
        let (bn, cg) = (MockServer::start().await, MockServer::start().await);
        Mock::given(path("/api/v3/klines"))
            .and(query_param("interval", "1M"))
            .respond_with(klines(1))
            .mount(&bn)
            .await;
        let s = service(&bn, &cg);
        let got = s
            .latest("new", Some("NEW"), Month, None, false)
            .await
            .unwrap();
        assert_eq!((got.source.as_str(), got.interval), ("binance", Month));
        assert_eq!(got.candles.len(), 1);
        assert!(!got.has_more);
        assert_eq!(requests(&cg).await, 0);
    }

    #[tokio::test]
    async fn each_page_is_downloaded_once() {
        let (bn, cg) = (MockServer::start().await, MockServer::start().await);
        Mock::given(path("/api/v3/klines"))
            .respond_with(klines(500))
            .mount(&bn)
            .await;
        let s = service(&bn, &cg);
        // Asked at the same time: a single request.
        let (a, b) = tokio::join!(
            s.latest("btc", Some("BTC"), M15, None, false),
            s.latest("btc", Some("BTC"), M15, None, false)
        );
        assert_eq!(a.unwrap().candles, b.unwrap().candles);
        assert_eq!(requests(&bn).await, 1);
        let before = DateTime::from_timestamp_millis(1764892800000).unwrap();
        for _ in 0..3 {
            assert!(s.older("btc", "BTC", M15, before).await.unwrap().has_more);
        }
        assert_eq!(requests(&bn).await, 2);
        // Another interval is another series; coming back uses the first one.
        s.latest("btc", Some("BTC"), H1, None, false).await.unwrap();
        s.latest("btc", Some("BTC"), M15, None, false)
            .await
            .unwrap();
        assert_eq!(requests(&bn).await, 3);
        assert_eq!(requests(&cg).await, 0);
    }

    #[tokio::test]
    async fn a_coin_missing_on_binance_is_asked_there_once() {
        let (bn, cg) = (MockServer::start().await, MockServer::start().await);
        Mock::given(path("/api/v3/klines"))
            .respond_with(ResponseTemplate::new(400))
            .mount(&bn)
            .await;
        Mock::given(path("/coins/x/ohlc"))
            .respond_with(ohlc())
            .mount(&cg)
            .await;
        let s = service(&bn, &cg);
        // 15m and 1h are the same 30m series on CoinGecko.
        for i in [M15, H1, M30] {
            let r = s.latest("x", Some("X"), i, None, false).await.unwrap();
            assert_eq!((r.source.as_str(), r.interval), ("coingecko", M30));
        }
        assert_eq!((requests(&bn).await, requests(&cg).await), (1, 1));
    }

    #[tokio::test]
    async fn another_coin_with_the_same_symbol_is_refused() {
        let (bn, cg) = (MockServer::start().await, MockServer::start().await);
        Mock::given(path("/api/v3/klines"))
            .respond_with(klines(3))
            .mount(&bn)
            .await;
        Mock::given(path("/coins/x/ohlc"))
            .respond_with(ohlc())
            .mount(&cg)
            .await;
        let s = service(&bn, &cg);
        let r = s
            .latest("x", Some("X"), H1, Some(dec!(1.8)), false)
            .await
            .unwrap();
        assert_eq!(r.source, "coingecko");
        let r = s
            .latest("y", Some("X"), H1, Some(dec!(106)), false)
            .await
            .unwrap();
        assert_eq!(r.source, "binance");
    }

    #[tokio::test]
    async fn a_rate_limited_source_is_left_alone() {
        let (bn, cg) = (MockServer::start().await, MockServer::start().await);
        Mock::given(path("/api/v3/klines"))
            .and(query_param_is_missing("endTime"))
            .and(query_param("symbol", "BTCUSDT"))
            .respond_with(klines(500))
            .mount(&bn)
            .await;
        let limited = || ResponseTemplate::new(429).insert_header("retry-after", "120");
        Mock::given(path("/api/v3/klines"))
            .and(query_param("endTime", "1764892799999"))
            .respond_with(limited())
            .mount(&bn)
            .await;
        Mock::given(path("/coins/eth/ohlc"))
            .respond_with(limited())
            .mount(&cg)
            .await;
        let s = service(&bn, &cg);
        s.latest("btc", Some("BTC"), M15, None, false)
            .await
            .unwrap();
        let before = DateTime::from_timestamp_millis(1764892800000).unwrap();
        for _ in 0..3 {
            let e = s.older("btc", "BTC", M15, before).await.unwrap_err();
            assert!(matches!(e, QuoteError::RateLimited { .. }));
        }
        for _ in 0..3 {
            assert!(s
                .latest("eth", Some("ETH"), M15, None, false)
                .await
                .is_err());
        }
        assert_eq!((requests(&bn).await, requests(&cg).await), (2, 1));
        // What was already downloaded stays available.
        assert!(s.latest("btc", Some("BTC"), M15, None, false).await.is_ok());
    }

    #[test]
    fn closest_interval_goes_by_ratio() {
        let cg = CoinGecko::INTERVALS;
        assert_eq!(closest_interval(M15, cg), M30);
        assert_eq!(closest_interval(H1, cg), M30);
        assert_eq!(closest_interval(D1, cg), D4);
        assert_eq!(closest_interval(W1, cg), D4);
        assert_eq!(closest_interval(H12, cg), H4);
        assert_eq!(closest_interval(Month, cg), D4);
        let bn = Binance::INTERVALS;
        assert_eq!(closest_interval(M30, bn), M15);
        assert_eq!(closest_interval(D4, bn), W1);
    }

    #[test]
    fn each_source_is_asked_at_its_own_pace() {
        let secs = |s, i, fresh| latest_ttl(s, i, fresh).as_secs();
        assert_eq!(secs(Source::Binance, M15, false), 55);
        assert_eq!(secs(Source::Binance, W1, false), 55);
        assert_eq!(secs(Source::Binance, W1, true), 5);
        assert_eq!(secs(Source::CoinGecko, M30, true), 900);
        assert_eq!(secs(Source::CoinGecko, H4, false), 7200);
        assert_eq!(secs(Source::CoinGecko, D4, true), 21600);
    }

    #[tokio::test]
    async fn a_quote_refresh_brings_new_candles_from_binance() {
        let (bn, cg) = (MockServer::start().await, MockServer::start().await);
        Mock::given(path("/api/v3/klines"))
            .respond_with(klines(3))
            .mount(&bn)
            .await;
        let s = service(&bn, &cg);
        s.latest("btc", Some("BTC"), D1, None, false).await.unwrap();
        // The page is older than a repeated request, and younger than the usual pace.
        for (at, _) in s.state.lock().unwrap().pages.values_mut() {
            *at -= Duration::from_secs(20);
        }
        s.latest("btc", Some("BTC"), D1, None, false).await.unwrap();
        assert_eq!(requests(&bn).await, 1);
        s.latest("btc", Some("BTC"), D1, None, true).await.unwrap();
        s.latest("btc", Some("BTC"), D1, None, true).await.unwrap();
        assert_eq!(requests(&bn).await, 2);
    }

    #[test]
    fn the_open_candle_follows_the_quote_on_coingecko() {
        let t = |m: i64| DateTime::from_timestamp(1764892800 + m * 60, 0).unwrap();
        let candle = Candle {
            t: t(0),
            open: dec!(1),
            high: dec!(3),
            low: dec!(1),
            close: dec!(2),
            volume: None,
        };
        let series = || CandleSeries {
            source: "coingecko".into(),
            ..binance_series(vec![candle.clone()], M30)
        };
        // Closed: a new one starts where it ended.
        let s = with_quote(series(), Some(dec!(4)), t(40));
        assert_eq!(s.candles[0], candle);
        let c = &s.candles[1];
        assert_eq!((c.t, c.open, c.close), (t(30), dec!(2), dec!(4)));
        assert_eq!((c.high, c.low), (dec!(4), dec!(2)));
        // Still open: it is the one that moves.
        let s = with_quote(series(), Some(dec!(0.5)), t(10));
        assert_eq!(s.candles.len(), 1);
        assert_eq!(
            (s.candles[0].close, s.candles[0].low),
            (dec!(0.5), dec!(0.5))
        );
        // No quote, or candles too old to continue.
        assert_eq!(with_quote(series(), None, t(40)).candles.len(), 1);
        assert_eq!(with_quote(series(), Some(dec!(4)), t(300)).candles.len(), 1);
    }
}
