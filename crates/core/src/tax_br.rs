//! Brazilian income tax report: "Bens e Direitos" on December 31 and a
//! month-by-month summary of disposals.
//!
//! Differences from the portfolio engine (`cost`):
//! - the average cost is per **type of asset** across wallets of the same tax regime, not per
//!   wallet; transfers between wallets move cost and never realize a gain;
//! - every value is in BRL **on the date** of the transaction (PTAX for foreign currencies).
//!
//! The rules here are an estimate to check with an accountant. Points the sources disagree on
//! are inputs, not constants: how self-custody is treated and the group 08 codes.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::currency::{is_fiat, stablecoin_peg};
use crate::defi::{Classification, DefiAccount, DefiEvent, DefiEventType};
use crate::model::{
    Asset, AssetKind, FundingSource, Id, PriceSource, TaxRegime, Transaction, TxType, Wallet,
};

/// Monthly sales up to this amount are exempt on the national regime (Law 9,250, art. 22,
/// as applied to crypto by the Receita Federal).
pub const MONTHLY_EXEMPTION_BRL: i64 = 35_000;
/// Holdings with an acquisition cost from this amount per type of asset must be declared.
pub const MANDATORY_HOLDING_BRL: i64 = 5_000;
/// Date of the survey of rules the report follows (shown in the report).
pub const RULES_DATE: &str = "2026-12-19";
/// Individuals report their operations through a foreign exchange, a decentralized platform or
/// without an intermediary when a month adds up to more than this (IN RFB 2,291/2025, art. 5º,
/// § 3º).
pub const DECRIPTO_MONTHLY_BRL: i64 = 35_000;

/// First day the monthly DeCripto applies to individuals (IN RFB 2,291/2025, art. 19, II).
pub fn decripto_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 7, 1).expect("valid date")
}

/// Last business day (Monday to Friday) of the month after `year`/`month`: the DeCripto
/// deadline (art. 12, I). National holidays are not taken into account.
pub fn decripto_deadline(year: i32, month: u32) -> NaiveDate {
    let (y, m) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    let mut d = NaiveDate::from_ymd_opt(ny, nm, 1).expect("valid date") - Duration::days(1);
    while matches!(d.weekday(), chrono::Weekday::Sat | chrono::Weekday::Sun) {
        d -= Duration::days(1);
    }
    d
}
/// How many days back a missing exchange rate may be taken from (weekends and holidays).
pub const RATE_LOOKBACK_DAYS: i64 = 10;

/// How a disposal is taxed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaxTreatment {
    /// Monthly capital gain, exempt up to R$ 35 thousand of sales in the month.
    National,
    /// Law 14,754: yearly gain at 15%, no exemption.
    Foreign,
}

/// Why a value is converted. Both use the PTAX closing **selling** rate of the day, as IN RFB
/// 2,291/2025 (art. 11) requires for crypto values; kept apart in case the tax rules diverge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateSide {
    Acquisition,
    Disposal,
}

/// BRL per unit of a currency on a day. Implementations fall back to earlier days.
pub trait BrlRates {
    fn brl(&self, currency: &str, day: NaiveDate, side: RateSide) -> Option<Decimal>;
}

/// Exchange rates loaded beforehand: PTAX per fiat currency and USD prices of coins used as a
/// price currency (e.g. an altcoin bought in BTC).
#[derive(Debug, Clone, Default)]
pub struct RateTable {
    /// currency → day → (buying, selling) in BRL.
    ptax: HashMap<String, BTreeMap<NaiveDate, (Decimal, Decimal)>>,
    /// symbol → day → USD.
    coin_usd: HashMap<String, BTreeMap<NaiveDate, Decimal>>,
}

impl RateTable {
    pub fn add_ptax(&mut self, currency: &str, day: NaiveDate, buy: Decimal, sell: Decimal) {
        self.ptax
            .entry(currency.to_uppercase())
            .or_default()
            .insert(day, (buy, sell));
    }

    pub fn add_coin_usd(&mut self, symbol: &str, day: NaiveDate, usd: Decimal) {
        self.coin_usd
            .entry(symbol.to_uppercase())
            .or_default()
            .insert(day, usd);
    }

    fn ptax_at(&self, currency: &str, day: NaiveDate, side: RateSide) -> Option<Decimal> {
        let series = self.ptax.get(currency)?;
        let (d, (buy, sell)) = series.range(..=day).next_back()?;
        if (day - *d).num_days() > RATE_LOOKBACK_DAYS {
            return None;
        }
        let _ = (side, buy);
        Some(*sell)
    }
}

impl BrlRates for RateTable {
    fn brl(&self, currency: &str, day: NaiveDate, side: RateSide) -> Option<Decimal> {
        let c = currency.to_uppercase();
        if c == "BRL" {
            return Some(Decimal::ONE);
        }
        if let Some(peg) = stablecoin_peg(&c) {
            return if peg == "BRL" {
                Some(Decimal::ONE)
            } else {
                self.ptax_at(peg, day, side)
            };
        }
        if is_fiat(&c) {
            return self.ptax_at(&c, day, side);
        }
        let series = self.coin_usd.get(&c)?;
        let (d, usd) = series.range(..=day).next_back()?;
        if (day - *d).num_days() > RATE_LOOKBACK_DAYS {
            return None;
        }
        Some(*usd * self.ptax_at("USD", day, side)?)
    }
}

/// Day of a transaction in Brasília time (UTC−3, no daylight saving since 2019).
pub fn brazil_day(date: DateTime<Utc>) -> NaiveDate {
    (date - Duration::hours(3)).date_naive()
}

/// Currencies (other than BRL) that the report needs rates for, with the days they are needed.
pub fn needed_rates(input: &TaxInput) -> BTreeMap<String, BTreeSet<NaiveDate>> {
    let defi = defi_ledger(input);
    let ignored: HashSet<&str> = input
        .wallets
        .iter()
        .filter(|w| w.tax_regime == TaxRegime::Ignored)
        .map(|w| w.id.as_str())
        .collect();
    let crypto: HashSet<&str> = input
        .assets
        .iter()
        .chain(defi.assets.iter())
        .filter(|a| a.kind != AssetKind::Fiat && !ignored.contains(a.wallet_id.as_str()))
        .map(|a| a.id.as_str())
        .collect();
    let year = input.year;
    let end = year_end(year);
    let mut out: BTreeMap<String, BTreeSet<NaiveDate>> = BTreeMap::new();
    // Debts are valued on December 31 of the year and of the year before.
    for (_, symbol) in defi.debt_moves.keys() {
        if stablecoin_peg(symbol) != Some("BRL") {
            let e = out.entry(symbol.clone()).or_default();
            e.insert(year_end(year - 1));
            e.insert(end);
        }
    }
    for (date, _) in &defi.loan_ops {
        let day = brazil_day(*date);
        if day <= end {
            out.entry("USD".into()).or_default().insert(day);
        }
    }
    for t in input.transactions.iter().chain(defi.transactions.iter()) {
        if !crypto.contains(t.asset_id.as_str()) {
            continue;
        }
        let day = brazil_day(t.date);
        if day > end {
            continue;
        }
        let mut need = |c: &str| {
            let c = c.to_uppercase();
            if c != "BRL" && stablecoin_peg(&c) != Some("BRL") {
                out.entry(c).or_default().insert(day);
            }
        };
        if t.unit_price.is_some() {
            need(&t.price_currency);
        }
        if !t.fee.is_zero() {
            need(t.fee_currency.as_deref().unwrap_or(&t.price_currency));
        }
    }
    out
}

fn year_end(year: i32) -> NaiveDate {
    NaiveDate::from_ymd_opt(year, 12, 31).expect("valid year")
}

/// Group 08 code of the IRPF program. The sources disagree on the numbering: check against the
/// program of the year before declaring.
pub fn group_code(asset: &Asset) -> &'static str {
    let btc =
        asset.coin_id.as_deref() == Some("bitcoin") || asset.symbol.eq_ignore_ascii_case("BTC");
    if btc {
        "01"
    } else if stablecoin_peg(&asset.symbol).is_some() {
        "03"
    } else {
        "02"
    }
}

/// Identity of a type of asset across wallets.
fn asset_key(a: &Asset) -> String {
    match (&a.kind, &a.coin_id) {
        (AssetKind::Crypto, Some(id)) if !id.is_empty() => id.clone(),
        _ => format!("symbol:{}", a.symbol.to_uppercase()),
    }
}

/// Brazilian number format: `1.234,56`, with `dp` decimal places (trailing zeros of
/// quantities trimmed).
pub fn fmt_br(v: Decimal, dp: u32, trim: bool) -> String {
    let r = v.round_dp(dp);
    let s = if trim {
        r.normalize().to_string()
    } else {
        format!("{:.*}", dp as usize, r)
    };
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest.to_string()),
        None => (false, s),
    };
    let (int, frac) = match s.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (s, None),
    };
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push('.');
        }
        grouped.push(c);
    }
    let mut out = if neg { format!("-{grouped}") } else { grouped };
    if let Some(f) = frac {
        out.push(',');
        out.push_str(&f);
    }
    out
}

fn describe(a: &Asset, regime: TaxRegime, wallets: &[String], q: Decimal, cost: Decimal) -> String {
    let mut s = format!(
        "{} {} ({})",
        fmt_br(q, 8, true),
        a.symbol.to_uppercase(),
        a.name
    );
    if !wallets.is_empty() {
        s.push_str(&format!(" em {}", wallets.join(", ")));
    }
    s.push_str(match regime {
        TaxRegime::ExchangeBr => ", custodiados em exchange no Brasil",
        TaxRegime::ExchangeForeign => ", custodiados em exchange no exterior",
        TaxRegime::SelfCustody => ", em autocustódia",
        TaxRegime::Unset | TaxRegime::Ignored => "",
    });
    s.push('.');
    if !q.is_zero() {
        s.push_str(&format!(
            " Custo de aquisição R$ {} (custo médio R$ {} por unidade).",
            fmt_br(cost, 2, false),
            fmt_br(cost / q, 2, false)
        ));
    }
    s
}

/// One line of "Bens e Direitos": a type of asset held under one tax regime.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxHolding {
    pub asset_key: String,
    pub symbol: String,
    pub name: String,
    pub regime: TaxRegime,
    pub group_code: String,
    /// Wallets holding it on December 31 (names), or the last ones that held it.
    pub wallets: Vec<String>,
    #[ts(type = "string")]
    pub quantity_prev: Decimal,
    /// Acquisition cost in BRL on December 31 of the year before.
    #[ts(type = "string")]
    pub cost_prev: Decimal,
    #[ts(type = "string")]
    pub quantity: Decimal,
    /// Acquisition cost in BRL on December 31 of the year.
    #[ts(type = "string")]
    pub cost: Decimal,
    /// The type of asset costs R$ 5,000 or more (all regimes together).
    pub mandatory: bool,
    /// "Discriminação" ready to paste into the IRPF program (Portuguese).
    pub description: String,
}

/// A sale (or the sell leg of a swap) in the year.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxDisposal {
    pub tx_id: Id,
    pub asset_id: Id,
    pub symbol: String,
    pub wallet: String,
    pub regime: TaxRegime,
    pub treatment: TaxTreatment,
    pub date: NaiveDate,
    #[ts(type = "string")]
    pub quantity: Decimal,
    /// Gross sale value in BRL (what counts for the monthly limit).
    #[ts(type = "string")]
    pub sale_value: Decimal,
    /// Sale value minus fees.
    #[ts(type = "string")]
    pub proceeds: Decimal,
    /// Average acquisition cost of what was sold, in BRL.
    #[ts(type = "string")]
    pub cost: Decimal,
    #[ts(type = "string")]
    pub gain: Decimal,
    pub swap: bool,
    /// Collateral sold by an Aave liquidation (a forced sale).
    pub liquidation: bool,
}

/// Debt on December 31 ("Dívidas e Ônus"): what is owed on an Aave account.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxDebt {
    pub account: String,
    pub symbol: String,
    #[ts(type = "string")]
    pub quantity_prev: Decimal,
    /// In BRL at the PTAX (or price) of December 31 of the year before.
    #[ts(type = "string | null")]
    pub value_prev: Option<Decimal>,
    #[ts(type = "string")]
    pub quantity: Decimal,
    #[ts(type = "string | null")]
    pub value: Option<Decimal>,
}

/// Interest received on Aave (lending): income, not a purchase. Its value becomes the cost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxIncome {
    pub date: NaiveDate,
    pub account: String,
    pub symbol: String,
    #[ts(type = "string")]
    pub quantity: Decimal,
    #[ts(type = "string")]
    pub value: Decimal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxMonth {
    pub month: u32,
    #[ts(type = "string")]
    pub national_sales: Decimal,
    #[ts(type = "string")]
    pub national_gain: Decimal,
    /// National sales above R$ 35 thousand: the month's gain is taxable.
    pub over_exemption: bool,
    #[ts(type = "string")]
    pub foreign_sales: Decimal,
    #[ts(type = "string")]
    pub foreign_gain: Decimal,
    /// Value of the month's operations through a foreign exchange, a decentralized platform
    /// (Aave) or self-custody: what counts for the DeCripto limit.
    #[ts(type = "string")]
    pub decripto_value: Decimal,
    /// More than R$ 35 thousand from July 2026 on: the DeCripto is due.
    pub decripto_required: bool,
    pub decripto_deadline: Option<NaiveDate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaxIssueKind {
    /// A wallet with coins has no tax regime.
    UnsetRegime,
    /// A buy or sell without price: its cost or sale value counts as zero.
    MissingPrice,
    /// A buy priced by the market quote instead of the price paid.
    EstimatedPrice,
    /// More was sold or sent than was held.
    Oversold,
    /// No exchange rate for a currency on a day.
    MissingRate,
    /// A coin arrived from outside without a cost (transfer in with no price).
    MissingCost,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxIssue {
    pub kind: TaxIssueKind,
    pub wallet_id: Option<Id>,
    pub wallet: Option<String>,
    pub asset_id: Option<Id>,
    pub symbol: Option<String>,
    pub tx_id: Option<Id>,
    pub date: Option<NaiveDate>,
    pub currency: Option<String>,
}

impl TaxIssue {
    fn new(kind: TaxIssueKind) -> Self {
        TaxIssue {
            kind,
            wallet_id: None,
            wallet: None,
            asset_id: None,
            symbol: None,
            tx_id: None,
            date: None,
            currency: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TaxReportBr {
    pub year: i32,
    pub self_custody_foreign: bool,
    pub holdings: Vec<TaxHolding>,
    /// Always 12 entries, January first.
    pub months: Vec<TaxMonth>,
    pub disposals: Vec<TaxDisposal>,
    /// Net gain of the year under Law 14,754 (losses offset gains).
    #[ts(type = "string")]
    pub foreign_year_gain: Decimal,
    pub debts: Vec<TaxDebt>,
    pub income: Vec<TaxIncome>,
    #[ts(type = "string")]
    pub income_total: Decimal,
    pub issues: Vec<TaxIssue>,
    /// Years with transactions, newest first (for the year picker).
    pub years: Vec<i32>,
    pub rules_date: String,
}

pub struct TaxInput<'a> {
    pub year: i32,
    pub wallets: &'a [Wallet],
    pub assets: &'a [Asset],
    pub transactions: &'a [Transaction],
    /// Self-custody follows the foreign rule (otherwise the national one).
    pub self_custody_foreign: bool,
    pub defi_accounts: &'a [DefiAccount],
    pub defi_events: &'a [DefiEvent],
    /// Coin id of each Aave asset symbol (as the wallets use it), so collateral and wallet coins
    /// share the same average cost.
    pub coin_ids: &'a HashMap<String, String>,
}

/// An Aave account seen as a place of custody: supplies, withdrawals, liquidations and interest
/// become ledger entries of a virtual wallet (self-custody). Taking a loan or posting collateral
/// is not a sale (IN RFB 2,291/2025); a liquidation is.
struct DefiLedger {
    wallets: Vec<Wallet>,
    assets: Vec<Asset>,
    transactions: Vec<Transaction>,
    /// Ledger transaction id → transfer id linking it to its Aave leg.
    links: HashMap<Id, Id>,
    liquidations: HashSet<Id>,
    income: HashSet<Id>,
    /// (account label, symbol) → [(date, signed amount)]
    debt_moves: BTreeMap<(String, String), DebtMoves>,
    /// Loans taken and paid back: operations for the DeCripto, in USD at the date.
    loan_ops: Vec<(DateTime<Utc>, Decimal)>,
}

/// Signed changes of a debt over time.
type DebtMoves = Vec<(DateTime<Utc>, Decimal)>;

const DEFI_PREFIX: &str = "aave:";

fn is_defi_wallet(id: &str) -> bool {
    id.starts_with(DEFI_PREFIX)
}

fn defi_ledger(input: &TaxInput) -> DefiLedger {
    let mut l = DefiLedger {
        wallets: vec![],
        assets: vec![],
        transactions: vec![],
        links: HashMap::new(),
        liquidations: HashSet::new(),
        income: HashSet::new(),
        debt_moves: BTreeMap::new(),
        loan_ops: vec![],
    };
    let ledger_ids: HashSet<&str> = input.transactions.iter().map(|t| t.id.as_str()).collect();
    let accounts: HashMap<&str, &DefiAccount> = input
        .defi_accounts
        .iter()
        .map(|a| (a.id.as_str(), a))
        .collect();
    let mut asset_ids: HashSet<Id> = HashSet::new();
    for acc in input.defi_accounts {
        let mut w = Wallet::new(format!("Aave V3 · {}", acc.label), "#B6509E");
        w.id = format!("{DEFI_PREFIX}{}", acc.id);
        w.tax_regime = TaxRegime::SelfCustody;
        l.wallets.push(w);
    }
    let mut events: Vec<&DefiEvent> = input.defi_events.iter().filter(|e| !e.ignored).collect();
    events.sort_by_key(|e| e.date);
    for e in events {
        let Some(acc) = accounts.get(e.account_id.as_str()) else {
            continue;
        };
        let wallet_id = format!("{DEFI_PREFIX}{}", acc.id);
        let symbol = e.asset.trim().to_uppercase();
        let price_usd = e.price_usd_at_date();
        let mut asset_for = |sym: &str| -> Id {
            let id = format!("{wallet_id}:{sym}");
            if asset_ids.insert(id.clone()) {
                l.assets.push(Asset {
                    id: id.clone(),
                    wallet_id: wallet_id.clone(),
                    kind: AssetKind::Crypto,
                    coin_id: input.coin_ids.get(sym).cloned(),
                    symbol: sym.to_string(),
                    name: sym.to_string(),
                    image: None,
                    manual_price: None,
                    manual_price_currency: None,
                });
            }
            id
        };
        let tx = |id: String, asset_id: Id, kind: TxType, q: Decimal, price: Option<Decimal>| {
            Transaction {
                id,
                asset_id,
                tx_type: kind,
                quantity: q,
                unit_price: price,
                price_source: PriceSource::User,
                price_currency: "USD".into(),
                fee: Decimal::ZERO,
                fee_currency: None,
                funding_source: FundingSource::Own,
                borrow_round_id: None,
                transfer_id: None,
                swap_id: None,
                origin: None,
                defi_event_id: Some(e.id.clone()),
                date: e.date,
                note: None,
            }
        };
        let link = format!("{DEFI_PREFIX}{}", e.id);
        match e.event_type {
            DefiEventType::Supply => {
                let a = asset_for(&symbol);
                let out = format!("{}-out", e.id);
                if e.classification == Classification::OwnCapital
                    && ledger_ids.contains(out.as_str())
                {
                    // Collateral from a wallet of the user: the cost moves with it.
                    l.links.insert(out, link.clone());
                    let mut t = tx(format!("{link}:in"), a, TxType::TransferIn, e.amount, None);
                    t.transfer_id = Some(link);
                    l.transactions.push(t);
                } else if e.classification == Classification::OwnCapital {
                    // Came from outside the tracked wallets: cost estimated by the market.
                    let mut t = tx(
                        format!("{link}:in"),
                        a,
                        TxType::TransferIn,
                        e.amount,
                        price_usd,
                    );
                    t.price_source = PriceSource::MarketEstimate;
                    l.transactions.push(t);
                } else {
                    // Bought with borrowed money (leverage): acquired at the value of the day.
                    l.transactions.push(tx(
                        format!("{link}:buy"),
                        a,
                        TxType::Buy,
                        e.amount,
                        price_usd,
                    ));
                }
            }
            DefiEventType::Withdraw => {
                let a = asset_for(&symbol);
                let legs: Vec<String> = ["0", "1"]
                    .iter()
                    .map(|i| format!("{}-{i}", e.id))
                    .filter(|id| ledger_ids.contains(id.as_str()))
                    .collect();
                let mut t = tx(
                    format!("{link}:out"),
                    a,
                    TxType::TransferOut,
                    e.amount,
                    price_usd,
                );
                if !legs.is_empty() {
                    for id in legs {
                        l.links.insert(id, link.clone());
                    }
                    t.transfer_id = Some(link);
                }
                l.transactions.push(t);
            }
            DefiEventType::Liquidation => {
                let a = asset_for(&symbol);
                // What the user got for the collateral is the debt the liquidator paid off.
                let debt_symbol = e.debt_asset.as_deref().map(|s| s.trim().to_uppercase());
                let proceeds_usd = match (&debt_symbol, e.debt_amount) {
                    (Some(s), Some(q)) if stablecoin_peg(s) == Some("USD") => Some(q),
                    _ => e.value_usd_at_date,
                };
                let price = proceeds_usd
                    .filter(|_| !e.amount.is_zero())
                    .map(|v| v / e.amount);
                let id = format!("{link}:liq");
                l.liquidations.insert(id.clone());
                l.transactions
                    .push(tx(id, a, TxType::Sell, e.amount, price));
                if let (Some(s), Some(q)) = (debt_symbol, e.debt_amount) {
                    l.debt_moves
                        .entry((acc.label.clone(), s))
                        .or_default()
                        .push((e.date, -q));
                }
            }
            DefiEventType::Borrow | DefiEventType::Repay => {
                let usd = e
                    .value_usd_at_date
                    .or_else(|| (stablecoin_peg(&symbol) == Some("USD")).then_some(e.amount.abs()));
                if let Some(v) = usd {
                    l.loan_ops.push((e.date, v));
                }
                let sign = if e.event_type == DefiEventType::Borrow {
                    Decimal::ONE
                } else {
                    -Decimal::ONE
                };
                l.debt_moves
                    .entry((acc.label.clone(), symbol))
                    .or_default()
                    .push((e.date, sign * e.amount.abs()));
            }
            DefiEventType::Adjustment if e.is_debt => {
                l.debt_moves
                    .entry((acc.label.clone(), symbol))
                    .or_default()
                    .push((e.date, e.amount));
            }
            DefiEventType::Adjustment => {
                let a = asset_for(&symbol);
                if e.amount > Decimal::ZERO {
                    // Interest earned on the supply: income at the value of the day.
                    let id = format!("{link}:income");
                    l.income.insert(id.clone());
                    l.transactions
                        .push(tx(id, a, TxType::Buy, e.amount, price_usd));
                } else {
                    l.transactions.push(tx(
                        format!("{link}:adj"),
                        a,
                        TxType::Adjustment,
                        e.amount,
                        None,
                    ));
                }
            }
        }
    }
    l
}

pub fn treatment(regime: TaxRegime, self_custody_foreign: bool) -> TaxTreatment {
    match regime {
        TaxRegime::ExchangeForeign => TaxTreatment::Foreign,
        TaxRegime::SelfCustody if self_custody_foreign => TaxTreatment::Foreign,
        _ => TaxTreatment::National,
    }
}

type PoolKey = (String, TaxRegime);

#[derive(Default, Clone)]
struct Pool {
    quantity: Decimal,
    cost: Decimal,
    /// Quantity per wallet id, to list where the coins are.
    by_wallet: BTreeMap<Id, Decimal>,
}

impl Pool {
    fn avg(&self) -> Decimal {
        if self.quantity.is_zero() {
            Decimal::ZERO
        } else {
            self.cost / self.quantity
        }
    }

    fn add(&mut self, wallet: &str, q: Decimal, cost: Decimal) {
        self.quantity += q;
        self.cost += cost;
        *self.by_wallet.entry(wallet.to_string()).or_default() += q;
    }

    /// Removes `q` at the average cost; returns (removed quantity, cost removed, oversold).
    fn remove(&mut self, wallet: &str, q: Decimal) -> (Decimal, Decimal, bool) {
        let oversold = q > self.quantity;
        let q = q.min(self.quantity).max(Decimal::ZERO);
        let cost = q * self.avg();
        self.quantity -= q;
        self.cost = if self.quantity.is_zero() {
            Decimal::ZERO
        } else {
            self.cost - cost
        };
        let w = self.by_wallet.entry(wallet.to_string()).or_default();
        *w = (*w - q).max(Decimal::ZERO);
        (q, cost, oversold)
    }
}

struct Ctx<'a> {
    rates: &'a dyn BrlRates,
    issues: Vec<TaxIssue>,
    missing_rates: HashSet<(String, NaiveDate)>,
}

impl Ctx<'_> {
    fn convert(
        &mut self,
        amount: Decimal,
        currency: &str,
        day: NaiveDate,
        side: RateSide,
    ) -> Decimal {
        if amount.is_zero() {
            return Decimal::ZERO;
        }
        match self.rates.brl(currency, day, side) {
            Some(r) => amount * r,
            None => {
                let c = currency.to_uppercase();
                if self.missing_rates.insert((c.clone(), day)) {
                    let mut i = TaxIssue::new(TaxIssueKind::MissingRate);
                    i.currency = Some(c);
                    i.date = Some(day);
                    self.issues.push(i);
                }
                Decimal::ZERO
            }
        }
    }
}

/// When more leaves an Aave account than it holds, the difference is interest: it enters as
/// income at the value of the day (its cost) before the withdrawal.
fn interest(
    ctx: &mut Ctx,
    pool: &mut Pool,
    asset: &Asset,
    wallet: &Wallet,
    t: &Transaction,
    q: Decimal,
    day: NaiveDate,
) -> Option<TaxIncome> {
    let extra = q - pool.quantity;
    if extra <= Decimal::ZERO {
        return None;
    }
    let value = t
        .unit_price
        .map(|p| extra * ctx.convert(p, &t.price_currency, day, RateSide::Acquisition))
        .unwrap_or_default();
    pool.add(&wallet.id, extra, value);
    Some(TaxIncome {
        date: day,
        account: wallet.name.clone(),
        symbol: asset.symbol.clone(),
        quantity: extra,
        value,
    })
}

/// Builds the report for `input.year`.
pub fn report(input: &TaxInput, rates: &dyn BrlRates) -> TaxReportBr {
    let defi = defi_ledger(input);
    let all_wallets: Vec<Wallet> = input
        .wallets
        .iter()
        .cloned()
        .chain(defi.wallets.iter().cloned())
        .collect();
    let all_assets: Vec<Asset> = input
        .assets
        .iter()
        .cloned()
        .chain(defi.assets.iter().cloned())
        .collect();
    let all_txs: Vec<Transaction> = input
        .transactions
        .iter()
        .map(|t| match defi.links.get(&t.id) {
            Some(link) => Transaction {
                transfer_id: Some(link.clone()),
                ..t.clone()
            },
            None => t.clone(),
        })
        .chain(defi.transactions.iter().cloned())
        .collect();
    // Ignored wallets are left out entirely: a transfer from one of them is an acquisition in the
    // destination, a transfer to one of them a plain outflow.
    let wallets: HashMap<&str, &Wallet> = all_wallets
        .iter()
        .filter(|w| w.tax_regime != TaxRegime::Ignored)
        .map(|w| (w.id.as_str(), w))
        .collect();
    let assets: HashMap<&str, &Asset> = all_assets
        .iter()
        .filter(|a| a.kind != AssetKind::Fiat && wallets.contains_key(a.wallet_id.as_str()))
        .map(|a| (a.id.as_str(), a))
        .collect();
    let prev_end = year_end(input.year - 1);
    let end = year_end(input.year);

    let mut txs: Vec<&Transaction> = all_txs
        .iter()
        .filter(|t| assets.contains_key(t.asset_id.as_str()))
        .collect();
    txs.sort_by_key(|t| t.date);

    let mut years: Vec<i32> = txs.iter().map(|t| brazil_day(t.date).year()).collect();
    years.sort_unstable();
    years.dedup();
    years.reverse();

    // Both legs of each transfer, to move cost from one pool to the other in one step.
    let mut legs: HashMap<&str, Vec<&Transaction>> = HashMap::new();
    for t in &txs {
        if let Some(id) = t.transfer_id.as_deref() {
            legs.entry(id).or_default().push(t);
        }
    }

    let mut ctx = Ctx {
        rates,
        issues: vec![],
        missing_rates: HashSet::new(),
    };
    let mut pools: BTreeMap<PoolKey, Pool> = BTreeMap::new();
    let mut prev: Option<BTreeMap<PoolKey, Pool>> = None;
    let mut done: HashSet<&str> = HashSet::new();
    let mut disposals = vec![];
    let mut income: Vec<TaxIncome> = vec![];
    let mut touched_wallets: HashSet<&str> = HashSet::new();

    let pool_of = |a: &Asset| -> PoolKey {
        let regime = wallets[a.wallet_id.as_str()].tax_regime;
        (asset_key(a), regime)
    };

    for t in &txs {
        let day = brazil_day(t.date);
        if day > end {
            break;
        }
        if prev.is_none() && day > prev_end {
            prev = Some(pools.clone());
        }
        if done.contains(t.id.as_str()) {
            continue;
        }
        let asset = assets[t.asset_id.as_str()];
        let wallet = wallets[asset.wallet_id.as_str()];
        touched_wallets.insert(wallet.id.as_str());
        let key = pool_of(asset);
        let issue = |kind: TaxIssueKind| {
            let mut i = TaxIssue::new(kind);
            i.wallet_id = Some(wallet.id.clone());
            i.wallet = Some(wallet.name.clone());
            i.asset_id = Some(asset.id.clone());
            i.symbol = Some(asset.symbol.clone());
            i.tx_id = Some(t.id.clone());
            i.date = Some(day);
            i
        };

        let fee_in_asset = t.fee_in_asset(&asset.symbol);
        let fee_qty = if fee_in_asset { t.fee } else { Decimal::ZERO };
        let fee_currency = t
            .fee_currency
            .clone()
            .unwrap_or_else(|| t.price_currency.clone());

        // Transfer between two wallets of the user: cost moves, nothing is realized.
        if let Some(pair) = t.transfer_id.as_deref().and_then(|id| legs.get(id)) {
            let outs: Vec<&Transaction> = pair
                .iter()
                .copied()
                .filter(|x| x.tx_type == TxType::TransferOut)
                .collect();
            let ins: Vec<&Transaction> = pair
                .iter()
                .copied()
                .filter(|x| x.tx_type == TxType::TransferIn)
                .collect();
            if !outs.is_empty() && !ins.is_empty() {
                let mut moved_cost = Decimal::ZERO;
                let mut extra = Decimal::ZERO;
                for leg in outs.iter().chain(ins.iter()) {
                    done.insert(leg.id.as_str());
                    let leg_asset = assets[leg.asset_id.as_str()];
                    touched_wallets.insert(leg_asset.wallet_id.as_str());
                    // A fee paid in another currency becomes part of the cost.
                    if !leg.fee.is_zero() && !leg.fee_in_asset(&leg_asset.symbol) {
                        let fc = leg.fee_currency.as_deref().unwrap_or(&leg.price_currency);
                        extra += ctx.convert(leg.fee, fc, day, RateSide::Acquisition);
                    }
                }
                for out in &outs {
                    let src = assets[out.asset_id.as_str()];
                    let out_fee_qty = if out.fee_in_asset(&src.symbol) {
                        out.fee
                    } else {
                        Decimal::ZERO
                    };
                    let q = out.quantity.abs() + out_fee_qty;
                    let pool = pools.entry(pool_of(src)).or_default();
                    // Leaving Aave with more than was supplied: the difference is interest.
                    if is_defi_wallet(&src.wallet_id) {
                        if let Some(inc) = interest(
                            &mut ctx,
                            pool,
                            src,
                            wallets[src.wallet_id.as_str()],
                            out,
                            q,
                            day,
                        ) {
                            income.push(inc);
                        }
                    }
                    let (_, cost, oversold) = pool.remove(&src.wallet_id, q);
                    moved_cost += cost;
                    if oversold {
                        let mut i = issue(TaxIssueKind::Oversold);
                        i.tx_id = Some(out.id.clone());
                        ctx.issues.push(i);
                    }
                }
                let received: Decimal = ins.iter().map(|x| x.quantity).sum();
                for inn in &ins {
                    let dst = assets[inn.asset_id.as_str()];
                    let in_fee_qty = if inn.fee_in_asset(&dst.symbol) {
                        inn.fee
                    } else {
                        Decimal::ZERO
                    };
                    let share = if received.is_zero() {
                        Decimal::ZERO
                    } else {
                        inn.quantity / received
                    };
                    pools.entry(pool_of(dst)).or_default().add(
                        &dst.wallet_id,
                        inn.quantity - in_fee_qty,
                        (moved_cost + extra) * share,
                    );
                }
                continue;
            }
        }

        let inbound = matches!(t.tx_type, TxType::Buy | TxType::TransferIn)
            || (t.tx_type == TxType::Adjustment && t.quantity > Decimal::ZERO);
        let side = if inbound {
            RateSide::Acquisition
        } else {
            RateSide::Disposal
        };
        let price_brl = t
            .unit_price
            .map(|p| ctx.convert(p, &t.price_currency, day, side));
        let fee_brl = if fee_in_asset {
            Decimal::ZERO
        } else {
            ctx.convert(t.fee, &fee_currency, day, side)
        };
        let pool = pools.entry(key.clone()).or_default();

        if inbound && defi.income.contains(&t.id) {
            let value = t.quantity * price_brl.unwrap_or_default();
            if price_brl.is_none() {
                ctx.issues.push(issue(TaxIssueKind::MissingPrice));
            }
            pool.add(&wallet.id, t.quantity, value);
            if day > prev_end {
                income.push(TaxIncome {
                    date: day,
                    account: wallet.name.clone(),
                    symbol: asset.symbol.clone(),
                    quantity: t.quantity,
                    value,
                });
            }
        } else if inbound {
            let unit = match price_brl {
                Some(p) => p,
                None if t.tx_type == TxType::Adjustment => pool.avg(),
                None => {
                    ctx.issues.push(issue(if t.tx_type == TxType::Buy {
                        TaxIssueKind::MissingPrice
                    } else {
                        TaxIssueKind::MissingCost
                    }));
                    Decimal::ZERO
                }
            };
            if t.price_source == PriceSource::MarketEstimate {
                ctx.issues.push(issue(TaxIssueKind::EstimatedPrice));
            }
            pool.add(
                &wallet.id,
                t.quantity - fee_qty,
                t.quantity * unit + fee_brl,
            );
        } else if t.tx_type == TxType::Sell {
            let (sold, cost, oversold) = pool.remove(&wallet.id, t.quantity.abs());
            let (_, _, fee_over) = pool.remove(&wallet.id, fee_qty);
            if oversold || fee_over {
                ctx.issues.push(issue(TaxIssueKind::Oversold));
            }
            if day <= prev_end {
                continue;
            }
            let Some(p) = price_brl else {
                ctx.issues.push(issue(TaxIssueKind::MissingPrice));
                continue;
            };
            let sale_value = sold * p;
            let proceeds = sale_value - fee_brl;
            disposals.push(TaxDisposal {
                tx_id: t.id.clone(),
                asset_id: asset.id.clone(),
                symbol: asset.symbol.clone(),
                wallet: wallet.name.clone(),
                regime: wallet.tax_regime,
                treatment: treatment(wallet.tax_regime, input.self_custody_foreign),
                date: day,
                quantity: sold,
                sale_value,
                proceeds,
                cost,
                gain: proceeds - cost,
                swap: t.swap_id.is_some(),
                liquidation: defi.liquidations.contains(&t.id),
            });
        } else {
            // Sent outside, negative adjustment: leaves at cost, realizes nothing.
            let q = t.quantity.abs() + fee_qty;
            if is_defi_wallet(&wallet.id) && t.tx_type == TxType::TransferOut {
                if let Some(inc) = interest(&mut ctx, pool, asset, wallet, t, q, day) {
                    if day > prev_end {
                        income.push(inc);
                    }
                }
            }
            let (_, _, oversold) = pool.remove(&wallet.id, q);
            if oversold {
                ctx.issues.push(issue(TaxIssueKind::Oversold));
            }
        }
    }
    let prev = prev.unwrap_or_else(|| pools.clone());

    // Months.
    let mut months: Vec<TaxMonth> = (1..=12)
        .map(|m| TaxMonth {
            month: m,
            national_sales: Decimal::ZERO,
            national_gain: Decimal::ZERO,
            over_exemption: false,
            foreign_sales: Decimal::ZERO,
            foreign_gain: Decimal::ZERO,
            decripto_value: Decimal::ZERO,
            decripto_required: false,
            decripto_deadline: None,
        })
        .collect();
    // DeCripto: operations in wallets outside Brazilian exchanges. A transfer between two such
    // wallets counts once (its outgoing leg).
    let reportable = |wallet_id: &str| {
        matches!(
            wallets.get(wallet_id).map(|w| w.tax_regime),
            Some(TaxRegime::ExchangeForeign | TaxRegime::SelfCustody)
        )
    };
    let start = decripto_start().max(year_end(input.year - 1) + Duration::days(1));
    for t in &txs {
        let day = brazil_day(t.date);
        if day < start || day > end {
            continue;
        }
        let wallet_id = assets[t.asset_id.as_str()].wallet_id.as_str();
        if !reportable(wallet_id) {
            continue;
        }
        if t.tx_type == TxType::TransferIn {
            let other_side_counts = t
                .transfer_id
                .as_deref()
                .and_then(|id| legs.get(id))
                .is_some_and(|pair| {
                    pair.iter().any(|x| {
                        x.tx_type == TxType::TransferOut
                            && reportable(assets[x.asset_id.as_str()].wallet_id.as_str())
                    })
                });
            if other_side_counts {
                continue;
            }
        }
        if let Some(p) = t.unit_price {
            let v = t.quantity.abs() * ctx.convert(p, &t.price_currency, day, RateSide::Disposal);
            months[day.month0() as usize].decripto_value += v;
        }
    }
    for (date, usd) in &defi.loan_ops {
        let day = brazil_day(*date);
        if day >= start && day <= end {
            let v = ctx.convert(*usd, "USD", day, RateSide::Disposal);
            months[day.month0() as usize].decripto_value += v;
        }
    }
    for m in &mut months {
        if m.decripto_value > Decimal::from(DECRIPTO_MONTHLY_BRL) {
            m.decripto_required = true;
            m.decripto_deadline = Some(decripto_deadline(input.year, m.month));
        }
    }
    let mut foreign_year_gain = Decimal::ZERO;
    for d in &disposals {
        let m = &mut months[d.date.month0() as usize];
        match d.treatment {
            TaxTreatment::National => {
                m.national_sales += d.sale_value;
                m.national_gain += d.gain;
            }
            TaxTreatment::Foreign => {
                m.foreign_sales += d.sale_value;
                m.foreign_gain += d.gain;
                foreign_year_gain += d.gain;
            }
        }
    }
    for m in &mut months {
        m.over_exemption = m.national_sales > Decimal::from(MONTHLY_EXEMPTION_BRL);
    }

    // Debts on Aave at the end of each year.
    let mut debts = vec![];
    for ((account, symbol), moves) in &defi.debt_moves {
        let at = |limit: NaiveDate| -> Decimal {
            moves
                .iter()
                .filter(|(d, _)| brazil_day(*d) <= limit)
                .map(|(_, q)| *q)
                .sum::<Decimal>()
                .max(Decimal::ZERO)
        };
        let (q_prev, q) = (at(prev_end), at(end));
        if q_prev.is_zero() && q.is_zero() {
            continue;
        }
        let value = |q: Decimal, d: NaiveDate| -> Option<Decimal> {
            if q.is_zero() {
                return Some(Decimal::ZERO);
            }
            rates.brl(symbol, d, RateSide::Disposal).map(|r| q * r)
        };
        debts.push(TaxDebt {
            account: format!("Aave V3 · {account}"),
            symbol: symbol.clone(),
            quantity_prev: q_prev,
            value_prev: value(q_prev, prev_end),
            quantity: q,
            value: value(q, end),
        });
    }
    let income_total = income.iter().map(|i| i.value).sum();

    // Holdings: every pool with a balance at either end of the year.
    let any_asset: HashMap<String, &Asset> = assets.values().map(|a| (asset_key(a), *a)).collect();
    let mut total_by_asset: HashMap<&str, Decimal> = HashMap::new();
    for ((k, _), p) in &pools {
        *total_by_asset.entry(k.as_str()).or_default() += p.cost;
    }
    let keys: BTreeSet<&PoolKey> = pools.keys().chain(prev.keys()).collect();
    let mut holdings = vec![];
    for key in keys {
        let now = pools.get(key).cloned().unwrap_or_default();
        let before = prev.get(key).cloned().unwrap_or_default();
        if now.quantity.is_zero() && before.quantity.is_zero() {
            continue;
        }
        let a = any_asset[&key.0];
        let holders = if now.quantity.is_zero() {
            &before
        } else {
            &now
        };
        let mut held: Vec<&Wallet> = holders
            .by_wallet
            .iter()
            .filter(|(_, q)| !q.is_zero())
            .filter_map(|(id, _)| wallets.get(id.as_str()).copied())
            .collect();
        held.sort_by(|a, b| a.order.cmp(&b.order).then(a.name.cmp(&b.name)));
        let names: Vec<String> = held.into_iter().map(|w| w.name.clone()).collect();
        let description = describe(a, key.1, &names, now.quantity, now.cost);
        holdings.push(TaxHolding {
            description,
            asset_key: key.0.clone(),
            symbol: a.symbol.clone(),
            name: a.name.clone(),
            regime: key.1,
            group_code: group_code(a).to_string(),
            wallets: names,
            quantity_prev: before.quantity,
            cost_prev: before.cost,
            quantity: now.quantity,
            cost: now.cost,
            mandatory: total_by_asset
                .get(key.0.as_str())
                .copied()
                .unwrap_or_default()
                >= Decimal::from(MANDATORY_HOLDING_BRL),
        });
    }
    holdings.sort_by(|a, b| b.cost.cmp(&a.cost).then(a.symbol.cmp(&b.symbol)));

    // Wallets with coins and no regime come first: everything else depends on them.
    let mut unset: Vec<&Wallet> = input
        .wallets
        .iter()
        .filter(|w| w.tax_regime.is_unset() && touched_wallets.contains(w.id.as_str()))
        .collect();
    unset.sort_by_key(|w| w.order);
    let mut issues: Vec<TaxIssue> = unset
        .into_iter()
        .map(|w| {
            let mut i = TaxIssue::new(TaxIssueKind::UnsetRegime);
            i.wallet_id = Some(w.id.clone());
            i.wallet = Some(w.name.clone());
            i
        })
        .collect();
    issues.extend(ctx.issues);

    TaxReportBr {
        year: input.year,
        self_custody_foreign: input.self_custody_foreign,
        holdings,
        months,
        disposals,
        foreign_year_gain,
        debts,
        income,
        income_total,
        issues,
        years,
        rules_date: RULES_DATE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{new_id, FundingSource, PriceSource};
    use chrono::TimeZone;
    use rust_decimal_macros::dec;

    struct Fixed;
    impl BrlRates for Fixed {
        fn brl(&self, currency: &str, _day: NaiveDate, side: RateSide) -> Option<Decimal> {
            match (currency.to_uppercase().as_str(), side) {
                ("BRL", _) => Some(Decimal::ONE),
                ("USD" | "USDT" | "USDC", RateSide::Acquisition) => Some(dec!(5.0)),
                ("USD" | "USDT" | "USDC", RateSide::Disposal) => Some(dec!(4.9)),
                _ => None,
            }
        }
    }

    fn wallet(name: &str, regime: TaxRegime) -> Wallet {
        let mut w = Wallet::new(name, "#000");
        w.tax_regime = regime;
        w
    }

    fn asset(w: &Wallet, symbol: &str, coin: &str) -> Asset {
        Asset {
            id: new_id(),
            wallet_id: w.id.clone(),
            kind: AssetKind::Crypto,
            coin_id: Some(coin.into()),
            symbol: symbol.into(),
            name: symbol.into(),
            image: None,
            manual_price: None,
            manual_price_currency: None,
        }
    }

    fn tx(
        a: &Asset,
        kind: TxType,
        q: Decimal,
        p: Option<Decimal>,
        cur: &str,
        ymd: (i32, u32, u32),
    ) -> Transaction {
        Transaction {
            id: new_id(),
            asset_id: a.id.clone(),
            tx_type: kind,
            quantity: q,
            unit_price: p,
            price_source: PriceSource::User,
            price_currency: cur.into(),
            fee: Decimal::ZERO,
            fee_currency: None,
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: None,
            defi_event_id: None,
            // Noon in Brasília.
            date: Utc.with_ymd_and_hms(ymd.0, ymd.1, ymd.2, 15, 0, 0).unwrap(),
            note: None,
        }
    }

    fn run(wallets: &[Wallet], assets: &[Asset], txs: &[Transaction], year: i32) -> TaxReportBr {
        report(
            &TaxInput {
                year,
                wallets,
                assets,
                transactions: txs,
                self_custody_foreign: false,
                defi_accounts: &[],
                defi_events: &[],
                coin_ids: &HashMap::new(),
            },
            &Fixed,
        )
    }

    #[test]
    fn average_cost_is_consolidated_across_wallets_of_the_same_regime() {
        let w1 = wallet("Exchange A", TaxRegime::ExchangeBr);
        let w2 = wallet("Exchange B", TaxRegime::ExchangeBr);
        let a1 = asset(&w1, "BTC", "bitcoin");
        let a2 = asset(&w2, "BTC", "bitcoin");
        let txs = vec![
            tx(
                &a1,
                TxType::Buy,
                dec!(1),
                Some(dec!(100000)),
                "BRL",
                (2025, 3, 1),
            ),
            tx(
                &a2,
                TxType::Buy,
                dec!(1),
                Some(dec!(300000)),
                "BRL",
                (2025, 4, 1),
            ),
            // Sells from wallet 1, but the cost is the consolidated average (200,000).
            tx(
                &a1,
                TxType::Sell,
                dec!(0.5),
                Some(dec!(400000)),
                "BRL",
                (2025, 5, 10),
            ),
        ];
        let r = run(&[w1, w2], &[a1, a2], &txs, 2025);
        assert_eq!(r.disposals.len(), 1);
        let d = &r.disposals[0];
        assert_eq!(d.cost, dec!(100000));
        assert_eq!(d.sale_value, dec!(200000));
        assert_eq!(d.gain, dec!(100000));
        assert_eq!(r.holdings.len(), 1);
        assert_eq!(r.holdings[0].quantity, dec!(1.5));
        assert_eq!(r.holdings[0].cost, dec!(300000));
        assert_eq!(r.holdings[0].group_code, "01");
        assert!(r.holdings[0].mandatory);
        assert_eq!(r.holdings[0].wallets, vec!["Exchange A", "Exchange B"]);
        let may = &r.months[4];
        assert!(may.over_exemption);
        assert_eq!(may.national_gain, dec!(100000));
    }

    #[test]
    fn small_monthly_sales_are_exempt_and_foreign_sales_never_are() {
        let br = wallet("BR", TaxRegime::ExchangeBr);
        let fx = wallet("Foreign", TaxRegime::ExchangeForeign);
        let a = asset(&br, "ETH", "ethereum");
        let b = asset(&fx, "ETH", "ethereum");
        let txs = vec![
            tx(
                &a,
                TxType::Buy,
                dec!(10),
                Some(dec!(10000)),
                "BRL",
                (2025, 1, 5),
            ),
            tx(
                &a,
                TxType::Sell,
                dec!(3),
                Some(dec!(11000)),
                "BRL",
                (2025, 2, 5),
            ),
            // Bought at 2,000 USD × 5.0 = 10,000 BRL, sold at 2,200 USD × 4.9 = 10,780 BRL.
            tx(
                &b,
                TxType::Buy,
                dec!(1),
                Some(dec!(2000)),
                "USD",
                (2025, 1, 5),
            ),
            tx(
                &b,
                TxType::Sell,
                dec!(1),
                Some(dec!(2200)),
                "USD",
                (2025, 2, 6),
            ),
        ];
        let r = run(&[br, fx], &[a, b], &txs, 2025);
        let feb = &r.months[1];
        assert_eq!(feb.national_sales, dec!(33000));
        assert!(!feb.over_exemption);
        assert_eq!(feb.national_gain, dec!(3000));
        assert_eq!(feb.foreign_sales, dec!(10780));
        assert_eq!(feb.foreign_gain, dec!(780));
        assert_eq!(r.foreign_year_gain, dec!(780));
        assert_eq!(r.holdings.len(), 1, "the foreign pool was emptied");
        assert_eq!(r.holdings[0].regime, TaxRegime::ExchangeBr);
    }

    #[test]
    fn transfer_between_regimes_moves_the_cost_without_a_gain() {
        let br = wallet("BR", TaxRegime::ExchangeBr);
        let cold = wallet("Cold", TaxRegime::SelfCustody);
        let a = asset(&br, "BTC", "bitcoin");
        let b = asset(&cold, "BTC", "bitcoin");
        let id = new_id();
        let mut out = tx(&a, TxType::TransferOut, dec!(1), None, "BRL", (2025, 6, 1));
        out.transfer_id = Some(id.clone());
        out.fee = dec!(0.0001);
        out.fee_currency = Some("BTC".into());
        let mut inn = tx(
            &b,
            TxType::TransferIn,
            dec!(1),
            Some(dec!(1)),
            "BRL",
            (2025, 6, 1),
        );
        inn.transfer_id = Some(id);
        let txs = vec![
            tx(
                &a,
                TxType::Buy,
                dec!(2),
                Some(dec!(100000)),
                "BRL",
                (2025, 1, 1),
            ),
            out,
            inn,
        ];
        let r = run(&[br, cold], &[a, b], &txs, 2025);
        assert!(r.disposals.is_empty());
        let cold_line = r
            .holdings
            .iter()
            .find(|h| h.regime == TaxRegime::SelfCustody)
            .unwrap();
        // 1.0001 BTC left the exchange at 100,000 each; 1 BTC arrived with all of that cost.
        assert_eq!(cold_line.quantity, dec!(1));
        assert_eq!(cold_line.cost, dec!(100010));
        let br_line = r
            .holdings
            .iter()
            .find(|h| h.regime == TaxRegime::ExchangeBr)
            .unwrap();
        assert_eq!(br_line.quantity, dec!(0.9999));
        assert_eq!(br_line.cost, dec!(99990));
    }

    #[test]
    fn previous_year_position_and_issues() {
        let w = wallet("Unclassified", TaxRegime::Unset);
        let a = asset(&w, "SOL", "solana");
        let mut est = tx(
            &a,
            TxType::Buy,
            dec!(5),
            Some(dec!(100)),
            "BRL",
            (2025, 2, 1),
        );
        est.price_source = PriceSource::MarketEstimate;
        let txs = vec![
            tx(
                &a,
                TxType::Buy,
                dec!(10),
                Some(dec!(500)),
                "BRL",
                (2024, 12, 31),
            ),
            est,
            tx(
                &a,
                TxType::Buy,
                dec!(1),
                Some(dec!(10)),
                "EUR",
                (2025, 3, 1),
            ),
            tx(
                &a,
                TxType::Sell,
                dec!(30),
                Some(dec!(600)),
                "BRL",
                (2025, 4, 1),
            ),
            tx(&a, TxType::Buy, dec!(1), Some(dec!(1)), "BRL", (2026, 1, 1)),
        ];
        let r = run(&[w], &[a], &txs, 2025);
        assert_eq!(r.years, vec![2026, 2025, 2024]);
        let h = &r.holdings[0];
        assert_eq!(h.quantity_prev, dec!(10));
        assert_eq!(h.cost_prev, dec!(5000));
        assert!(h.quantity.is_zero());
        let kinds: Vec<TaxIssueKind> = r.issues.iter().map(|i| i.kind).collect();
        assert_eq!(
            kinds,
            vec![
                TaxIssueKind::UnsetRegime,
                TaxIssueKind::EstimatedPrice,
                TaxIssueKind::MissingRate,
                TaxIssueKind::Oversold,
            ]
        );
    }

    #[test]
    fn rate_table_falls_back_to_the_previous_business_day() {
        let mut t = RateTable::default();
        let fri = NaiveDate::from_ymd_opt(2025, 12, 5).unwrap();
        t.add_ptax("USD", fri, dec!(5.3399), dec!(5.3405));
        t.add_coin_usd("BTC", fri, dec!(90000));
        let sun = NaiveDate::from_ymd_opt(2025, 12, 7).unwrap();
        assert_eq!(t.brl("usd", sun, RateSide::Acquisition), Some(dec!(5.3405)));
        // IN RFB 2,291/2025, art. 11: always the selling rate.
        assert_eq!(t.brl("USDC", sun, RateSide::Disposal), Some(dec!(5.3405)));
        assert_eq!(t.brl("BRZ", sun, RateSide::Disposal), Some(Decimal::ONE));
        assert_eq!(
            t.brl("BTC", sun, RateSide::Acquisition),
            Some(dec!(90000) * dec!(5.3405))
        );
        let later = NaiveDate::from_ymd_opt(2026, 1, 30).unwrap();
        assert_eq!(t.brl("USD", later, RateSide::Acquisition), None);
    }

    #[test]
    fn brazilian_formatting_and_description() {
        assert_eq!(fmt_br(dec!(1234567.891), 2, false), "1.234.567,89");
        assert_eq!(fmt_br(dec!(-1000), 2, false), "-1.000,00");
        assert_eq!(fmt_br(dec!(0.50000000), 8, true), "0,5");
        assert_eq!(fmt_br(dec!(12), 8, true), "12");
        let w = wallet("Cold", TaxRegime::SelfCustody);
        let a = asset(&w, "BTC", "bitcoin");
        let d = describe(
            &a,
            TaxRegime::SelfCustody,
            &["Cold".into()],
            dec!(0.5),
            dec!(150000),
        );
        assert_eq!(
            d,
            "0,5 BTC (BTC) em Cold, em autocustódia. Custo de aquisição R$ 150.000,00 (custo médio R$ 300.000,00 por unidade)."
        );
    }

    fn aave_account() -> DefiAccount {
        serde_json::from_value(serde_json::json!({
            "id": "acc", "protocol": "aave-v3", "address": "0x0", "label": "Main", "chains": ["base"]
        }))
        .unwrap()
    }

    fn event(
        id: &str,
        kind: &str,
        asset: &str,
        amount: &str,
        usd: Option<&str>,
        class: &str,
        ymd: &str,
    ) -> DefiEvent {
        let mut v = serde_json::json!({
            "id": id, "accountId": "acc", "chain": "base", "txHash": id, "type": kind,
            "asset": asset, "amount": amount, "date": format!("{ymd}T15:00:00Z"),
            "classification": class
        });
        if let Some(u) = usd {
            v["valueUsdAtDate"] = serde_json::json!(u);
        }
        serde_json::from_value(v).unwrap()
    }

    fn run_defi(
        wallets: &[Wallet],
        assets: &[Asset],
        txs: &[Transaction],
        events: &[DefiEvent],
        year: i32,
    ) -> TaxReportBr {
        let coins: HashMap<String, String> = [("WBTC".to_string(), "bitcoin".to_string())]
            .into_iter()
            .collect();
        report(
            &TaxInput {
                year,
                wallets,
                assets,
                transactions: txs,
                self_custody_foreign: false,
                defi_accounts: &[aave_account()],
                defi_events: events,
                coin_ids: &coins,
            },
            &Fixed,
        )
    }

    #[test]
    fn aave_collateral_keeps_its_cost_and_interest_is_income() {
        let cold = wallet("Cold", TaxRegime::SelfCustody);
        let btc = asset(&cold, "BTC", "bitcoin");
        let buy = tx(
            &btc,
            TxType::Buy,
            dec!(1),
            Some(dec!(300000)),
            "BRL",
            (2025, 1, 10),
        );
        // Own capital supplied from Cold (the app writes the outflow at average cost).
        let mut out = tx(
            &btc,
            TxType::TransferOut,
            dec!(1),
            Some(dec!(300000)),
            "BRL",
            (2025, 2, 1),
        );
        out.id = "sup-out".into();
        out.defi_event_id = Some("sup".into());
        // Withdrawn later to Cold with 0.01 BTC of interest (recovered + profit legs).
        let mut back0 = tx(
            &btc,
            TxType::TransferIn,
            dec!(1),
            Some(dec!(100000)),
            "USD",
            (2025, 9, 1),
        );
        back0.id = "wd-0".into();
        let mut back1 = tx(
            &btc,
            TxType::TransferIn,
            dec!(0.01),
            Some(dec!(100000)),
            "USD",
            (2025, 9, 1),
        );
        back1.id = "wd-1".into();
        let events = vec![
            event(
                "sup",
                "supply",
                "WBTC",
                "1",
                Some("60000"),
                "own_capital",
                "2025-02-01",
            ),
            event(
                "bor",
                "borrow",
                "USDC",
                "20000",
                Some("20000"),
                "leverage",
                "2025-02-02",
            ),
            event(
                "wd",
                "withdraw",
                "WBTC",
                "1.01",
                Some("101000"),
                "withdrawal",
                "2025-09-01",
            ),
        ];
        let r = run_defi(
            std::slice::from_ref(&cold),
            &[btc],
            &[buy, out, back0, back1],
            &events,
            2025,
        );
        assert!(
            r.disposals.is_empty(),
            "posting and taking back collateral is not a sale"
        );
        // Interest: 0.01 BTC × 100,000 USD × 5.0 = 5,000 BRL of income, which becomes cost.
        assert_eq!(r.income.len(), 1);
        assert_eq!(r.income[0].value, dec!(5000));
        assert_eq!(r.income_total, dec!(5000));
        let h = &r.holdings[0];
        assert_eq!(h.quantity, dec!(1.01));
        assert_eq!(h.cost, dec!(305000));
        assert_eq!(h.wallets, vec!["Cold"]);
        // The loan is a debt: 20,000 USDC × 4.9.
        assert_eq!(r.debts.len(), 1);
        assert_eq!(r.debts[0].quantity, dec!(20000));
        assert_eq!(r.debts[0].value, Some(dec!(98000)));
        assert!(r.issues.is_empty(), "{:?}", r.issues);
    }

    #[test]
    fn aave_liquidation_is_a_forced_sale() {
        let events = vec![
            // Bought with borrowed money: cost = value of the day (10,000 USD × 5.0).
            event(
                "sup",
                "supply",
                "WBTC",
                "0.2",
                Some("10000"),
                "leverage",
                "2025-03-01",
            ),
            event(
                "bor",
                "borrow",
                "USDC",
                "8000",
                Some("8000"),
                "leverage",
                "2025-03-01",
            ),
            {
                let mut e = event(
                    "liq",
                    "liquidation",
                    "WBTC",
                    "0.1",
                    Some("4200"),
                    "loss",
                    "2025-04-10",
                );
                e.debt_asset = Some("USDC".into());
                e.debt_amount = Some(dec!(4000));
                e
            },
        ];
        let r = run_defi(&[], &[], &[], &events, 2025);
        assert_eq!(r.disposals.len(), 1);
        let d = &r.disposals[0];
        assert!(d.liquidation);
        // Proceeds: the 4,000 USDC of debt paid off × 4.9; cost: half of 50,000.
        assert_eq!(d.sale_value, dec!(19600));
        assert_eq!(d.cost, dec!(25000));
        assert_eq!(d.gain, dec!(-5400));
        assert_eq!(r.debts[0].quantity, dec!(4000));
        assert_eq!(r.holdings[0].wallets, vec!["Aave V3 · Main"]);
        assert_eq!(r.holdings[0].regime, TaxRegime::SelfCustody);
    }

    #[test]
    fn decripto_is_due_above_35_thousand_a_month_outside_brazilian_exchanges() {
        let br = wallet("BR", TaxRegime::ExchangeBr);
        let fx = wallet("Foreign", TaxRegime::ExchangeForeign);
        let a = asset(&br, "BTC", "bitcoin");
        let b = asset(&fx, "BTC", "bitcoin");
        let txs = vec![
            // Before July 2026: no DeCripto for individuals yet.
            tx(
                &b,
                TxType::Buy,
                dec!(1),
                Some(dec!(50000)),
                "BRL",
                (2026, 6, 10),
            ),
            // Brazilian exchange: the exchange reports, not the user.
            tx(
                &a,
                TxType::Buy,
                dec!(1),
                Some(dec!(90000)),
                "BRL",
                (2026, 7, 10),
            ),
            tx(
                &b,
                TxType::Sell,
                dec!(0.5),
                Some(dec!(60000)),
                "BRL",
                (2026, 8, 3),
            ),
            tx(
                &b,
                TxType::Sell,
                dec!(0.5),
                Some(dec!(80000)),
                "BRL",
                (2026, 9, 3),
            ),
        ];
        let r = run(&[br, fx], &[a, b], &txs, 2026);
        assert!(!r.months[5].decripto_required);
        assert!(!r.months[6].decripto_required);
        assert_eq!(r.months[7].decripto_value, dec!(30000));
        assert!(!r.months[7].decripto_required);
        assert_eq!(r.months[8].decripto_value, dec!(40000));
        assert!(r.months[8].decripto_required);
        // September 2026 → last business day of October 2026 (Friday the 30th).
        assert_eq!(
            r.months[8].decripto_deadline,
            NaiveDate::from_ymd_opt(2026, 10, 30)
        );
        assert_eq!(
            decripto_deadline(2026, 12),
            NaiveDate::from_ymd_opt(2027, 1, 29).unwrap()
        );
    }

    #[test]
    fn ignored_wallets_are_left_out() {
        let br = wallet("BR", TaxRegime::ExchangeBr);
        let other = wallet("Family", TaxRegime::Ignored);
        let a = asset(&br, "BTC", "bitcoin");
        let b = asset(&other, "BTC", "bitcoin");
        let txs = vec![
            tx(
                &a,
                TxType::Buy,
                dec!(1),
                Some(dec!(100000)),
                "BRL",
                (2025, 3, 1),
            ),
            tx(
                &b,
                TxType::Buy,
                dec!(2),
                Some(dec!(100000)),
                "BRL",
                (2025, 3, 1),
            ),
            tx(
                &b,
                TxType::Sell,
                dec!(1),
                Some(dec!(300000)),
                "BRL",
                (2025, 6, 1),
            ),
        ];
        let r = run(&[br, other], &[a, b], &txs, 2025);
        assert_eq!(r.holdings.len(), 1);
        assert_eq!(r.holdings[0].quantity, dec!(1));
        assert!(r.disposals.is_empty());
        assert!(r.issues.is_empty());
    }

    #[test]
    fn brazil_day_uses_brasilia_time() {
        let late = Utc.with_ymd_and_hms(2026, 1, 1, 2, 0, 0).unwrap();
        assert_eq!(
            brazil_day(late),
            NaiveDate::from_ymd_opt(2025, 12, 31).unwrap()
        );
    }
}
