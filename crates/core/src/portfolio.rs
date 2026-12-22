//! Portfolio view: positions table, summary card, allocation and multi-unit totals (RF4).

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::cost::{compute_position, Fx, PositionStats};
use crate::model::{Asset, AssetKind, Id, Transaction, Wallet};
use crate::quote::{FxTable, Quote};

/// Slices under this share of the total are grouped into "Outros" (RF4.3).
pub const OTHERS_THRESHOLD_PCT: Decimal = Decimal::from_parts(2, 0, 0, false, 0);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PositionRow {
    /// Asset id (single wallet) or `coin:<coinId>` / `sym:<SYMBOL>` when aggregated.
    pub key: String,
    pub asset_ids: Vec<Id>,
    pub wallet_ids: Vec<Id>,
    pub coin_id: Option<String>,
    pub symbol: String,
    pub name: String,
    pub image: Option<String>,
    pub kind: crate::model::AssetKind,
    /// Aave rows: "aave"; wallet rows: "wallet".
    pub source: String,
    pub is_debt: bool,
    pub is_cash: bool,
    #[ts(type = "string | null")]
    pub price: Option<Decimal>,
    #[ts(type = "string | null")]
    pub change_1h: Option<Decimal>,
    #[ts(type = "string | null")]
    pub change_24h: Option<Decimal>,
    #[ts(type = "string | null")]
    pub change_7d: Option<Decimal>,
    #[ts(type = "string | null")]
    pub market_cap: Option<Decimal>,
    #[ts(type = "Array<string>")]
    pub sparkline_7d: Vec<Decimal>,
    #[ts(type = "string")]
    pub quantity: Decimal,
    #[ts(type = "string | null")]
    pub value: Option<Decimal>,
    /// Share of the scope total (wallet or all wallets), 0–100.
    #[ts(type = "string | null")]
    pub pct: Option<Decimal>,
    #[ts(type = "string")]
    pub avg_cost: Decimal,
    #[ts(type = "string")]
    pub total_cost: Decimal,
    #[ts(type = "string")]
    pub realized_pnl: Decimal,
    #[ts(type = "string | null")]
    pub unrealized_pnl: Option<Decimal>,
    #[ts(type = "string | null")]
    pub pnl_pct: Option<Decimal>,
    pub has_estimates: bool,
    pub incomplete: bool,
    pub price_stale: bool,
    pub price_fetched_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Summary {
    pub currency: String,
    #[ts(type = "string")]
    pub total: Decimal,
    #[ts(type = "string")]
    pub change_24h_value: Decimal,
    #[ts(type = "string | null")]
    pub change_24h_pct: Option<Decimal>,
    #[ts(type = "string")]
    pub pnl_total: Decimal,
    #[ts(type = "string")]
    pub cost_total: Decimal,
    /// Totals in each display unit (RF4.4).
    pub units: Vec<UnitTotal>,
    /// Positions without any price (excluded from the total).
    pub unpriced: Vec<String>,
    pub oldest_quote_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnitTotal {
    pub unit: String,
    #[ts(type = "string | null")]
    pub value: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AllocationSlice {
    pub label: String,
    #[ts(type = "string")]
    pub value: Decimal,
    #[ts(type = "string")]
    pub pct: Decimal,
    pub is_others: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PortfolioView {
    pub summary: Summary,
    pub rows: Vec<PositionRow>,
    pub allocation: Vec<AllocationSlice>,
    /// Progress of the wallet's "Missão Bitcoin" (single-wallet view with the mission enabled).
    pub btc_mission: Option<MissionProgress>,
}

/// Coins that count as BTC for the mission (1:1 with bitcoin).
pub const BTC_LIKE_COINS: &[&str] = &["bitcoin", "wrapped-bitcoin", "coinbase-wrapped-btc", "tbtc"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MissionProgress {
    #[ts(type = "string")]
    pub target: Decimal,
    #[ts(type = "string")]
    pub step: Decimal,
    /// BTC held in the wallet (bitcoin + wrapped BTC).
    #[ts(type = "string")]
    pub held: Decimal,
    /// 0–100, capped at 100.
    #[ts(type = "string")]
    pub pct: Decimal,
    /// Milestones on the bar (the last one is the target).
    #[ts(type = "string[]")]
    pub milestones: Vec<Decimal>,
    /// How many milestones were reached.
    pub reached: u32,
    #[ts(type = "string | null")]
    pub next_milestone: Option<Decimal>,
    /// BTC missing to the next milestone (0 when the mission is done).
    #[ts(type = "string")]
    pub to_next: Decimal,
    #[ts(type = "string")]
    pub remaining: Decimal,
    pub done: bool,
}

/// Progress of a BTC mission given the BTC held.
pub fn mission_progress(mission: &crate::model::BtcMission, held: Decimal) -> MissionProgress {
    let target = mission.target;
    let step = mission.step;
    let mut milestones = vec![];
    let mut m = step;
    while m < target && milestones.len() < crate::model::MAX_MISSION_MILESTONES as usize {
        milestones.push(m);
        m += step;
    }
    milestones.push(target);
    let reached = milestones.iter().filter(|m| held >= **m).count() as u32;
    let next_milestone = milestones.iter().find(|m| held < **m).copied();
    let pct = if target.is_zero() {
        Decimal::ZERO
    } else {
        (held.max(Decimal::ZERO) / target * Decimal::ONE_HUNDRED).min(Decimal::ONE_HUNDRED)
    };
    MissionProgress {
        target,
        step,
        held,
        pct,
        reached,
        next_milestone,
        to_next: next_milestone.map(|n| n - held).unwrap_or_default(),
        remaining: (target - held).max(Decimal::ZERO),
        done: held >= target,
        milestones,
    }
}

/// Aave supplies/borrows shown in the allocation tables with an "Aave" badge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ExternalHolding {
    pub key: String,
    pub symbol: String,
    pub name: String,
    pub coin_id: Option<String>,
    #[ts(type = "string")]
    pub quantity: Decimal,
    /// Value in USD (converted to the base currency).
    #[ts(type = "string")]
    pub value_usd: Decimal,
    pub is_debt: bool,
    pub source: String,
}

pub struct ViewInput<'a> {
    pub wallets: &'a [Wallet],
    pub assets: &'a [Asset],
    pub transactions: &'a [Transaction],
    pub quotes: &'a HashMap<String, Quote>,
    pub fx: &'a FxTable,
    pub base_currency: &'a str,
    /// `None` = "Todas as carteiras".
    pub wallet_id: Option<&'a str>,
    pub display_units: &'a [String],
    /// Price of display units that are coins, in the base currency (unit → price).
    pub unit_prices: &'a BTreeMap<String, Decimal>,
    pub external: &'a [ExternalHolding],
    pub now: DateTime<Utc>,
}

/// Unit price of an asset in `currency`.
pub fn asset_price<'q>(
    asset: &Asset,
    quotes: &'q HashMap<String, Quote>,
    fx: &FxTable,
    currency: &str,
) -> Option<(Decimal, Option<&'q Quote>)> {
    match asset.kind {
        AssetKind::Fiat => fx.rate(&asset.symbol, currency).map(|p| (p, None)),
        AssetKind::Manual => {
            let p = asset.manual_price?;
            let c = asset.manual_price_currency.as_deref().unwrap_or(currency);
            fx.convert(p, c, currency).map(|p| (p, None))
        }
        AssetKind::Crypto => {
            let q = asset.coin_id.as_deref().and_then(|c| quotes.get(c));
            // The market quote first, so a stablecoin depeg shows; parity only without a quote.
            if let Some(p) = q.and_then(|q| q.price_in(currency, fx)) {
                return Some((p, q));
            }
            let peg = crate::currency::stablecoin_peg(&asset.symbol)?;
            fx.rate(peg, currency).map(|p| (p, None))
        }
    }
}

pub fn build_view(input: &ViewInput) -> PortfolioView {
    let wallets_in_scope: HashMap<&str, &Wallet> = input
        .wallets
        .iter()
        .filter(|w| match input.wallet_id {
            Some(id) => w.id == id,
            None => !w.archived && !w.exclude_from_total,
        })
        .map(|w| (w.id.as_str(), w))
        .collect();

    let mut txs_by_asset: HashMap<&str, Vec<Transaction>> = HashMap::new();
    for t in input.transactions {
        txs_by_asset
            .entry(t.asset_id.as_str())
            .or_default()
            .push(t.clone());
    }

    // One row per asset; aggregated across wallets by coin id (or symbol) in the "all" view.
    let mut groups: BTreeMap<String, Vec<(&Asset, PositionStats)>> = BTreeMap::new();
    for a in input
        .assets
        .iter()
        .filter(|a| wallets_in_scope.contains_key(a.wallet_id.as_str()))
    {
        let txs = txs_by_asset
            .get(a.id.as_str())
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        let stats = compute_position(txs, &a.symbol, input.base_currency, input.fx);
        let key = if input.wallet_id.is_some() {
            a.id.clone()
        } else {
            match (&a.kind, &a.coin_id) {
                (AssetKind::Crypto, Some(c)) => format!("coin:{c}"),
                _ => format!("sym:{}:{:?}", a.symbol.to_uppercase(), a.kind),
            }
        };
        groups.entry(key).or_default().push((a, stats));
    }

    let mut rows = vec![];
    let mut unpriced = vec![];
    let mut oldest: Option<DateTime<Utc>> = None;
    for (key, members) in groups {
        let (first, _) = &members[0];
        let mut quantity = Decimal::ZERO;
        let mut total_cost = Decimal::ZERO;
        let mut realized = Decimal::ZERO;
        let mut has_est = false;
        let mut incomplete = false;
        for (_, s) in &members {
            quantity += s.quantity;
            total_cost += s.total_cost;
            realized += s.realized_pnl;
            has_est |= s.has_estimates;
            incomplete |= s.incomplete;
        }
        let priced = asset_price(first, input.quotes, input.fx, input.base_currency);
        let price = priced.map(|(p, _)| p);
        let quote = priced.and_then(|(_, q)| q);
        // Valued at parity because there is no quote: no changes to show, never stale.
        let pegged = first.kind == AssetKind::Crypto
            && quote.is_none()
            && crate::currency::stablecoin_peg(&first.symbol).is_some();
        if price.is_none() && !quantity.is_zero() {
            unpriced.push(first.symbol.clone());
        }
        if let Some(q) = quote {
            oldest = Some(oldest.map_or(q.fetched_at, |o| o.min(q.fetched_at)));
        }
        let value = price.map(|p| p * quantity);
        let unrealized = value.map(|v| v - total_cost);
        let is_cash = members.iter().any(|(a, _)| {
            wallets_in_scope
                .get(a.wallet_id.as_str())
                .is_some_and(|w| w.cash_asset_ids.contains(&a.id))
        });
        rows.push(PositionRow {
            key,
            asset_ids: members.iter().map(|(a, _)| a.id.clone()).collect(),
            wallet_ids: members.iter().map(|(a, _)| a.wallet_id.clone()).collect(),
            coin_id: first.coin_id.clone(),
            symbol: first.symbol.clone(),
            name: first.name.clone(),
            image: first
                .image
                .clone()
                .or_else(|| quote.and_then(|q| q.image.clone())),
            kind: first.kind,
            source: "wallet".into(),
            is_debt: false,
            is_cash,
            price,
            change_1h: if pegged {
                Some(Decimal::ZERO)
            } else {
                quote.and_then(|q| q.change_1h)
            },
            change_24h: if pegged {
                Some(Decimal::ZERO)
            } else {
                quote.and_then(|q| q.change_24h)
            },
            change_7d: if pegged {
                Some(Decimal::ZERO)
            } else {
                quote.and_then(|q| q.change_7d)
            },
            market_cap: quote.and_then(|q| q.market_cap_usd),
            sparkline_7d: if pegged {
                vec![]
            } else {
                quote.map(|q| q.sparkline_7d.clone()).unwrap_or_default()
            },
            quantity,
            value,
            pct: None,
            avg_cost: if quantity.is_zero() {
                Decimal::ZERO
            } else {
                total_cost / quantity
            },
            total_cost,
            realized_pnl: realized,
            unrealized_pnl: unrealized,
            pnl_pct: unrealized.and_then(|u| {
                (!total_cost.is_zero()).then(|| u / total_cost * Decimal::ONE_HUNDRED)
            }),
            has_estimates: has_est,
            incomplete,
            price_stale: !pegged && quote.is_some_and(|q| q.is_stale(input.now)),
            price_fetched_at: quote.map(|q| q.fetched_at),
        });
    }

    // Aave holdings only in the consolidated view.
    if input.wallet_id.is_none() {
        for h in input.external {
            let v = input.fx.convert(h.value_usd, "USD", input.base_currency);
            let q = h.coin_id.as_deref().and_then(|c| input.quotes.get(c));
            let sign = if h.is_debt {
                -Decimal::ONE
            } else {
                Decimal::ONE
            };
            rows.push(PositionRow {
                key: h.key.clone(),
                asset_ids: vec![],
                wallet_ids: vec![],
                coin_id: h.coin_id.clone(),
                symbol: h.symbol.clone(),
                name: h.name.clone(),
                image: q.and_then(|q| q.image.clone()),
                kind: AssetKind::Crypto,
                source: h.source.clone(),
                is_debt: h.is_debt,
                is_cash: false,
                price: v.and_then(|v| (!h.quantity.is_zero()).then(|| v / h.quantity)),
                change_1h: q.and_then(|q| q.change_1h),
                change_24h: q.and_then(|q| q.change_24h),
                change_7d: q.and_then(|q| q.change_7d),
                market_cap: q.and_then(|q| q.market_cap_usd),
                sparkline_7d: q.map(|q| q.sparkline_7d.clone()).unwrap_or_default(),
                quantity: h.quantity * sign,
                value: v.map(|v| v * sign),
                pct: None,
                avg_cost: Decimal::ZERO,
                total_cost: Decimal::ZERO,
                realized_pnl: Decimal::ZERO,
                unrealized_pnl: None,
                pnl_pct: None,
                has_estimates: false,
                incomplete: false,
                price_stale: false,
                price_fetched_at: None,
            });
        }
    }

    let total: Decimal = rows.iter().filter_map(|r| r.value).sum();
    for r in rows.iter_mut() {
        r.pct = r
            .value
            .and_then(|v| (!total.is_zero()).then(|| v / total * Decimal::ONE_HUNDRED));
    }
    rows.sort_by(|a, b| {
        b.value
            .unwrap_or_default()
            .cmp(&a.value.unwrap_or_default())
    });

    let mut change_value = Decimal::ZERO;
    let mut prev_total = Decimal::ZERO;
    for r in &rows {
        if let Some(v) = r.value {
            let prev = match r.change_24h {
                Some(c) if c > -Decimal::ONE_HUNDRED => {
                    v / (Decimal::ONE + c / Decimal::ONE_HUNDRED)
                }
                _ => v,
            };
            change_value += v - prev;
            prev_total += prev;
        }
    }
    let pnl_total: Decimal = rows
        .iter()
        .map(|r| r.realized_pnl + r.unrealized_pnl.unwrap_or_default())
        .sum();
    let cost_total: Decimal = rows.iter().map(|r| r.total_cost).sum();

    let units = input
        .display_units
        .iter()
        .map(|u| {
            let value = if crate::currency::is_fiat(u) {
                input.fx.convert(total, input.base_currency, u)
            } else {
                input
                    .unit_prices
                    .get(&u.to_uppercase())
                    .and_then(|p| (!p.is_zero()).then(|| total / p))
            };
            UnitTotal {
                unit: u.clone(),
                value,
            }
        })
        .collect();

    let btc_mission = input.wallet_id.and_then(|id| {
        let mission = wallets_in_scope.get(id)?.btc_mission.as_ref()?;
        let held: Decimal = rows
            .iter()
            .filter(|r| {
                !r.is_debt
                    && r.source == "wallet"
                    && r.coin_id
                        .as_deref()
                        .is_some_and(|c| BTC_LIKE_COINS.contains(&c))
            })
            .map(|r| r.quantity)
            .sum();
        Some(mission_progress(mission, held))
    });

    PortfolioView {
        btc_mission,
        allocation: allocation(&rows, total),
        summary: Summary {
            currency: input.base_currency.to_string(),
            total,
            change_24h_value: change_value,
            change_24h_pct: (!prev_total.is_zero())
                .then(|| change_value / prev_total * Decimal::ONE_HUNDRED),
            pnl_total,
            cost_total,
            units,
            unpriced,
            oldest_quote_at: oldest,
        },
        rows,
    }
}

/// Allocation by asset symbol; debts are excluded; slices < 2% go to "Outros".
pub fn allocation(rows: &[PositionRow], _total: Decimal) -> Vec<AllocationSlice> {
    let mut by_symbol: BTreeMap<String, Decimal> = BTreeMap::new();
    for r in rows.iter().filter(|r| !r.is_debt) {
        if let Some(v) = r.value.filter(|v| *v > Decimal::ZERO) {
            *by_symbol.entry(r.symbol.to_uppercase()).or_default() += v;
        }
    }
    let gross: Decimal = by_symbol.values().sum();
    if gross.is_zero() {
        return vec![];
    }
    let mut slices = vec![];
    let mut others = Decimal::ZERO;
    for (label, value) in by_symbol {
        let pct = value / gross * Decimal::ONE_HUNDRED;
        if pct < OTHERS_THRESHOLD_PCT {
            others += value;
        } else {
            slices.push(AllocationSlice {
                label,
                value,
                pct,
                is_others: false,
            });
        }
    }
    slices.sort_by_key(|s| std::cmp::Reverse(s.value));
    if !others.is_zero() {
        slices.push(AllocationSlice {
            label: "others".into(),
            value: others,
            pct: others / gross * Decimal::ONE_HUNDRED,
            is_others: true,
        });
    }
    slices
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{new_id, FundingSource, PriceSource, TxType};
    use rust_decimal_macros::dec;

    fn quote(id: &str, brl: Decimal, ch: Decimal) -> Quote {
        Quote {
            coin_id: id.into(),
            symbol: id.into(),
            prices: [("brl".to_string(), brl)].into(),
            change_1h: None,
            change_24h: Some(ch),
            change_7d: None,
            market_cap_usd: None,
            volume_24h_usd: None,
            sparkline_7d: vec![],
            image: None,
            fetched_at: Utc::now(),
            source: "test".into(),
        }
    }

    fn asset(w: &str, coin: &str) -> Asset {
        Asset {
            id: new_id(),
            wallet_id: w.into(),
            kind: AssetKind::Crypto,
            coin_id: Some(coin.into()),
            symbol: coin.to_uppercase(),
            name: coin.into(),
            image: None,
            manual_price: None,
            manual_price_currency: None,
        }
    }

    fn buy(a: &Asset, q: Decimal, p: Decimal) -> Transaction {
        Transaction {
            id: new_id(),
            asset_id: a.id.clone(),
            tx_type: TxType::Buy,
            quantity: q,
            unit_price: Some(p),
            price_source: PriceSource::User,
            price_currency: "BRL".into(),
            fee: Decimal::ZERO,
            fee_currency: None,
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: None,
            defi_event_id: None,
            date: Utc::now(),
            note: None,
        }
    }

    #[test]
    fn stablecoins_use_the_quote_and_fall_back_to_parity() {
        let w = Wallet::new("Caixa", "#000");
        let usdc = asset(&w.id, "usd-coin");
        let usdc = Asset {
            symbol: "USDC".into(),
            ..usdc
        };
        let txs = vec![buy(&usdc, dec!(1000), dec!(5))];
        // A quote with a depeg (0.98 USD = 4.90 BRL) is what the coin is worth.
        let q = quote("usd-coin", dec!(4.9), dec!(-2));
        let fx = FxTable::default().with("BRL", dec!(5));
        // (quotes, price, total, 24h change)
        let cases: [(HashMap<String, Quote>, _, _, _); 2] = [
            (
                [("usd-coin".to_string(), q)].into(),
                dec!(4.9),
                dec!(4900),
                dec!(-2),
            ),
            // No quote at all: parity with the dollar.
            (HashMap::new(), dec!(5), dec!(5000), dec!(0)),
        ];
        for (quotes, price, total, change) in cases {
            let wallets = vec![w.clone()];
            let assets = vec![usdc.clone()];
            let view = build_view(&ViewInput {
                wallets: &wallets,
                assets: &assets,
                transactions: &txs,
                quotes: &quotes,
                fx: &fx,
                base_currency: "BRL",
                wallet_id: None,
                display_units: &[],
                unit_prices: &BTreeMap::new(),
                external: &[],
                now: Utc::now(),
            });
            assert_eq!(view.rows[0].price, Some(price));
            assert_eq!(view.summary.total, total);
            assert_eq!(view.rows[0].change_24h, Some(change));
            assert!(view.summary.unpriced.is_empty());
        }
    }

    #[test]
    fn btc_mission_progress() {
        let m = crate::model::BtcMission::default();
        let p = mission_progress(&m, dec!(0.25));
        assert_eq!(p.milestones.len(), 10);
        assert_eq!(p.milestones[0], dec!(0.1));
        assert_eq!(p.milestones[9], dec!(1));
        assert_eq!(p.reached, 2);
        assert_eq!(p.next_milestone, Some(dec!(0.3)));
        assert_eq!(p.to_next, dec!(0.05));
        assert_eq!(p.remaining, dec!(0.75));
        assert_eq!(p.pct, dec!(25));
        assert!(!p.done);
        // Step that does not divide the target: the last milestone is the target itself.
        let m = crate::model::BtcMission {
            target: dec!(1),
            step: dec!(0.3),
        };
        let p = mission_progress(&m, dec!(1.2));
        assert_eq!(p.milestones, vec![dec!(0.3), dec!(0.6), dec!(0.9), dec!(1)]);
        assert_eq!(p.reached, 4);
        assert_eq!(p.pct, dec!(100));
        assert!(p.done);
        assert_eq!(p.next_milestone, None);
    }

    #[test]
    fn wallet_view_counts_btc_and_wrapped_btc_for_the_mission() {
        let mut w = Wallet::new("HODL", "#000");
        w.btc_mission = Some(crate::model::BtcMission::default());
        let btc = Asset {
            symbol: "BTC".into(),
            ..asset(&w.id, "bitcoin")
        };
        let wbtc = Asset {
            symbol: "WBTC".into(),
            ..asset(&w.id, "wrapped-bitcoin")
        };
        let eth = Asset {
            symbol: "ETH".into(),
            ..asset(&w.id, "ethereum")
        };
        let txs = vec![
            buy(&btc, dec!(0.3), dec!(60000)),
            buy(&wbtc, dec!(0.05), dec!(60000)),
            buy(&eth, dec!(2), dec!(3000)),
        ];
        let wallets = vec![w.clone()];
        let assets = vec![btc, wbtc, eth];
        let quotes = HashMap::new();
        let fx = FxTable::default();
        let mut input = ViewInput {
            wallets: &wallets,
            assets: &assets,
            transactions: &txs,
            quotes: &quotes,
            fx: &fx,
            base_currency: "USD",
            wallet_id: Some(&w.id),
            display_units: &[],
            unit_prices: &BTreeMap::new(),
            external: &[],
            now: Utc::now(),
        };
        let p = build_view(&input).btc_mission.unwrap();
        assert_eq!(p.held, dec!(0.35));
        assert_eq!(p.reached, 3);
        // Consolidated view: no mission.
        input.wallet_id = None;
        assert!(build_view(&input).btc_mission.is_none());
    }

    #[test]
    fn aggregates_same_coin_across_wallets_and_groups_others() {
        let mut w1 = Wallet::new("Binance", "#000");
        let w2 = Wallet::new("Ledger", "#111");
        let mut hidden = Wallet::new("Teste", "#222");
        hidden.exclude_from_total = true;
        let a1 = asset(&w1.id, "btc");
        let a2 = asset(&w2.id, "btc");
        let a3 = asset(&w2.id, "doge");
        let a4 = asset(&hidden.id, "btc");
        let usdc = Asset {
            kind: AssetKind::Fiat,
            coin_id: None,
            symbol: "BRL".into(),
            ..asset(&w1.id, "brl")
        };
        w1.cash_asset_ids.push(usdc.id.clone());
        let txs = vec![
            buy(&a1, dec!(1), dec!(100)),
            buy(&a2, dec!(1), dec!(200)),
            buy(&a3, dec!(1), dec!(5)),
            buy(&a4, dec!(10), dec!(100)),
            buy(&usdc, dec!(95), dec!(1)),
        ];
        let quotes: HashMap<String, Quote> = [
            ("btc".to_string(), quote("btc", dec!(300), dec!(50))),
            ("doge".to_string(), quote("doge", dec!(5), dec!(0))),
        ]
        .into();
        let fx = FxTable::default().with("BRL", dec!(5));
        let units = vec!["BRL".to_string(), "USD".to_string(), "BTC".to_string()];
        let unit_prices: BTreeMap<String, Decimal> = [("BTC".to_string(), dec!(300))].into();
        let wallets = vec![w1, w2, hidden];
        let assets = vec![a1, a2, a3, a4, usdc];
        let view = build_view(&ViewInput {
            wallets: &wallets,
            assets: &assets,
            transactions: &txs,
            quotes: &quotes,
            fx: &fx,
            base_currency: "BRL",
            wallet_id: None,
            display_units: &units,
            unit_prices: &unit_prices,
            external: &[],
            now: Utc::now(),
        });
        assert_eq!(view.rows.len(), 3);
        let btc = &view.rows[0];
        assert_eq!(btc.quantity, dec!(2));
        assert_eq!(btc.avg_cost, dec!(150));
        assert_eq!(btc.value, Some(dec!(600)));
        assert_eq!(view.summary.total, dec!(700));
        assert_eq!(view.summary.units[1].value, Some(dec!(140)));
        assert_eq!(
            view.summary.units[2].value.unwrap().round_dp(6),
            dec!(2.333333)
        );
        // 24h: btc 600 now, 400 before → +200
        assert_eq!(view.summary.change_24h_value, dec!(200));
        assert!(view.rows.iter().any(|r| r.is_cash));
        // doge = 5/700 < 2% → others
        assert!(view.allocation.last().unwrap().is_others);
        assert_eq!(view.allocation.len(), 3);
    }
}
