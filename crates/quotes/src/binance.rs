//! Binance public API (no key): fallback prices for coins with a USDT pair.

use async_trait::async_trait;
use chrono::{DateTime, TimeZone, Utc};
use portfolio_core::api::{Candle, CandleInterval, ChartPoint};
use portfolio_core::quote::{FxTable, Quote};
use serde_json::Value;

use crate::num::dec;
use crate::{check, http_client, usd_only, CoinRef, QuoteError, QuoteProvider, QuoteResult};

pub const BASE_URL: &str = "https://api.binance.com";

pub struct Binance {
    base: String,
    client: reqwest::Client,
}

impl Default for Binance {
    fn default() -> Self {
        Self::new()
    }
}

impl Binance {
    pub fn new() -> Self {
        Self::with_base(BASE_URL.into())
    }
    pub fn with_base(base: String) -> Self {
        Binance {
            base,
            client: http_client(),
        }
    }
}

impl Binance {
    /// Intervals offered in the asset chart.
    pub const INTERVALS: &'static [CandleInterval] = &[
        CandleInterval::M15,
        CandleInterval::H1,
        CandleInterval::H4,
        CandleInterval::H12,
        CandleInterval::D1,
        CandleInterval::W1,
        CandleInterval::Month,
    ];
    /// Candles per request of [`Self::candles_usd`].
    pub const CANDLES_PAGE: usize = 500;

    async fn klines(
        &self,
        symbol: &str,
        interval: &str,
        limit: u32,
        before: Option<DateTime<Utc>>,
    ) -> QuoteResult<Vec<Candle>> {
        let mut query = vec![
            ("symbol", format!("{}USDT", symbol.to_uppercase())),
            ("interval", interval.to_string()),
            ("limit", limit.to_string()),
        ];
        if let Some(t) = before {
            query.push(("endTime", (t.timestamp_millis() - 1).to_string()));
        }
        let resp = check(
            self.client
                .get(format!("{}/api/v3/klines", self.base))
                .query(&query)
                .send()
                .await,
        )
        .await?;
        let v: Value = resp
            .json()
            .await
            .map_err(|e| QuoteError::Parse(e.to_string()))?;
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| {
                Some(Candle {
                    t: Utc.timestamp_millis_opt(k.get(0)?.as_i64()?).single()?,
                    open: dec(k.get(1)?)?,
                    high: dec(k.get(2)?)?,
                    low: dec(k.get(3)?)?,
                    close: dec(k.get(4)?)?,
                    volume: k.get(5).and_then(dec),
                })
            })
            .collect())
    }

    /// The latest `{SYMBOL}USDT` candles, or the ones that opened before `before`.
    pub async fn candles_usd(
        &self,
        symbol: &str,
        interval: CandleInterval,
        before: Option<DateTime<Utc>>,
    ) -> QuoteResult<Vec<Candle>> {
        let name = match interval {
            CandleInterval::M15 => "15m",
            CandleInterval::M30 => "30m",
            CandleInterval::H1 => "1h",
            CandleInterval::H4 => "4h",
            CandleInterval::H12 => "12h",
            CandleInterval::D1 => "1d",
            CandleInterval::W1 => "1w",
            CandleInterval::Month => "1M",
            CandleInterval::D4 => return Err(QuoteError::NotSupported),
        };
        self.klines(symbol, name, Self::CANDLES_PAGE as u32, before)
            .await
    }

    /// USD price series from `{SYMBOL}USDT` candles (close prices):
    /// 7d → hourly, 90d → 4h, longer → daily.
    pub async fn chart_usd(&self, symbol: &str, days: u32) -> QuoteResult<Vec<ChartPoint>> {
        let (interval, limit) = match days {
            0..=7 => ("1h", days.max(1) * 24),
            8..=90 => ("4h", days * 6),
            _ => ("1d", days.min(1000)),
        };
        Ok(self
            .klines(symbol, interval, limit, None)
            .await?
            .into_iter()
            .map(|c| ChartPoint { t: c.t, p: c.close })
            .collect())
    }
}

const STABLE: &[&str] = &["USDT", "USDC", "FDUSD", "DAI"];

#[async_trait]
impl QuoteProvider for Binance {
    fn id(&self) -> &'static str {
        "binance"
    }

    async fn markets(&self, coins: &[CoinRef]) -> QuoteResult<Vec<Quote>> {
        let mut out = vec![];
        let mut pairs = vec![];
        for c in coins {
            let s = c.symbol.to_uppercase();
            if s == "USDT" {
                // USDT ≈ 1 USD by definition of the fallback.
                out.push(quote(c, rust_decimal::Decimal::ONE, None));
            } else if STABLE.contains(&s.as_str()) || s.chars().all(|ch| ch.is_ascii_alphanumeric())
            {
                pairs.push((c, format!("{s}USDT")));
            }
        }
        if pairs.is_empty() {
            return Ok(out);
        }
        // Unknown symbols make the batch call fail, so fetch all tickers once and filter.
        let resp = check(
            self.client
                .get(format!("{}/api/v3/ticker/24hr", self.base))
                .query(&[("type", "MINI")])
                .send()
                .await,
        )
        .await?;
        let all: Value = resp
            .json()
            .await
            .map_err(|e| QuoteError::Parse(e.to_string()))?;
        let map: std::collections::HashMap<&str, &Value> = all
            .as_array()
            .ok_or_else(|| QuoteError::Parse("ticker".into()))?
            .iter()
            .filter_map(|t| Some((t["symbol"].as_str()?, t)))
            .collect();
        for (c, pair) in pairs {
            if let Some(t) = map.get(pair.as_str()) {
                if let Some(p) = dec(&t["lastPrice"]) {
                    let open = dec(&t["openPrice"]);
                    let ch = open
                        .filter(|o| !o.is_zero())
                        .map(|o| (p - o) / o * rust_decimal::Decimal::ONE_HUNDRED);
                    out.push(quote(c, p, ch));
                }
            }
        }
        Ok(out)
    }

    async fn fx(&self, _currencies: &[String]) -> QuoteResult<FxTable> {
        Err(QuoteError::NotSupported)
    }
}

fn quote(
    c: &CoinRef,
    usd: rust_decimal::Decimal,
    change_24h: Option<rust_decimal::Decimal>,
) -> Quote {
    Quote {
        coin_id: c.coin_id.clone(),
        symbol: c.symbol.to_uppercase(),
        prices: usd_only(usd),
        change_1h: None,
        change_24h,
        change_7d: None,
        market_cap_usd: None,
        volume_24h_usd: None,
        sparkline_7d: vec![],
        image: None,
        fetched_at: Utc::now(),
        source: "binance".into(),
    }
}
