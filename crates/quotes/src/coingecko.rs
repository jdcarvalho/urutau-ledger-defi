use async_trait::async_trait;
use chrono::{Duration, NaiveDate, TimeZone, Utc};
use portfolio_core::api::{Candle, CandleInterval, ChartPoint};
use portfolio_core::quote::{CatalogCoin, FxTable, Quote};
use rust_decimal::Decimal;
use serde_json::Value;

use crate::num::dec;
use crate::{check, http_client, usd_only, CoinRef, QuoteError, QuoteProvider, QuoteResult};

pub const BASE_URL: &str = "https://api.coingecko.com/api/v3";
/// `/coins/markets` accepts up to 250 ids per page.
pub const PAGE_SIZE: usize = 250;

pub struct CoinGecko {
    base: String,
    key: Option<String>,
    client: reqwest::Client,
}

impl CoinGecko {
    /// The free plan fixes the interval by the period asked: 1 day, 30 days and 365 days.
    pub const INTERVALS: &'static [CandleInterval] =
        &[CandleInterval::M30, CandleInterval::H4, CandleInterval::D4];

    pub fn new(key: Option<String>) -> Self {
        Self::with_base(BASE_URL.into(), key)
    }

    pub fn with_base(base: String, key: Option<String>) -> Self {
        CoinGecko {
            base,
            key: key.filter(|k| !k.is_empty()),
            client: http_client(),
        }
    }

    async fn get(&self, path: &str, query: &[(&str, String)]) -> QuoteResult<Value> {
        let mut req = self
            .client
            .get(format!("{}{}", self.base, path))
            .query(query);
        if let Some(k) = &self.key {
            req = req.header("x-cg-demo-api-key", k);
        }
        let resp = check(req.send().await).await?;
        resp.json::<Value>()
            .await
            .map_err(|e| QuoteError::Parse(e.to_string()))
    }
}

fn parse_market(v: &Value) -> Option<Quote> {
    let price = dec(&v["current_price"])?;
    Some(Quote {
        coin_id: v["id"].as_str()?.to_string(),
        symbol: v["symbol"].as_str().unwrap_or_default().to_uppercase(),
        prices: usd_only(price),
        change_1h: dec(&v["price_change_percentage_1h_in_currency"]),
        change_24h: dec(&v["price_change_percentage_24h_in_currency"])
            .or_else(|| dec(&v["price_change_percentage_24h"])),
        change_7d: dec(&v["price_change_percentage_7d_in_currency"]),
        market_cap_usd: dec(&v["market_cap"]),
        volume_24h_usd: dec(&v["total_volume"]),
        sparkline_7d: v["sparkline_in_7d"]["price"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(dec)
                    .map(|d| d.round_sf(8).unwrap_or(d))
                    .collect()
            })
            .unwrap_or_default(),
        image: v["image"].as_str().map(String::from),
        fetched_at: Utc::now(),
        source: "coingecko".into(),
    })
}

#[async_trait]
impl QuoteProvider for CoinGecko {
    fn id(&self) -> &'static str {
        "coingecko"
    }

    async fn markets(&self, coins: &[CoinRef]) -> QuoteResult<Vec<Quote>> {
        let mut ids: Vec<&str> = coins.iter().map(|c| c.coin_id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        let mut out = vec![];
        for chunk in ids.chunks(PAGE_SIZE) {
            let v = self
                .get(
                    "/coins/markets",
                    &[
                        ("vs_currency", "usd".into()),
                        ("ids", chunk.join(",")),
                        ("per_page", PAGE_SIZE.to_string()),
                        ("page", "1".into()),
                        ("sparkline", "true".into()),
                        ("price_change_percentage", "1h,24h,7d".into()),
                    ],
                )
                .await?;
            let arr = v
                .as_array()
                .ok_or_else(|| QuoteError::Parse("markets: not an array".into()))?;
            out.extend(arr.iter().filter_map(parse_market));
        }
        Ok(out)
    }

    /// FX from Bitcoin priced in every currency: per_usd(X) = BTC_X / BTC_USD.
    async fn fx(&self, currencies: &[String]) -> QuoteResult<FxTable> {
        let mut vs: Vec<String> = currencies.iter().map(|c| c.to_lowercase()).collect();
        vs.push("usd".into());
        vs.sort();
        vs.dedup();
        let v = self
            .get(
                "/simple/price",
                &[("ids", "bitcoin".into()), ("vs_currencies", vs.join(","))],
            )
            .await?;
        let btc = &v["bitcoin"];
        let usd = dec(&btc["usd"])
            .filter(|d| !d.is_zero())
            .ok_or_else(|| QuoteError::Parse("fx: no usd".into()))?;
        let mut fx = FxTable {
            fetched_at: Some(Utc::now()),
            ..Default::default()
        };
        for c in vs.iter().filter(|c| *c != "usd") {
            if let Some(p) = dec(&btc[c.as_str()]) {
                fx.per_usd.insert(c.to_uppercase(), p / usd);
            }
        }
        Ok(fx)
    }

    /// `/coins/list` for the full catalog + top 500 by market cap for logos and ranking.
    async fn catalog(&self) -> QuoteResult<Vec<CatalogCoin>> {
        let list = self.get("/coins/list", &[]).await?;
        let mut coins: std::collections::HashMap<String, CatalogCoin> = list
            .as_array()
            .ok_or_else(|| QuoteError::Parse("coins/list".into()))?
            .iter()
            .filter_map(|c| {
                Some(CatalogCoin {
                    id: c["id"].as_str()?.into(),
                    symbol: c["symbol"].as_str()?.to_uppercase(),
                    name: c["name"].as_str()?.into(),
                    image: None,
                    rank: None,
                })
            })
            .map(|c| (c.id.clone(), c))
            .collect();
        for page in 1..=2 {
            let top = match self
                .get(
                    "/coins/markets",
                    &[
                        ("vs_currency", "usd".into()),
                        ("order", "market_cap_desc".into()),
                        ("per_page", "250".into()),
                        ("page", page.to_string()),
                    ],
                )
                .await
            {
                Ok(v) => v,
                Err(_) => break, // logos are a nice-to-have
            };
            for m in top.as_array().into_iter().flatten() {
                if let Some(c) = m["id"].as_str().and_then(|id| coins.get_mut(id)) {
                    c.image = m["image"].as_str().map(String::from);
                    c.rank = m["market_cap_rank"].as_u64().map(|r| r as u32);
                }
            }
        }
        Ok(coins.into_values().collect())
    }

    async fn history_usd(&self, coin_id: &str, day: NaiveDate) -> QuoteResult<Option<Decimal>> {
        let v = self
            .get(
                &format!("/coins/{coin_id}/history"),
                &[
                    ("date", day.format("%d-%m-%Y").to_string()),
                    ("localization", "false".into()),
                ],
            )
            .await?;
        Ok(dec(&v["market_data"]["current_price"]["usd"]))
    }

    async fn chart(
        &self,
        coin_id: &str,
        currency: &str,
        days: u32,
    ) -> QuoteResult<Vec<ChartPoint>> {
        let v = self
            .get(
                &format!("/coins/{coin_id}/market_chart"),
                &[
                    ("vs_currency", currency.to_lowercase()),
                    ("days", days.to_string()),
                ],
            )
            .await?;
        Ok(v["prices"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| {
                let ms = p.get(0)?.as_f64()? as i64;
                Some(ChartPoint {
                    t: Utc.timestamp_millis_opt(ms).single()?,
                    p: dec(p.get(1)?)?,
                })
            })
            .collect())
    }

    /// No volume here. CoinGecko stamps each candle with its closing time; ours is the opening.
    async fn candles_usd(
        &self,
        coin_id: &str,
        interval: CandleInterval,
    ) -> QuoteResult<Vec<Candle>> {
        let days = match interval {
            CandleInterval::M30 => "1",
            CandleInterval::H4 => "30",
            CandleInterval::D4 => "365",
            _ => return Err(QuoteError::NotSupported),
        };
        let v = self
            .get(
                &format!("/coins/{coin_id}/ohlc"),
                &[("vs_currency", "usd".into()), ("days", days.into())],
            )
            .await?;
        Ok(v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|k| {
                let closes = Utc
                    .timestamp_millis_opt(k.get(0)?.as_f64()? as i64)
                    .single()?;
                Some(Candle {
                    t: closes - Duration::minutes(interval.minutes()),
                    open: dec(k.get(1)?)?,
                    high: dec(k.get(2)?)?,
                    low: dec(k.get(3)?)?,
                    close: dec(k.get(4)?)?,
                    volume: None,
                })
            })
            .collect())
    }
}
