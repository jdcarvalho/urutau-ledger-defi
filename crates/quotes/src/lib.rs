//! Quote providers (C1.8–C1.10): CoinGecko (default), CoinMarketCap (user key) and the
//! Binance public API as fallback. `QuoteService` adds batching, 60 s reuse, 429 backoff
//! and fallback; persistence of the cache is done by the caller (store crate).

mod binance;
mod candles;
mod cmc;
mod coingecko;
mod num;
mod ptax;

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, NaiveDate, Utc};
use portfolio_core::api::{Candle, CandleInterval, ChartPoint};
use portfolio_core::quote::{CatalogCoin, FxTable, Quote};
use rust_decimal::Decimal;

pub use binance::Binance;
pub use candles::{same_price, CandleService};
pub use cmc::CoinMarketCap;
pub use coingecko::CoinGecko;
pub use ptax::{Ptax, PtaxQuote};

#[derive(Debug, Clone, thiserror::Error, PartialEq)]
pub enum QuoteError {
    #[error("rate limited, retry after {retry_after_secs}s")]
    RateLimited { retry_after_secs: u64 },
    #[error("http status {0}")]
    Http(u16),
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    Parse(String),
    #[error("provider requires an API key")]
    MissingKey,
    #[error("not supported by this provider")]
    NotSupported,
    #[error("no price for this coin")]
    NoPrice,
}

impl QuoteError {
    /// i18n key shown to the user.
    pub fn code(&self) -> &'static str {
        match self {
            QuoteError::RateLimited { .. } => "quotes.rate_limited",
            QuoteError::Http(_) => "quotes.http",
            QuoteError::Network(_) => "quotes.network",
            QuoteError::Parse(_) => "quotes.parse",
            QuoteError::MissingKey => "quotes.missing_key",
            QuoteError::NotSupported => "quotes.not_supported",
            QuoteError::NoPrice => "quotes.no_price",
        }
    }
}

pub type QuoteResult<T> = Result<T, QuoteError>;

/// A coin to price: provider id plus symbol (for providers with other ids).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CoinRef {
    pub coin_id: String,
    pub symbol: String,
}

#[async_trait]
pub trait QuoteProvider: Send + Sync {
    fn id(&self) -> &'static str;
    /// Prices in USD (+ changes, market cap, volume, sparkline) for all coins, batched.
    async fn markets(&self, coins: &[CoinRef]) -> QuoteResult<Vec<Quote>>;
    /// Units of each fiat currency per USD.
    async fn fx(&self, currencies: &[String]) -> QuoteResult<FxTable>;
    async fn catalog(&self) -> QuoteResult<Vec<CatalogCoin>> {
        Err(QuoteError::NotSupported)
    }
    async fn history_usd(&self, _coin_id: &str, _day: NaiveDate) -> QuoteResult<Option<Decimal>> {
        Err(QuoteError::NotSupported)
    }
    async fn chart(
        &self,
        _coin_id: &str,
        _currency: &str,
        _days: u32,
    ) -> QuoteResult<Vec<ChartPoint>> {
        Err(QuoteError::NotSupported)
    }
    /// Latest USD candles of a coin by its provider id.
    async fn candles_usd(
        &self,
        _coin_id: &str,
        _interval: CandleInterval,
    ) -> QuoteResult<Vec<Candle>> {
        Err(QuoteError::NotSupported)
    }
}

pub(crate) fn http_client() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent(concat!("urutau/", env!("CARGO_PKG_VERSION")))
        .https_only(!cfg!(test))
        .build()
        .expect("http client")
}

/// Maps an HTTP response to an error (429 with Retry-After).
pub(crate) async fn check(
    resp: reqwest::Result<reqwest::Response>,
) -> QuoteResult<reqwest::Response> {
    let resp = resp.map_err(|e| QuoteError::Network(e.to_string()))?;
    let status = resp.status();
    if status.as_u16() == 429 {
        let retry = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .unwrap_or(0);
        return Err(QuoteError::RateLimited {
            retry_after_secs: retry,
        });
    }
    if !status.is_success() {
        return Err(QuoteError::Http(status.as_u16()));
    }
    Ok(resp)
}

/// Result of a refresh, consumed by the Tauri layer.
#[derive(Debug, Clone, Default)]
pub struct RefreshOutcome {
    pub quotes: Vec<Quote>,
    pub fx: Option<FxTable>,
    /// Coin ids left without a fresh quote.
    pub failed: Vec<String>,
    pub from_cache: bool,
    pub used_fallback: bool,
    pub error: Option<QuoteError>,
    /// Seconds until the next request is allowed (after a 429).
    pub retry_after_secs: Option<u64>,
}

struct Backoff {
    blocked_until: Option<DateTime<Utc>>,
    /// Next wait without Retry-After: 60 s doubling up to 10 min.
    next_secs: u64,
    last_success: Option<DateTime<Utc>>,
}

pub const REUSE_WINDOW_SECS: i64 = 60;
const BACKOFF_START: u64 = 60;
const BACKOFF_MAX: u64 = 600;

pub struct QuoteService {
    primary: Box<dyn QuoteProvider>,
    fallback: Option<Box<dyn QuoteProvider>>,
    state: Mutex<Backoff>,
}

impl QuoteService {
    pub fn new(primary: Box<dyn QuoteProvider>, fallback: Option<Box<dyn QuoteProvider>>) -> Self {
        QuoteService {
            primary,
            fallback,
            state: Mutex::new(Backoff {
                blocked_until: None,
                next_secs: BACKOFF_START,
                last_success: None,
            }),
        }
    }

    /// Default setup: CoinGecko (optional demo key) with Binance fallback.
    pub fn coingecko(api_key: Option<String>) -> Self {
        Self::new(
            Box::new(CoinGecko::new(api_key)),
            Some(Box::new(Binance::new())),
        )
    }

    pub fn provider(&self) -> &dyn QuoteProvider {
        self.primary.as_ref()
    }

    pub fn set_last_success(&self, at: Option<DateTime<Utc>>) {
        self.state.lock().unwrap().last_success = at;
    }

    /// Quote for a single coin, right now: ignores the 60 s reuse window (a new coin is not in
    /// the last batch), respects an active 429 backoff on the primary and falls back to Binance.
    pub async fn quote_one(
        &self,
        coin: &CoinRef,
        fiat: &[String],
        cached_fx: &FxTable,
        now: DateTime<Utc>,
    ) -> QuoteResult<Quote> {
        // The fallback (Binance, public, no monthly quota) goes first for single quotes: the
        // next batch refresh brings the full quote (market cap, changes) from the primary.
        if let Some(fb) = &self.fallback {
            if let Ok(qs) = fb.markets(std::slice::from_ref(coin)).await {
                if let Some(q) = qs.into_iter().find(|q| q.coin_id == coin.coin_id) {
                    return Ok(with_fiat_prices(q, cached_fx));
                }
            }
        }
        let blocked = self
            .state
            .lock()
            .unwrap()
            .blocked_until
            .is_some_and(|until| until > now);
        if blocked {
            let secs = self
                .state
                .lock()
                .unwrap()
                .blocked_until
                .map(|u| (u - now).num_seconds().max(1) as u64)
                .unwrap_or(60);
            return Err(QuoteError::RateLimited {
                retry_after_secs: secs,
            });
        }
        match self.primary.markets(std::slice::from_ref(coin)).await {
            Ok(qs) => {
                let q = qs
                    .into_iter()
                    .find(|q| q.coin_id == coin.coin_id)
                    .ok_or(QuoteError::NoPrice)?;
                let fx = if fiat.is_empty() {
                    None
                } else {
                    self.primary.fx(fiat).await.ok()
                };
                Ok(with_fiat_prices(q, fx.as_ref().unwrap_or(cached_fx)))
            }
            Err(e) => {
                if let QuoteError::RateLimited { retry_after_secs } = e {
                    let mut st = self.state.lock().unwrap();
                    let wait = if retry_after_secs > 0 {
                        retry_after_secs
                    } else {
                        st.next_secs
                    };
                    st.next_secs = (st.next_secs * 2).min(BACKOFF_MAX);
                    st.blocked_until = Some(now + chrono::Duration::seconds(wait as i64));
                }
                Err(e)
            }
        }
    }

    /// Refreshes all coins in one batch. Within 60 s of the last success the cache is reused.
    /// On 429 the provider is not called again until the backoff expires; cached prices stay.
    pub async fn refresh(
        &self,
        coins: &[CoinRef],
        fiat: &[String],
        cached_fx: &FxTable,
        now: DateTime<Utc>,
    ) -> RefreshOutcome {
        let mut out = RefreshOutcome::default();
        {
            let st = self.state.lock().unwrap();
            if let Some(last) = st.last_success {
                if (now - last).num_seconds() < REUSE_WINDOW_SECS {
                    out.from_cache = true;
                    return out;
                }
            }
            if let Some(until) = st.blocked_until {
                if until > now {
                    let secs = (until - now).num_seconds().max(1) as u64;
                    out.error = Some(QuoteError::RateLimited {
                        retry_after_secs: secs,
                    });
                    out.retry_after_secs = Some(secs);
                    out.failed = coins.iter().map(|c| c.coin_id.clone()).collect();
                    return out;
                }
            }
        }
        if coins.is_empty() {
            if !fiat.is_empty() {
                if let Ok(fx) = self.primary.fx(fiat).await {
                    out.fx = Some(fx);
                }
            }
            self.state.lock().unwrap().last_success = Some(now);
            return out;
        }

        let primary = self.primary.markets(coins).await;
        // An empty `fiat` list means the cached FX is fresh enough: no FX request.
        let fx_result = match &primary {
            Ok(_) if !fiat.is_empty() => self.primary.fx(fiat).await.ok(),
            _ => None,
        };
        match primary {
            Ok(quotes) => {
                let got: std::collections::HashSet<&str> =
                    quotes.iter().map(|q| q.coin_id.as_str()).collect();
                out.failed = coins
                    .iter()
                    .filter(|c| !got.contains(c.coin_id.as_str()))
                    .map(|c| c.coin_id.clone())
                    .collect();
                out.quotes = quotes;
                out.fx = fx_result;
                let mut st = self.state.lock().unwrap();
                st.last_success = Some(now);
                st.blocked_until = None;
                st.next_secs = BACKOFF_START;
            }
            Err(err) => {
                if let QuoteError::RateLimited { retry_after_secs } = err {
                    let mut st = self.state.lock().unwrap();
                    let wait = if retry_after_secs > 0 {
                        retry_after_secs
                    } else {
                        st.next_secs
                    };
                    st.next_secs = (st.next_secs * 2).min(BACKOFF_MAX);
                    st.blocked_until = Some(now + chrono::Duration::seconds(wait as i64));
                    out.retry_after_secs = Some(wait);
                }
                tracing::warn!("primary quote provider failed: {err}");
                out.error = Some(err);
                // Fallback: Binance for coins with a USDT pair, converted with cached FX.
                if let Some(fb) = &self.fallback {
                    if let Ok(quotes) = fb.markets(coins).await {
                        let quotes: Vec<Quote> = quotes
                            .into_iter()
                            .map(|q| with_fiat_prices(q, cached_fx))
                            .collect();
                        out.used_fallback = !quotes.is_empty();
                        let got: std::collections::HashSet<String> =
                            quotes.iter().map(|q| q.coin_id.clone()).collect();
                        out.failed = coins
                            .iter()
                            .filter(|c| !got.contains(&c.coin_id))
                            .map(|c| c.coin_id.clone())
                            .collect();
                        out.quotes = quotes;
                        return out;
                    }
                }
                out.failed = coins.iter().map(|c| c.coin_id.clone()).collect();
            }
        }
        let fx = out.fx.as_ref().unwrap_or(cached_fx);
        out.quotes = std::mem::take(&mut out.quotes)
            .into_iter()
            .map(|q| with_fiat_prices(q, fx))
            .collect();
        out
    }
}

/// Adds a price for each fiat currency of the FX table to a USD quote.
pub fn with_fiat_prices(mut q: Quote, fx: &FxTable) -> Quote {
    if let Some(usd) = q.prices.get("usd").copied() {
        for (code, per_usd) in &fx.per_usd {
            q.prices.entry(code.to_lowercase()).or_insert(usd * per_usd);
        }
    }
    q
}

/// Merge fresh quotes into the cache map (keeps entries that were not refreshed).
pub fn merge_quotes(cache: &mut HashMap<String, Quote>, fresh: Vec<Quote>) {
    for q in fresh {
        cache.insert(q.coin_id.clone(), q);
    }
}

pub(crate) fn usd_only(price: Decimal) -> BTreeMap<String, Decimal> {
    [("usd".to_string(), price)].into()
}

#[cfg(test)]
mod tests;
