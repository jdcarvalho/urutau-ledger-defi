//! DTOs exchanged between the UI and the Tauri commands (exported to TypeScript).

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::defi::{
    BorrowRound, CapitalReport, Classification, DefiAccount, DefiEvent, ReconciliationLine,
};
use crate::model::{Asset, AssetKind, FundingSource, Id, PriceSource, TxType, Wallet};
use crate::rebalance::{CashStatus, RebalanceSuggestion};
use crate::settings::Settings;

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppState {
    pub settings: Settings,
    pub wallets: Vec<Wallet>,
    pub assets: Vec<Asset>,
    pub defi_accounts: Vec<DefiAccount>,
    pub last_quote_at: Option<DateTime<Utc>>,
    pub catalog_size: u32,
    /// Supplies/borrows synced but not reviewed yet ("Novos depósitos").
    pub new_deposits: u32,
    pub app_version: String,
    /// Git commit of the build (`abc1234`, `abc1234-dirty`), empty when unknown.
    pub app_commit: String,
    /// Build date, ISO 8601 UTC.
    pub app_build_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WalletInput {
    pub name: String,
    pub color: String,
    pub icon: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AssetInput {
    pub wallet_id: Id,
    pub kind: AssetKind,
    pub coin_id: Option<String>,
    pub symbol: String,
    pub name: String,
    pub image: Option<String>,
    #[ts(type = "string | null")]
    pub manual_price: Option<Decimal>,
    pub manual_price_currency: Option<String>,
}

/// Create (id = null) or update a transaction. A blank `unit_price` on a buy/sell is filled
/// with the market quote and marked `market_estimate` (RF2.6).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TransactionInput {
    pub id: Option<Id>,
    pub asset_id: Id,
    #[serde(rename = "type")]
    pub tx_type: TxType,
    #[ts(type = "string")]
    pub quantity: Decimal,
    #[ts(type = "string | null")]
    pub unit_price: Option<Decimal>,
    /// Alternative to unit price: total paid (unit = total / quantity).
    #[ts(type = "string | null")]
    pub total_paid: Option<Decimal>,
    /// Keep `market_estimate` when editing an estimated buy without changing its price.
    #[serde(default)]
    pub price_source: Option<PriceSource>,
    pub price_currency: String,
    #[ts(type = "string")]
    pub fee: Decimal,
    pub fee_currency: Option<String>,
    pub funding_source: FundingSource,
    pub borrow_round_id: Option<Id>,
    pub date: DateTime<Utc>,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TransferInput {
    pub from_asset_id: Id,
    pub to_wallet_id: Id,
    #[ts(type = "string")]
    pub quantity: Decimal,
    #[ts(type = "string")]
    pub fee: Decimal,
    pub date: DateTime<Utc>,
    pub note: Option<String>,
}

/// Swap of one asset for another, possibly in another wallet. Recorded as a sell of the source
/// at `unit_price` and a buy of the destination for the same total value.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SwapInput {
    pub from_asset_id: Id,
    pub to_asset_id: Id,
    #[ts(type = "string")]
    pub from_quantity: Decimal,
    #[ts(type = "string")]
    pub to_quantity: Decimal,
    /// Unit price of the source asset in `price_currency`; sets the value of the swap.
    #[ts(type = "string")]
    pub unit_price: Decimal,
    pub price_currency: String,
    pub date: DateTime<Utc>,
    pub note: Option<String>,
}

/// Price of an asset (existing, or a catalog coin / fiat not added yet) at a date.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PriceQuery {
    pub asset_id: Option<Id>,
    pub kind: Option<AssetKind>,
    pub coin_id: Option<String>,
    pub symbol: Option<String>,
    pub currency: String,
    pub date: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SimulateBuyInput {
    /// Existing asset (null for a new position).
    pub asset_id: Option<Id>,
    pub coin_id: Option<String>,
    #[ts(type = "string")]
    pub quantity: Decimal,
    #[ts(type = "string | null")]
    pub unit_price: Option<Decimal>,
    #[ts(type = "string")]
    pub fee: Decimal,
    pub currency: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RefreshResult {
    pub updated: u32,
    /// Symbols left without a fresh price.
    pub failed: Vec<String>,
    /// Quotes reused because the last refresh was less than 60 s ago.
    pub from_cache: bool,
    pub fetched_at: Option<DateTime<Utc>>,
    /// i18n key of the error shown to the user, e.g. `quotes.rate_limited`.
    pub error_code: Option<String>,
    #[ts(type = "number | null")]
    pub retry_after_secs: Option<u64>,
    pub used_fallback: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChartPoint {
    pub t: DateTime<Utc>,
    #[ts(type = "string")]
    pub p: Decimal,
}

/// Time covered by each candle of a price chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[ts(export)]
pub enum CandleInterval {
    #[serde(rename = "15m")]
    M15,
    #[serde(rename = "30m")]
    M30,
    #[serde(rename = "1h")]
    H1,
    #[serde(rename = "4h")]
    H4,
    #[serde(rename = "12h")]
    H12,
    #[serde(rename = "1d")]
    D1,
    #[serde(rename = "4d")]
    D4,
    #[serde(rename = "1w")]
    W1,
    #[serde(rename = "1M")]
    Month,
}

impl CandleInterval {
    /// Length of the candle; a month counts as 30 days.
    pub fn minutes(self) -> i64 {
        match self {
            CandleInterval::M15 => 15,
            CandleInterval::M30 => 30,
            CandleInterval::H1 => 60,
            CandleInterval::H4 => 4 * 60,
            CandleInterval::H12 => 12 * 60,
            CandleInterval::D1 => 24 * 60,
            CandleInterval::D4 => 4 * 24 * 60,
            CandleInterval::W1 => 7 * 24 * 60,
            CandleInterval::Month => 30 * 24 * 60,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Candle {
    /// When the candle opens.
    pub t: DateTime<Utc>,
    #[ts(type = "string")]
    pub open: Decimal,
    #[ts(type = "string")]
    pub high: Decimal,
    #[ts(type = "string")]
    pub low: Decimal,
    #[ts(type = "string")]
    pub close: Decimal,
    /// Traded volume in units of the coin, when the source has it.
    #[ts(type = "string | null")]
    pub volume: Option<Decimal>,
}

/// Candles of a coin, oldest first, with what the source can offer.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CandleSeries {
    pub candles: Vec<Candle>,
    /// Interval of the candles: the closest one to the request that the source has.
    pub interval: CandleInterval,
    pub intervals: Vec<CandleInterval>,
    pub currency: String,
    /// Units of `currency` per USD used in the conversion (1 for USD).
    #[ts(type = "string")]
    pub rate: Decimal,
    /// `binance` or `coingecko`.
    pub source: String,
    /// Older candles can be requested.
    pub has_more: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DrawingTool {
    TrendLine,
    Ray,
    HorizontalLine,
    Channel,
    Rectangle,
    FibRetracement,
    FibProjection,
    Brush,
    Text,
}

/// A point of a drawing: a place on the chart, not an amount, hence the float.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[ts(export)]
pub struct DrawingPoint {
    pub t: DateTime<Utc>,
    /// In USD, whatever the currency the chart was showing.
    pub price: f64,
}

/// Something drawn on a coin's chart. Synced by Urutau Sync; not in the JSON export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChartDrawing {
    pub id: Id,
    pub coin_id: String,
    pub tool: DrawingTool,
    pub points: Vec<DrawingPoint>,
    /// `#rrggbb`; Fibonacci levels have their own colors.
    pub color: String,
    pub text: Option<String>,
    #[serde(default)]
    pub style: DrawingStyle,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum LineDash {
    #[default]
    Solid,
    Dashed,
    Dotted,
}

/// How a drawing looks besides its color; each tool uses what applies to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DrawingStyle {
    /// Line width, in px.
    pub width: f64,
    pub dash: LineDash,
    /// Opacity of the filling, in %; the tool's own when empty.
    pub fill: Option<u8>,
    pub text_size: u8,
    /// Fibonacci levels left out.
    pub hidden_levels: Vec<f64>,
}

impl Default for DrawingStyle {
    fn default() -> Self {
        DrawingStyle {
            width: 1.5,
            dash: LineDash::Solid,
            fill: None,
            text_size: 13,
            hidden_levels: vec![],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RebalanceDismissal {
    /// Ignore this suggestion (until the numbers change).
    Ignore,
    /// Postpone until the next time cash leaves the band.
    Postpone,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct RebalanceView {
    pub wallet_id: Id,
    pub status: Option<CashStatus>,
    pub suggestion: Option<RebalanceSuggestion>,
    pub dismissed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ImportMode {
    Replace,
    Merge,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportIssue {
    /// e.g. `wallets[0].assets[2].transactions[5].quantity`
    pub path: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportPreview {
    pub valid: bool,
    pub errors: Vec<ImportIssue>,
    pub schema_version: Option<u32>,
    pub exported_at: Option<DateTime<Utc>>,
    pub app_version: Option<String>,
    pub wallets: u32,
    pub assets: u32,
    pub transactions: u32,
    pub defi_accounts: u32,
    pub defi_events: u32,
    pub wallet_names: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ImportResult {
    pub backup_path: String,
    pub wallets: u32,
    pub transactions: u32,
    pub defi_events: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupInfo {
    pub path: String,
    pub created_at: DateTime<Utc>,
    #[ts(type = "number")]
    pub size_bytes: u64,
    /// A copy of the encrypted database, not a JSON file.
    pub encrypted: bool,
}

// ---------- DeFi ----------

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiAccountInput {
    pub id: Option<Id>,
    /// 0x… address or ENS name.
    pub address: String,
    pub label: String,
    pub chains: Vec<String>,
    pub display_units: Vec<String>,
    /// New (or reset) account only: skip the history before now (position empty, earlier
    /// transactions not to be classified). Ignored when editing an account that keeps its data.
    #[serde(default)]
    pub skip_past_history: bool,
}

/// Leverage plan of an Aave account: the leverage aimed for and the stablecoin reserve kept
/// outside the position to repay debt. `None` clears a value.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiLeveragePlanInput {
    pub account_id: Id,
    #[ts(type = "string | null")]
    pub target_leverage: Option<Decimal>,
    #[ts(type = "string | null")]
    pub reserve_usd: Option<Decimal>,
}

/// What an address holds on one network before the account is saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiProbe {
    /// Something supplied or borrowed right now.
    pub has_position: bool,
    /// At least one supply, withdraw, borrow, repay or liquidation in the past.
    pub has_history: bool,
}

/// One supplied or borrowed reserve, read on-chain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReservePosition {
    pub chain: String,
    pub market: String,
    pub market_name: String,
    pub asset: String,
    pub asset_address: String,
    pub asset_name: String,
    pub image: Option<String>,
    #[ts(type = "string")]
    pub amount: Decimal,
    #[ts(type = "string")]
    pub usd: Decimal,
    #[ts(type = "string")]
    pub usd_per_token: Decimal,
    /// Fraction, e.g. "0.0418" = 4.18%.
    #[ts(type = "string")]
    pub apy: Decimal,
    pub is_collateral: bool,
}

/// Account state on one market.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MarketState {
    pub chain: String,
    pub market: String,
    pub market_name: String,
    #[ts(type = "string | null")]
    pub health_factor: Option<Decimal>,
    #[ts(type = "string")]
    pub total_collateral_usd: Decimal,
    #[ts(type = "string")]
    pub total_debt_usd: Decimal,
    #[ts(type = "string")]
    pub net_worth_usd: Decimal,
    #[ts(type = "string")]
    pub ltv: Decimal,
    #[ts(type = "string")]
    pub liquidation_threshold: Decimal,
    #[ts(type = "string")]
    pub net_apy: Decimal,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiSnapshot {
    pub account_id: Id,
    pub supplies: Vec<ReservePosition>,
    pub borrows: Vec<ReservePosition>,
    pub markets: Vec<MarketState>,
    /// Last block read per chain.
    #[ts(type = "Record<string, number>")]
    pub blocks: std::collections::BTreeMap<String, u64>,
    pub fetched_at: DateTime<Utc>,
    /// "api" or "rpc".
    pub source: String,
}

impl DefiSnapshot {
    pub fn total_collateral_usd(&self) -> Decimal {
        self.supplies.iter().map(|s| s.usd).sum()
    }
    pub fn total_debt_usd(&self) -> Decimal {
        self.borrows.iter().map(|s| s.usd).sum()
    }
    /// Lowest health factor across markets with debt.
    pub fn min_health_factor(&self) -> Option<Decimal> {
        self.markets.iter().filter_map(|m| m.health_factor).min()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DefiPositionView {
    pub account: DefiAccount,
    pub snapshot: Option<DefiSnapshot>,
    pub report: CapitalReport,
    pub events: Vec<DefiEvent>,
    pub rounds: Vec<BorrowRound>,
    pub reconciliation: Vec<ReconciliationLine>,
    #[ts(type = "string | null")]
    pub min_health_factor: Option<Decimal>,
    pub health_factor_alert: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SyncResult {
    pub new_events: u32,
    pub snapshot_at: Option<DateTime<Utc>>,
    pub source: Option<String>,
    #[ts(type = "Record<string, number>")]
    pub blocks: std::collections::BTreeMap<String, u64>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

/// Where the SQLite database is (Preferences).
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatabaseInfo {
    pub path: String,
    pub default_path: String,
    pub is_default: bool,
    /// Moved database not found at startup: the default one was opened instead.
    pub missing_path: Option<String>,
    pub encrypted: bool,
    /// Opened with a password (otherwise the key is in the OS vault).
    pub password: bool,
    /// Automatic backups still readable by anyone (JSON).
    pub plain_backups: u32,
}

/// What opens the encrypted database.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DatabaseUnlock {
    /// The key kept in the OS vault, with nothing to type.
    Vault,
    Password,
}

/// Whether the database is open. While it isn't, no other command works.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DatabaseStatus {
    pub open: bool,
    pub path: String,
    /// Set while the database is closed.
    pub unlock: Option<DatabaseUnlock>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClassifyInput {
    pub event_id: Id,
    pub classification: Classification,
    pub reason: Option<String>,
    pub note: Option<String>,
    pub destination_wallet_id: Option<Id>,
    /// Supply marked as own capital: wallet the deposited amount came from.
    #[serde(default)]
    pub source_wallet_id: Option<Id>,
    /// With a source wallet: what left it, when more than the supply (the rest was a fee).
    #[serde(default)]
    #[ts(type = "string | null")]
    pub source_amount: Option<Decimal>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectWithdrawInput {
    pub account_id: Id,
    pub chain: String,
    pub asset: String,
    #[ts(type = "string")]
    pub amount: Decimal,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ProjectWithdrawResult {
    #[ts(type = "string | null")]
    pub current: Option<Decimal>,
    #[ts(type = "string | null")]
    pub projected: Option<Decimal>,
    pub below_alert: bool,
}

// ---------- CoinMarketCap import ----------

/// Problem found in a CoinMarketCap CSV. `code` is an i18n key under `cmc.issue`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CmcIssue {
    /// 1-based line in the file (0 = the file as a whole).
    pub line: u32,
    pub column: Option<String>,
    pub code: String,
    /// Offending value, when there is one.
    pub value: Option<String>,
}

/// Rows of a type the import does not handle (they are skipped).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CmcIgnored {
    pub kind: String,
    pub count: u32,
}

/// One token of the file and where it could go in the chosen wallet.
#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CmcTokenPreview {
    pub symbol: String,
    pub buys: u32,
    pub sells: u32,
    /// Bought minus sold.
    #[ts(type = "string")]
    pub net_quantity: Decimal,
    #[ts(type = "string")]
    pub price_min: Decimal,
    #[ts(type = "string")]
    pub price_max: Decimal,
    /// Asset with this symbol already in the wallet.
    pub existing_asset_id: Option<Id>,
    pub existing_asset_name: Option<String>,
    /// Catalog coins with this exact symbol, highest market cap first.
    pub candidates: Vec<crate::quote::CatalogCoin>,
    /// Rows already present in the existing asset (skipped on import).
    pub duplicates: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CmcPreview {
    pub valid: bool,
    pub errors: Vec<CmcIssue>,
    /// From the file name (`<portfolio>_with_transaction_history.csv`).
    pub portfolio_name: Option<String>,
    /// As written in the header, e.g. `UTC-3:00`.
    pub utc_offset: String,
    pub price_currency: String,
    pub first_date: Option<DateTime<Utc>>,
    pub last_date: Option<DateTime<Utc>>,
    /// Buy and sell rows.
    pub transactions: u32,
    pub tokens: Vec<CmcTokenPreview>,
    pub ignored: Vec<CmcIgnored>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum CmcTargetKind {
    /// An asset already in the wallet (`asset_id`).
    Existing,
    /// A catalog coin (`coin_id`); reuses the wallet's asset of that coin if there is one.
    Coin,
    /// A new manual asset priced by the last price in the file.
    Manual,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CmcChoice {
    pub symbol: String,
    pub target: CmcTargetKind,
    pub asset_id: Option<Id>,
    pub coin_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CmcImportResult {
    pub backup_path: String,
    pub transactions: u32,
    pub duplicates: u32,
    pub assets_created: u32,
}

/// Urutau Sync on this device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UrutauSyncStatus {
    pub enabled: bool,
    /// Anonymous account number (16 digits) of the subscription.
    pub account: Option<String>,
    /// This device's id in the folder.
    pub device: Option<String>,
    pub last_sync_at: Option<DateTime<Utc>>,
    /// Error code of the last attempt (`errors.<code>`), cleared by a successful one.
    pub last_error: Option<String>,
    /// Local changes not sent yet.
    pub pending: u32,
    /// Changes received that wait for something this device hasn't read yet (Aave history).
    pub waiting: u32,
}

/// A phone or browser linked to the account, which only reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UrutauSyncPhone {
    pub id: String,
    /// `iphone`, `ipad`, `android`, `mac`, `windows`, `linux`, or unknown.
    pub platform: Option<String>,
    pub linked_at: String,
    pub last_seen_at: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UrutauSyncPhones {
    /// The web app is open to the public: linking can be offered.
    pub available: bool,
    pub phones: Vec<UrutauSyncPhone>,
}

/// A one-time code to link a phone or browser.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UrutauSyncLink {
    /// The phone appears in the list with this id once it used the code.
    pub id: String,
    pub code: String,
    /// The web app's address with the code after `#`, which browsers never send to a server.
    pub url: String,
    /// Seconds.
    pub expires_in: u32,
}

/// What one sync did.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct UrutauSyncRun {
    pub sent: u32,
    pub applied: u32,
    pub skipped: u32,
    pub waiting: u32,
}
