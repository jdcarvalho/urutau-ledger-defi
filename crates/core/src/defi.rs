//! Aave positions: own capital vs leverage (RF7).
//!
//! The on-chain position is the source of truth for balances. Local data adds where the
//! money came from (own capital) and what each loan was for. Own capital is measured in
//! quantities of the deposited assets (the "basket"), not in dollars.
//!
//! * A = own capital contributed (marked supplies + repays with new capital)
//! * R = withdrawals (withdraws + borrows marked as expense), converted into the basket
//! * Capital at risk = max(0, A − R); realized profit = max(0, R − A)
//! * Total result = PL + R − A; unrealized = PL − capital at risk

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model::Id;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiAccount {
    pub id: Id,
    /// `aave-v3` (v4 uses the same service with another endpoint).
    pub protocol: String,
    pub address: String,
    #[serde(default)]
    pub ens: Option<String>,
    pub label: String,
    /// Chain slugs: ethereum, arbitrum, base, polygon, optimism…
    pub chains: Vec<String>,
    /// Units the result is shown in, e.g. ["BTC", "ETH", "USD"].
    #[serde(default)]
    pub display_units: Vec<String>,
    /// Last block read per chain.
    #[serde(default)]
    #[ts(type = "Record<string, number>")]
    pub last_synced_block: BTreeMap<String, u64>,
    #[serde(default)]
    pub last_synced_at: Option<DateTime<Utc>>,
    /// Cutoff: history before this instant is not read. Set when the account was added with the
    /// position empty and the user chose not to classify the earlier transactions.
    #[serde(default)]
    pub history_start: Option<DateTime<Utc>>,
    /// Leverage the user aims for (collateral ÷ own equity), e.g. 2.5. The position screen tells
    /// how much debt to repay to get back to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "string | null")]
    pub target_leverage: Option<Decimal>,
    /// Stablecoins kept outside the position to repay debt when the price falls, in USD.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(type = "string | null")]
    pub reserve_usd: Option<Decimal>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DefiEventType {
    Supply,
    Withdraw,
    Borrow,
    Repay,
    Liquidation,
    /// Reconciliation adjustment created by the app (history gap, interest).
    Adjustment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Classification {
    /// Supply marked as own capital.
    OwnCapital,
    /// Default for supplies and borrows.
    Leverage,
    /// Borrow spent outside the position (counts as a withdrawal).
    Expense,
    /// Repay funded with the position itself (default).
    FromPosition,
    /// Repay funded with fresh own capital (adds to A).
    NewCapital,
    /// Default for withdraws.
    Withdrawal,
    /// Liquidation: a loss, no effect on own capital.
    Loss,
    /// Adjustment the user chose to ignore.
    Ignored,
}

impl Classification {
    pub fn default_for(t: DefiEventType) -> Self {
        match t {
            DefiEventType::Supply | DefiEventType::Borrow => Classification::Leverage,
            DefiEventType::Repay => Classification::FromPosition,
            DefiEventType::Withdraw => Classification::Withdrawal,
            DefiEventType::Liquidation => Classification::Loss,
            DefiEventType::Adjustment => Classification::Ignored,
        }
    }

    /// Classifications allowed for each event type.
    pub fn allowed(t: DefiEventType, c: Classification) -> bool {
        use Classification::*;
        match t {
            DefiEventType::Supply => matches!(c, OwnCapital | Leverage),
            DefiEventType::Borrow => matches!(c, Leverage | Expense),
            DefiEventType::Repay => matches!(c, FromPosition | NewCapital),
            DefiEventType::Withdraw => c == Withdrawal,
            DefiEventType::Liquidation => c == Loss,
            DefiEventType::Adjustment => matches!(c, Ignored | OwnCapital | Withdrawal),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiEvent {
    pub id: Id,
    /// Omitted in the exported file (events are nested under their account).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account_id: Id,
    pub chain: String,
    /// Pool / market address.
    #[serde(default)]
    pub market: String,
    pub tx_hash: String,
    /// Disambiguates several events of one transaction (the API has no log index).
    #[serde(default)]
    pub log_index: u32,
    #[serde(rename = "type")]
    pub event_type: DefiEventType,
    /// Underlying asset symbol (WBTC, USDC…).
    pub asset: String,
    #[serde(default)]
    pub asset_address: Option<String>,
    /// Signed for adjustments; positive otherwise.
    #[ts(type = "string")]
    pub amount: Decimal,
    /// USD value at the event date (entry cost for supplies).
    #[serde(default)]
    #[ts(type = "string | null")]
    pub value_usd_at_date: Option<Decimal>,
    /// Liquidation only: debt asset and amount repaid by the liquidator.
    #[serde(default)]
    pub debt_asset: Option<String>,
    #[serde(default)]
    #[ts(type = "string | null")]
    pub debt_amount: Option<Decimal>,
    /// Adjustments only: true when the adjustment is on the debt side.
    #[serde(default)]
    pub is_debt: bool,
    pub date: DateTime<Utc>,
    pub classification: Classification,
    /// The user reviewed the classification (drives the "New deposits" list).
    #[serde(default)]
    pub reviewed: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub borrow_round_id: Option<Id>,
    /// Withdraw only: wallet that receives the amount (e.g. HOLD).
    #[serde(default)]
    pub destination_wallet_id: Option<Id>,
    /// Supply marked as own capital only: wallet the amount came from (e.g. HOLD). The app records
    /// the matching outflow there, so the amount isn't counted both in the wallet and in Aave.
    #[serde(default)]
    pub source_wallet_id: Option<Id>,
    /// With a source wallet: what left that wallet, when more than the supplied amount (the
    /// difference is a fee, e.g. a swap or bridge into the supplied token). None: the same amount.
    #[serde(default)]
    #[ts(type = "string | null")]
    pub source_amount: Option<Decimal>,
    /// The user dropped this event from the history (e.g. old transactions of a position that
    /// was already closed). Kept stored so a sync doesn't bring it back; left out of the capital
    /// report, the reconciliation and the wallet entries.
    #[serde(default)]
    pub ignored: bool,
}

/// Namespace of the Aave event ids (UUID v5). Never change it: ids already stored and synced
/// would stop matching.
const AAVE_EVENT_NAMESPACE: uuid::Uuid =
    uuid::Uuid::from_u128(0x0c21e3f2_3af0_4877_8417_ded99826f0f8);

/// Id of an event read from Aave, the same on every device: derived from the user's address and
/// the event's natural key, so devices that read the same history independently agree on it
/// (borrow rounds, classifications and wallet entries point at events by id).
pub fn aave_event_id(
    address: &str,
    chain: &str,
    tx_hash: &str,
    log_index: u32,
    event_type: DefiEventType,
) -> Id {
    let kind = serde_json::to_value(event_type)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
    let name = format!(
        "aave|{}|{}|{}|{}|{}",
        address.trim().to_lowercase(),
        chain,
        tx_hash.to_lowercase(),
        log_index,
        kind
    );
    uuid::Uuid::new_v5(&AAVE_EVENT_NAMESPACE, name.as_bytes()).to_string()
}

/// Id of an Aave account, the same on every device: one account reads one address on one
/// network, so two devices that add the same position end up with one account, not two.
pub fn aave_account_id(protocol: &str, address: &str, chain: &str) -> Id {
    let name = format!(
        "account|{}|{}|{}",
        protocol,
        address.trim().to_lowercase(),
        chain
    );
    uuid::Uuid::new_v5(&AAVE_EVENT_NAMESPACE, name.as_bytes()).to_string()
}

/// Prefix of the tx hash of adjustments the user enters by hand (they keep a random id).
pub const ADJUSTMENT_TX_PREFIX: &str = "adjustment:";

impl DefiAccount {
    /// The id this account should have (see [`aave_account_id`]). An account still reading
    /// several networks (before the split) keeps its id.
    pub fn deterministic_id(&self) -> Id {
        match self.chains.as_slice() {
            [chain] => aave_account_id(&self.protocol, &self.address, chain),
            _ => self.id.clone(),
        }
    }
}

impl DefiEvent {
    /// Entered by hand, not read from the chain.
    pub fn is_manual(&self) -> bool {
        self.tx_hash.starts_with(ADJUSTMENT_TX_PREFIX)
    }

    /// The id this event should have (see [`aave_event_id`]); manual adjustments keep theirs.
    pub fn deterministic_id(&self, address: &str) -> Id {
        if self.is_manual() {
            return self.id.clone();
        }
        aave_event_id(
            address,
            &self.chain,
            &self.tx_hash,
            self.log_index,
            self.event_type,
        )
    }

    /// An event as it travels in Urutau Sync: without the user's decisions, which are a record of
    /// their own. They start as the default for its type.
    pub fn from_history(data: &serde_json::Value) -> Result<Self, serde_json::Error> {
        let mut data = data.clone();
        if let Some(m) = data.as_object_mut() {
            let kind: DefiEventType =
                serde_json::from_value(m.get("type").cloned().unwrap_or_default())?;
            m.insert(
                "classification".into(),
                serde_json::to_value(Classification::default_for(kind))?,
            );
        }
        serde_json::from_value(data)
    }

    pub fn price_usd_at_date(&self) -> Option<Decimal> {
        let v = self.value_usd_at_date?;
        (!self.amount.is_zero()).then(|| v / self.amount.abs())
    }

    /// Natural key for idempotent sync.
    pub fn natural_key(&self) -> (String, String, u32, DefiEventType) {
        (
            self.chain.clone(),
            self.tx_hash.to_lowercase(),
            self.log_index,
            self.event_type,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum BorrowKind {
    Leverage,
    Expense,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BorrowRound {
    pub id: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub account_id: Id,
    pub kind: BorrowKind,
    pub reason: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub event_ids: Vec<Id>,
    #[serde(default)]
    pub linked_transaction_ids: Vec<Id>,
}

/// Default borrow reasons (editable list). Keys are i18n keys.
pub const LEVERAGE_REASONS: &[&str] = &[
    "recompra_colateral",
    "compra_outro_ativo",
    "yield_outro_protocolo",
];
pub const EXPENSE_REASONS: &[&str] = &[
    "despesa_pessoal",
    "quitacao_divida_externa",
    "compra_de_bem",
    "reserva_emergencia",
    "outro",
];

/// Prices in USD used by the capital engine.
pub trait UsdPrices {
    /// Current price.
    fn now(&self, symbol: &str) -> Option<Decimal>;
    /// Historical price at a date (daily granularity is enough).
    fn at(&self, symbol: &str, date: DateTime<Utc>) -> Option<Decimal>;
}

/// Simple in-memory implementation; historical lookups fall back to the current price.
#[derive(Debug, Default, Clone)]
pub struct PriceTable {
    pub now: BTreeMap<String, Decimal>,
    /// (symbol, yyyy-mm-dd) → price
    pub history: BTreeMap<(String, String), Decimal>,
}

impl PriceTable {
    pub fn set_now(&mut self, s: &str, p: Decimal) -> &mut Self {
        self.now.insert(normalize_symbol(s), p);
        self
    }
    pub fn set_at(&mut self, s: &str, date: DateTime<Utc>, p: Decimal) -> &mut Self {
        self.history.insert(
            (normalize_symbol(s), date.format("%Y-%m-%d").to_string()),
            p,
        );
        self
    }
}

impl UsdPrices for PriceTable {
    fn now(&self, symbol: &str) -> Option<Decimal> {
        let s = normalize_symbol(symbol);
        if s == "USD" {
            return Some(Decimal::ONE);
        }
        self.now.get(&s).copied()
    }
    fn at(&self, symbol: &str, date: DateTime<Utc>) -> Option<Decimal> {
        let s = normalize_symbol(symbol);
        if s == "USD" {
            return Some(Decimal::ONE);
        }
        self.history
            .get(&(s, date.format("%Y-%m-%d").to_string()))
            .copied()
    }
}

/// Wrapped/bridged tickers that track the same asset share a price and a display unit.
pub fn normalize_symbol(s: &str) -> String {
    let u = s.trim().to_uppercase();
    match u.as_str() {
        "WBTC" | "CBBTC" | "TBTC" | "BTC.B" | "LBTC" => "BTC".into(),
        "WETH" | "WETH.E" => "ETH".into(),
        "WPOL" | "WMATIC" | "MATIC" => "POL".into(),
        "USDC.E" | "USDBC" => "USDC".into(),
        _ => u,
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BasketItem {
    pub symbol: String,
    #[ts(type = "string")]
    pub contributed: Decimal,
    #[ts(type = "string")]
    pub withdrawn: Decimal,
}

/// Result of the own-capital calculation in one display unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UnitResult {
    pub unit: String,
    /// A in this unit (basket valued at today's prices).
    #[ts(type = "string")]
    pub contributed: Decimal,
    /// R in this unit.
    #[ts(type = "string")]
    pub withdrawn: Decimal,
    #[ts(type = "string")]
    pub net_worth: Decimal,
    #[ts(type = "string")]
    pub capital_at_risk: Decimal,
    #[ts(type = "string")]
    pub realized_profit: Decimal,
    #[ts(type = "string")]
    pub unrealized_profit: Decimal,
    #[ts(type = "string")]
    pub total_result: Decimal,
    /// Total result / A × 100. `None` when nothing was contributed.
    #[ts(type = "string | null")]
    pub return_pct: Option<Decimal>,
}

/// How a withdrawal splits between recovered capital and realized profit (for HOLD entries).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WithdrawalSplit {
    pub event_id: Id,
    pub asset: String,
    #[ts(type = "string")]
    pub recovered_amount: Decimal,
    #[ts(type = "string")]
    pub profit_amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CapitalReport {
    pub basket: Vec<BasketItem>,
    pub units: Vec<UnitResult>,
    /// Entry cost: USD value at date of the own capital contributed.
    #[ts(type = "string")]
    pub entry_cost_usd: Decimal,
    #[ts(type = "string")]
    pub withdrawn_usd: Decimal,
    #[ts(type = "string")]
    pub net_worth_usd: Decimal,
    /// PL + withdrawn − entry cost, in USD.
    #[ts(type = "string")]
    pub result_usd: Decimal,
    /// R / A × 100, capped at 100.
    #[ts(type = "string")]
    pub recovered_pct: Decimal,
    pub splits: Vec<WithdrawalSplit>,
    /// No supply is marked as own capital: the result is meaningless (risk mitigation).
    pub no_own_capital: bool,
    /// Some historical price was missing and today's price was used instead.
    pub approximate: bool,
    /// Symbols without a current price (excluded from unit conversions).
    pub missing_prices: Vec<String>,
}

#[derive(Default)]
struct Basket {
    a: BTreeMap<String, Decimal>,
    r: BTreeMap<String, Decimal>,
}

impl Basket {
    /// Σ A_i · p_i(date)
    fn value_at(
        &self,
        prices: &dyn UsdPrices,
        date: DateTime<Utc>,
        approx: &mut bool,
    ) -> Option<Decimal> {
        let mut total = Decimal::ZERO;
        for (s, q) in &self.a {
            let p = prices.at(s, date).or_else(|| {
                *approx = true;
                prices.now(s)
            })?;
            total += q * p;
        }
        Some(total)
    }

    fn withdrawn_value_at(&self, prices: &dyn UsdPrices, date: DateTime<Utc>) -> Decimal {
        self.r
            .iter()
            .filter_map(|(s, q)| prices.at(s, date).or_else(|| prices.now(s)).map(|p| q * p))
            .sum()
    }
}

fn event_usd(e: &DefiEvent, prices: &dyn UsdPrices, approx: &mut bool) -> Option<Decimal> {
    if let Some(v) = e.value_usd_at_date {
        return Some(v);
    }
    if let Some(p) = prices.at(&e.asset, e.date) {
        return Some(p * e.amount.abs());
    }
    *approx = true;
    prices.now(&e.asset).map(|p| p * e.amount.abs())
}

/// Computes the own capital report.
///
/// * `collateral_usd` / `debt_usd`: current on-chain totals (interest included).
/// * `units`: display units, e.g. ["BTC", "ETH", "USD"].
pub fn capital_report(
    events: &[DefiEvent],
    collateral_usd: Decimal,
    debt_usd: Decimal,
    units: &[String],
    prices: &dyn UsdPrices,
) -> CapitalReport {
    let mut evs: Vec<&DefiEvent> = events.iter().filter(|e| !e.ignored).collect();
    evs.sort_by_key(|e| (e.date, e.log_index));

    let mut b = Basket::default();
    let mut approx = false;
    let mut entry_cost = Decimal::ZERO;
    let mut withdrawn_usd = Decimal::ZERO;
    let mut splits = vec![];

    for e in evs {
        let sym = normalize_symbol(&e.asset);
        match (e.event_type, e.classification) {
            (DefiEventType::Supply, Classification::OwnCapital)
            | (DefiEventType::Adjustment, Classification::OwnCapital) => {
                *b.a.entry(sym).or_default() += e.amount.abs();
                entry_cost += event_usd(e, prices, &mut approx).unwrap_or_default();
            }
            (DefiEventType::Repay, Classification::NewCapital) => {
                let usd = event_usd(e, prices, &mut approx).unwrap_or_default();
                entry_cost += usd;
                match b.value_at(prices, e.date, &mut approx) {
                    Some(total) if !total.is_zero() => {
                        let factor = usd / total;
                        let adds: Vec<(String, Decimal)> =
                            b.a.iter().map(|(s, q)| (s.clone(), q * factor)).collect();
                        for (s, q) in adds {
                            *b.a.entry(s).or_default() += q;
                        }
                    }
                    // Empty basket: the repaid asset itself becomes own capital.
                    _ => *b.a.entry(sym).or_default() += e.amount.abs(),
                }
            }
            (DefiEventType::Withdraw, Classification::Withdrawal)
            | (DefiEventType::Borrow, Classification::Expense)
            | (DefiEventType::Adjustment, Classification::Withdrawal) => {
                let usd = event_usd(e, prices, &mut approx).unwrap_or_default();
                withdrawn_usd += usd;
                let total = b.value_at(prices, e.date, &mut approx).unwrap_or_default();
                let (recovered_frac, w) = if total.is_zero() {
                    (Decimal::ZERO, Decimal::ZERO)
                } else {
                    let before = b.withdrawn_value_at(prices, e.date) / total;
                    let w = usd / total;
                    let room = (Decimal::ONE - before).max(Decimal::ZERO);
                    (
                        if w.is_zero() {
                            Decimal::ZERO
                        } else {
                            w.min(room) / w
                        },
                        w,
                    )
                };
                // Single-asset basket withdrawn in that same asset converts exactly.
                if b.a.len() == 1 && b.a.contains_key(&sym) {
                    *b.r.entry(sym.clone()).or_default() += e.amount.abs();
                } else if !w.is_zero() {
                    let adds: Vec<(String, Decimal)> =
                        b.a.iter().map(|(s, q)| (s.clone(), q * w)).collect();
                    for (s, q) in adds {
                        *b.r.entry(s).or_default() += q;
                    }
                }
                if e.event_type == DefiEventType::Withdraw {
                    let amt = e.amount.abs();
                    let recovered = (amt * recovered_frac).round_dp(18);
                    splits.push(WithdrawalSplit {
                        event_id: e.id.clone(),
                        asset: e.asset.clone(),
                        recovered_amount: recovered,
                        profit_amount: amt - recovered,
                    });
                }
            }
            _ => {}
        }
    }

    let net_usd = collateral_usd - debt_usd;
    let mut missing = vec![];
    let basket_now = |m: &BTreeMap<String, Decimal>, missing: &mut Vec<String>| -> Decimal {
        m.iter()
            .map(|(s, q)| match prices.now(s) {
                Some(p) => q * p,
                None => {
                    if !missing.contains(s) {
                        missing.push(s.clone());
                    }
                    Decimal::ZERO
                }
            })
            .sum()
    };
    let a_usd = basket_now(&b.a, &mut missing);
    let r_usd = basket_now(&b.r, &mut missing);

    let unit_results = units
        .iter()
        .filter_map(|u| {
            // Single-asset basket shown in its own unit: use exact quantities.
            let us = normalize_symbol(u);
            let (a, r, pl) = if b.a.len() == 1 && b.a.contains_key(&us) {
                let p = prices.now(&us)?;
                (
                    b.a[&us],
                    b.r.get(&us).copied().unwrap_or_default(),
                    net_usd / p,
                )
            } else {
                let p = prices.now(&us)?;
                if p.is_zero() {
                    return None;
                }
                (a_usd / p, r_usd / p, net_usd / p)
            };
            let risk = (a - r).max(Decimal::ZERO);
            let total = pl + r - a;
            Some(UnitResult {
                unit: u.clone(),
                contributed: a,
                withdrawn: r,
                net_worth: pl,
                capital_at_risk: risk,
                realized_profit: (r - a).max(Decimal::ZERO),
                unrealized_profit: pl - risk,
                total_result: total,
                return_pct: (!a.is_zero()).then(|| total / a * Decimal::ONE_HUNDRED),
            })
        })
        .collect();

    let recovered_pct = if a_usd.is_zero() {
        Decimal::ZERO
    } else {
        (r_usd / a_usd * Decimal::ONE_HUNDRED).min(Decimal::ONE_HUNDRED)
    };

    let symbols: Vec<String> =
        b.a.keys()
            .chain(b.r.keys())
            .cloned()
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
    CapitalReport {
        basket: symbols
            .into_iter()
            .map(|s| BasketItem {
                contributed: b.a.get(&s).copied().unwrap_or_default(),
                withdrawn: b.r.get(&s).copied().unwrap_or_default(),
                symbol: s,
            })
            .collect(),
        units: unit_results,
        entry_cost_usd: entry_cost,
        withdrawn_usd,
        net_worth_usd: net_usd,
        result_usd: net_usd + withdrawn_usd - entry_cost,
        recovered_pct,
        splits,
        no_own_capital: b.a.is_empty(),
        approximate: approx,
        missing_prices: missing,
    }
}

/// Health factor after withdrawing `withdraw_usd` of collateral.
///
/// HF = Σ collateral·LT / debt. `asset_lt` is the liquidation threshold of the withdrawn
/// asset (falls back to the account average).
pub fn projected_health_factor(
    collateral_usd: Decimal,
    debt_usd: Decimal,
    avg_liquidation_threshold: Decimal,
    withdraw_usd: Decimal,
    asset_lt: Option<Decimal>,
) -> Option<Decimal> {
    if debt_usd.is_zero() {
        return None; // infinite
    }
    let lt = asset_lt.unwrap_or(avg_liquidation_threshold);
    let weighted = collateral_usd * avg_liquidation_threshold - withdraw_usd * lt;
    Some((weighted / debt_usd).max(Decimal::ZERO))
}

/// Reconciliation of locally computed balances against on-chain balances (RF: "Visão local").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReconciliationLine {
    pub chain: String,
    pub asset: String,
    pub is_debt: bool,
    #[ts(type = "string")]
    pub computed: Decimal,
    #[ts(type = "string")]
    pub on_chain: Decimal,
    /// on_chain − computed
    #[ts(type = "string")]
    pub difference: Decimal,
    /// Difference explained by accrued interest (≥ 0 over a non-empty history).
    pub is_interest: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OnChainBalance {
    pub chain: String,
    pub asset: String,
    #[ts(type = "string")]
    pub amount: Decimal,
    pub is_debt: bool,
}

pub fn reconcile(events: &[DefiEvent], on_chain: &[OnChainBalance]) -> Vec<ReconciliationLine> {
    let mut computed: BTreeMap<(String, String, bool), Decimal> = BTreeMap::new();
    for e in events.iter().filter(|e| !e.ignored) {
        let key = |sym: &str, debt: bool| (e.chain.clone(), sym.to_uppercase(), debt);
        let a = e.amount;
        match e.event_type {
            DefiEventType::Supply => *computed.entry(key(&e.asset, false)).or_default() += a,
            DefiEventType::Withdraw => *computed.entry(key(&e.asset, false)).or_default() -= a,
            DefiEventType::Borrow => *computed.entry(key(&e.asset, true)).or_default() += a,
            DefiEventType::Repay => *computed.entry(key(&e.asset, true)).or_default() -= a,
            DefiEventType::Liquidation => {
                *computed.entry(key(&e.asset, false)).or_default() -= a;
                if let (Some(da), Some(dq)) = (&e.debt_asset, e.debt_amount) {
                    *computed.entry(key(da, true)).or_default() -= dq;
                }
            }
            DefiEventType::Adjustment => {
                *computed.entry(key(&e.asset, e.is_debt)).or_default() += a
            }
        }
    }
    let mut lines = vec![];
    let mut seen = std::collections::BTreeSet::new();
    for b in on_chain {
        let k = (b.chain.clone(), b.asset.to_uppercase(), b.is_debt);
        let c = computed.get(&k).copied().unwrap_or_default();
        seen.insert(k);
        lines.push(line(&b.chain, &b.asset, b.is_debt, c, b.amount));
    }
    for ((chain, asset, debt), c) in computed {
        if !seen.contains(&(chain.clone(), asset.clone(), debt)) && !c.is_zero() {
            lines.push(line(&chain, &asset, debt, c, Decimal::ZERO));
        }
    }
    lines
}

fn line(
    chain: &str,
    asset: &str,
    is_debt: bool,
    computed: Decimal,
    on_chain: Decimal,
) -> ReconciliationLine {
    let diff = on_chain - computed;
    // Interest only grows balances. Dust below 1e-6 of the position after a full exit is also interest.
    let is_interest = computed > Decimal::ZERO && diff >= Decimal::ZERO;
    ReconciliationLine {
        chain: chain.into(),
        asset: asset.into(),
        is_debt,
        computed,
        on_chain,
        difference: diff,
        is_interest: is_interest || diff.is_zero(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use rust_decimal_macros::dec;

    fn d(day: i64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::days(day)
    }

    fn ev(
        t: DefiEventType,
        asset: &str,
        amount: Decimal,
        usd: Decimal,
        day: i64,
        c: Classification,
    ) -> DefiEvent {
        DefiEvent {
            id: crate::model::new_id(),
            account_id: "acc".into(),
            chain: "ethereum".into(),
            market: String::new(),
            tx_hash: format!("0x{day}{amount}"),
            log_index: 0,
            event_type: t,
            asset: asset.into(),
            asset_address: None,
            amount,
            value_usd_at_date: Some(usd),
            debt_asset: None,
            debt_amount: None,
            is_debt: false,
            date: d(day),
            classification: c,
            reviewed: true,
            reason: None,
            note: None,
            borrow_round_id: None,
            destination_wallet_id: None,
            source_wallet_id: None,
            source_amount: None,
            ignored: false,
        }
    }

    fn prd_events() -> Vec<DefiEvent> {
        use Classification::*;
        use DefiEventType::*;
        vec![
            ev(Supply, "BTC", dec!(0.3), dec!(18000), 0, OwnCapital),
            ev(Borrow, "USDC", dec!(6000), dec!(6000), 1, Leverage),
            ev(Supply, "BTC", dec!(0.1), dec!(6000), 2, Leverage),
        ]
    }

    fn prices(btc: Decimal) -> PriceTable {
        let mut p = PriceTable::default();
        p.set_now("BTC", btc).set_now("ETH", dec!(4000));
        p
    }

    #[test]
    fn prd_example_btc_80k() {
        let r = capital_report(
            &prd_events(),
            dec!(32000),
            dec!(6300),
            &["BTC".into(), "USD".into()],
            &prices(dec!(80000)),
        );
        let btc = &r.units[0];
        assert_eq!(btc.contributed, dec!(0.3));
        assert_eq!(btc.net_worth, dec!(0.32125));
        assert_eq!(btc.total_result, dec!(0.02125));
        assert_eq!(btc.return_pct.unwrap().round_dp(1), dec!(7.1));
        assert_eq!(r.entry_cost_usd, dec!(18000));
        assert_eq!(r.result_usd, dec!(7700));
        let usd = &r.units[1];
        assert_eq!(usd.contributed, dec!(24000));
        assert!(!r.no_own_capital);
    }

    #[test]
    fn prd_example_btc_50k() {
        let r = capital_report(
            &prd_events(),
            dec!(20000),
            dec!(6300),
            &["BTC".into()],
            &prices(dec!(50000)),
        );
        let btc = &r.units[0];
        assert_eq!(btc.net_worth, dec!(0.274));
        assert_eq!(btc.total_result, dec!(-0.026));
        assert_eq!(btc.return_pct.unwrap().round_dp(1), dec!(-8.7));
    }

    #[test]
    fn prd_withdrawals_to_hold() {
        use Classification::*;
        use DefiEventType::*;
        let p = prices(dec!(150000));
        let units = vec!["BTC".to_string()];
        // (withdraw amount, collateral BTC after, expected risk, realized, PL)
        let steps = [
            (dec!(0.2), dec!(0.2), dec!(0.1), dec!(0), dec!(0.158)),
            (dec!(0.1), dec!(0.1), dec!(0), dec!(0), dec!(0.058)),
            (dec!(0.03), dec!(0.07), dec!(0), dec!(0.03), dec!(0.028)),
        ];
        let mut events = prd_events();
        let before = capital_report(&events, dec!(60000), dec!(6300), &units, &p);
        assert_eq!(before.units[0].net_worth, dec!(0.358));
        assert_eq!(before.units[0].total_result, dec!(0.058));
        for (i, (w, coll, risk, realized, pl)) in steps.iter().enumerate() {
            events.push(ev(
                Withdraw,
                "WBTC",
                *w,
                w * dec!(150000),
                10 + i as i64,
                Withdrawal,
            ));
            let r = capital_report(&events, coll * dec!(150000), dec!(6300), &units, &p);
            let u = &r.units[0];
            assert_eq!(u.capital_at_risk, *risk, "step {i}");
            assert_eq!(u.realized_profit, *realized, "step {i}");
            assert_eq!(u.net_worth, *pl, "step {i}");
            assert_eq!(u.total_result, dec!(0.058), "step {i}");
        }
        let r = capital_report(&events, dec!(10500), dec!(6300), &units, &p);
        assert_eq!(r.recovered_pct, dec!(100));
        assert_eq!(r.splits.len(), 3);
        assert_eq!(r.splits[0].recovered_amount, dec!(0.2));
        assert_eq!(r.splits[1].recovered_amount, dec!(0.1));
        assert_eq!(r.splits[1].profit_amount, dec!(0));
        assert_eq!(r.splits[2].profit_amount, dec!(0.03));
    }

    #[test]
    fn expense_borrow_counts_as_withdrawal_converted_at_date() {
        use Classification::*;
        use DefiEventType::*;
        let mut p = prices(dec!(80000));
        p.set_at("BTC", d(5), dec!(40000));
        let events = vec![
            ev(Supply, "BTC", dec!(1), dec!(40000), 0, OwnCapital),
            ev(Borrow, "USDC", dec!(4000), dec!(4000), 5, Expense),
        ];
        let r = capital_report(&events, dec!(80000), dec!(4000), &["BTC".into()], &p);
        // 4000 USD at 40k = 0.1 BTC withdrawn
        assert_eq!(r.units[0].withdrawn, dec!(0.1));
        assert_eq!(r.units[0].capital_at_risk, dec!(0.9));
    }

    #[test]
    fn no_marked_supply_is_flagged() {
        let mut evs = prd_events();
        evs[0].classification = Classification::Leverage;
        let r = capital_report(
            &evs,
            dec!(32000),
            dec!(6300),
            &["BTC".into()],
            &prices(dec!(80000)),
        );
        assert!(r.no_own_capital);
        assert_eq!(r.units[0].return_pct, None);
    }

    #[test]
    fn repay_with_new_capital_adds_to_basket() {
        use Classification::*;
        use DefiEventType::*;
        let mut p = prices(dec!(50000));
        p.set_at("BTC", d(3), dec!(50000));
        let events = vec![
            ev(Supply, "BTC", dec!(1), dec!(50000), 0, OwnCapital),
            ev(Repay, "USDC", dec!(5000), dec!(5000), 3, NewCapital),
        ];
        let r = capital_report(&events, dec!(50000), dec!(0), &["BTC".into()], &p);
        assert_eq!(r.units[0].contributed, dec!(1.1));
        assert_eq!(r.entry_cost_usd, dec!(55000));
    }

    #[test]
    fn projected_hf() {
        // C=10000, LT=0.85, D=5000 → HF 1.7; withdraw 2000 → (8500−1700)/5000 = 1.36
        assert_eq!(
            projected_health_factor(dec!(10000), dec!(5000), dec!(0.85), dec!(0), None),
            Some(dec!(1.7))
        );
        assert_eq!(
            projected_health_factor(dec!(10000), dec!(5000), dec!(0.85), dec!(2000), None),
            Some(dec!(1.36))
        );
        assert_eq!(
            projected_health_factor(dec!(10000), dec!(0), dec!(0.85), dec!(2000), None),
            None
        );
    }

    #[test]
    fn reconciliation_flags_interest_and_gaps() {
        use Classification::*;
        use DefiEventType::*;
        let events = prd_events();
        let lines = reconcile(
            &events,
            &[
                OnChainBalance {
                    chain: "ethereum".into(),
                    asset: "BTC".into(),
                    amount: dec!(0.4001),
                    is_debt: false,
                },
                OnChainBalance {
                    chain: "ethereum".into(),
                    asset: "USDC".into(),
                    amount: dec!(6300),
                    is_debt: true,
                },
            ],
        );
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().all(|l| l.is_interest));
        assert_eq!(lines[1].difference, dec!(300));
        // History gap: less on-chain than computed.
        let gap = reconcile(
            &[ev(Supply, "BTC", dec!(1), dec!(1), 0, OwnCapital)],
            &[OnChainBalance {
                chain: "ethereum".into(),
                asset: "BTC".into(),
                amount: dec!(0.5),
                is_debt: false,
            }],
        );
        assert!(!gap[0].is_interest);
    }
}

#[cfg(test)]
mod event_id_tests {
    use super::*;

    #[test]
    fn aave_event_ids_are_stable_and_ignore_case() {
        let a = aave_event_id("0xAbC", "base", "0xDEAD", 2, DefiEventType::Supply);
        assert_eq!(
            a,
            aave_event_id(" 0xabc ", "base", "0xdead", 2, DefiEventType::Supply)
        );
        assert_ne!(
            a,
            aave_event_id("0xabc", "base", "0xdead", 3, DefiEventType::Supply)
        );
        assert_ne!(
            a,
            aave_event_id("0xabc", "base", "0xdead", 2, DefiEventType::Withdraw)
        );
        assert_ne!(
            a,
            aave_event_id("0xabc", "arbitrum", "0xdead", 2, DefiEventType::Supply)
        );
        assert!(uuid::Uuid::parse_str(&a).is_ok());
        // Pinned: a change here would break ids already stored and synced.
        assert_eq!(a, "9e07ecbd-1094-5909-ac20-2be9bc897f1b");
        let acc = aave_account_id("aave-v3", "0xAbC", "base");
        assert_eq!(acc, aave_account_id("aave-v3", "0xabc", "base"));
        assert_ne!(acc, aave_account_id("aave-v3", "0xabc", "arbitrum"));
        assert_ne!(acc, a);
    }
}
