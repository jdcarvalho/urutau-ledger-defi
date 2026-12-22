//! AaveKit GraphQL API (`https://api.v3.aave.com/graphql`): queries, response types and mapping
//! to core types. The history's `usd` fields are unreliable (often 0 or stale), so events are
//! stored without USD and the app prices them later from the quotes provider.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use portfolio_core::api::{MarketState, ReservePosition};
use portfolio_core::defi::{Classification, DefiEvent, DefiEventType};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::chains::chain_slug;
use crate::error::retry_after;
use crate::num::parse_dec;
use crate::DefiError;

pub const DEFAULT_ENDPOINT: &str = "https://api.v3.aave.com/graphql";

pub const MARKETS_QUERY: &str =
    "query($r:MarketsRequest!){markets(request:$r){name address chain{chainId name}}}";

const CURRENCY: &str = "currency{symbol address decimals name chainId imageUrl}";
const TOKEN_AMOUNT: &str = "{usdPerToken usd amount{value decimals raw}}";
const MARKET_INFO: &str = "market{name address chain{chainId name}}";

pub fn supplies_query() -> String {
    format!(
        "query($r:UserSuppliesRequest!){{userSupplies(request:$r){{{MARKET_INFO} {CURRENCY} balance{TOKEN_AMOUNT} apy{{value}} isCollateral}}}}"
    )
}

pub fn borrows_query() -> String {
    format!(
        "query($r:UserBorrowsRequest!){{userBorrows(request:$r){{{MARKET_INFO} {CURRENCY} debt{TOKEN_AMOUNT} apy{{value}}}}}}"
    )
}

pub const MARKET_STATE_QUERY: &str = "query($r:UserMarketStateRequest!){userMarketState(request:$r){netWorth healthFactor totalCollateralBase totalDebtBase availableBorrowsBase netAPY{value} ltv{value} currentLiquidationThreshold{value}}}";

pub fn history_query() -> String {
    let reserve = "reserve{underlyingToken{symbol address decimals}}";
    let ta = TOKEN_AMOUNT;
    format!(
        "query($r:UserTransactionHistoryRequest!){{userTransactionHistory(request:$r){{items{{__typename \
 ... on UserSupplyTransaction{{txHash timestamp amount{ta} {reserve}}} \
 ... on UserWithdrawTransaction{{txHash timestamp amount{ta} {reserve}}} \
 ... on UserBorrowTransaction{{txHash timestamp amount{ta} {reserve}}} \
 ... on UserRepayTransaction{{txHash timestamp amount{ta} {reserve}}} \
 ... on UserLiquidationCallTransaction{{txHash timestamp collateral{{amount{ta} {reserve}}} debtRepaid{{amount{ta} {reserve}}}}} \
}} pageInfo{{next prev}}}}}}"
    )
}

// ---------- response types ----------

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlChain {
    pub chain_id: u64,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GqlMarket {
    pub name: String,
    pub address: String,
    pub chain: GqlChain,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlCurrency {
    pub symbol: String,
    pub address: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GqlDecimalValue {
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlTokenAmount {
    pub usd_per_token: String,
    pub usd: String,
    pub amount: GqlDecimalValue,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GqlPercent {
    pub value: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlSupply {
    pub market: GqlMarket,
    pub currency: GqlCurrency,
    pub balance: GqlTokenAmount,
    pub apy: GqlPercent,
    pub is_collateral: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GqlBorrow {
    pub market: GqlMarket,
    pub currency: GqlCurrency,
    pub debt: GqlTokenAmount,
    pub apy: GqlPercent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlMarketState {
    pub net_worth: String,
    pub health_factor: Option<String>,
    pub total_collateral_base: String,
    pub total_debt_base: String,
    #[serde(rename = "netAPY")]
    pub net_apy: GqlPercent,
    pub ltv: GqlPercent,
    pub current_liquidation_threshold: GqlPercent,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlReserveInfo {
    pub underlying_token: GqlCurrency,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GqlLiquidationSide {
    pub amount: Option<GqlTokenAmount>,
    pub reserve: GqlReserveInfo,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlHistoryItem {
    #[serde(rename = "__typename")]
    pub typename: String,
    #[serde(default)]
    pub tx_hash: Option<String>,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub amount: Option<GqlTokenAmount>,
    #[serde(default)]
    pub reserve: Option<GqlReserveInfo>,
    #[serde(default)]
    pub collateral: Option<GqlLiquidationSide>,
    #[serde(default)]
    pub debt_repaid: Option<GqlLiquidationSide>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GqlPageInfo {
    pub next: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GqlHistoryPage {
    pub items: Vec<GqlHistoryItem>,
    pub page_info: GqlPageInfo,
}

// ---------- client ----------

pub struct GraphqlClient {
    pub(crate) http: reqwest::Client,
    pub(crate) endpoint: String,
}

impl GraphqlClient {
    /// Runs a query and returns `data.<field>`.
    pub async fn query<T: for<'de> Deserialize<'de>>(
        &self,
        query: &str,
        request: Value,
        field: &str,
    ) -> Result<T, DefiError> {
        let resp = self
            .http
            .post(&self.endpoint)
            .json(&json!({ "query": query, "variables": { "r": request } }))
            .send()
            .await?;
        let status = resp.status();
        if status.as_u16() == 429 {
            return Err(DefiError::RateLimited {
                retry_after_secs: retry_after(resp.headers()),
            });
        }
        if !status.is_success() {
            return Err(DefiError::Api(format!("HTTP {status}")));
        }
        let mut body: Value = resp.json().await?;
        if let Some(errs) = body
            .get("errors")
            .and_then(Value::as_array)
            .filter(|e| !e.is_empty())
        {
            let msg = errs
                .iter()
                .filter_map(|e| e.get("message").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(DefiError::Api(msg));
        }
        let data = body
            .get_mut("data")
            .and_then(|d| d.get_mut(field))
            .map(Value::take)
            .ok_or_else(|| DefiError::Parse(format!("missing data.{field}")))?;
        serde_json::from_value(data).map_err(|e| DefiError::Parse(format!("{field}: {e}")))
    }

    pub async fn markets(&self, chain_ids: &[u64]) -> Result<Vec<GqlMarket>, DefiError> {
        self.query(MARKETS_QUERY, json!({ "chainIds": chain_ids }), "markets")
            .await
    }
}

// ---------- mapping ----------

fn slug_of(m: &GqlMarket) -> String {
    chain_slug(m.chain.chain_id)
        .map(str::to_string)
        .unwrap_or_else(|| m.chain.chain_id.to_string())
}

pub fn map_supply(s: &GqlSupply) -> Result<ReservePosition, DefiError> {
    Ok(ReservePosition {
        chain: slug_of(&s.market),
        market: s.market.address.clone(),
        market_name: s.market.name.clone(),
        asset: s.currency.symbol.clone(),
        asset_address: s.currency.address.clone(),
        asset_name: s
            .currency
            .name
            .clone()
            .unwrap_or_else(|| s.currency.symbol.clone()),
        image: s.currency.image_url.clone(),
        amount: parse_dec(&s.balance.amount.value)?,
        usd: parse_dec(&s.balance.usd)?,
        usd_per_token: parse_dec(&s.balance.usd_per_token)?,
        apy: parse_dec(&s.apy.value)?,
        is_collateral: s.is_collateral,
    })
}

pub fn map_borrow(b: &GqlBorrow) -> Result<ReservePosition, DefiError> {
    Ok(ReservePosition {
        chain: slug_of(&b.market),
        market: b.market.address.clone(),
        market_name: b.market.name.clone(),
        asset: b.currency.symbol.clone(),
        asset_address: b.currency.address.clone(),
        asset_name: b
            .currency
            .name
            .clone()
            .unwrap_or_else(|| b.currency.symbol.clone()),
        image: b.currency.image_url.clone(),
        amount: parse_dec(&b.debt.amount.value)?,
        usd: parse_dec(&b.debt.usd)?,
        usd_per_token: parse_dec(&b.debt.usd_per_token)?,
        apy: parse_dec(&b.apy.value)?,
        is_collateral: false,
    })
}

pub fn map_market_state(
    chain: &str,
    market: &GqlMarket,
    s: &GqlMarketState,
) -> Result<MarketState, DefiError> {
    Ok(MarketState {
        chain: chain.to_string(),
        market: market.address.clone(),
        market_name: market.name.clone(),
        health_factor: s.health_factor.as_deref().map(parse_dec).transpose()?,
        total_collateral_usd: parse_dec(&s.total_collateral_base)?,
        total_debt_usd: parse_dec(&s.total_debt_base)?,
        net_worth_usd: parse_dec(&s.net_worth)?,
        ltv: parse_dec(&s.ltv.value)?,
        liquidation_threshold: parse_dec(&s.current_liquidation_threshold.value)?,
        net_apy: parse_dec(&s.net_apy.value)?,
    })
}

fn parse_time(s: &str) -> Result<DateTime<Utc>, DefiError> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .map_err(|e| DefiError::Parse(format!("timestamp '{s}': {e}")))
}

/// Maps one history page item. `UsageAsCollateral` (and unknown types) return `None`.
/// `log_index` is assigned later by [`assign_log_indexes`].
pub fn map_history_item(
    item: &GqlHistoryItem,
    account_id: &str,
    chain: &str,
    market: &str,
) -> Result<Option<DefiEvent>, DefiError> {
    let event_type = match item.typename.as_str() {
        "UserSupplyTransaction" => DefiEventType::Supply,
        "UserWithdrawTransaction" => DefiEventType::Withdraw,
        "UserBorrowTransaction" => DefiEventType::Borrow,
        "UserRepayTransaction" => DefiEventType::Repay,
        "UserLiquidationCallTransaction" => DefiEventType::Liquidation,
        _ => return Ok(None),
    };
    let tx_hash = item
        .tx_hash
        .clone()
        .ok_or_else(|| DefiError::Parse("txHash".into()))?;
    let date = parse_time(
        item.timestamp
            .as_deref()
            .ok_or_else(|| DefiError::Parse("timestamp".into()))?,
    )?;

    let (asset, asset_address, amount, debt_asset, debt_amount) =
        if event_type == DefiEventType::Liquidation {
            let coll = item
                .collateral
                .as_ref()
                .ok_or_else(|| DefiError::Parse("collateral".into()))?;
            let debt = item
                .debt_repaid
                .as_ref()
                .ok_or_else(|| DefiError::Parse("debtRepaid".into()))?;
            let amount = coll
                .amount
                .as_ref()
                .map(|a| parse_dec(&a.amount.value))
                .transpose()?
                .unwrap_or_default();
            let debt_amount = debt
                .amount
                .as_ref()
                .map(|a| parse_dec(&a.amount.value))
                .transpose()?;
            (
                coll.reserve.underlying_token.symbol.clone(),
                coll.reserve.underlying_token.address.clone(),
                amount,
                Some(debt.reserve.underlying_token.symbol.clone()),
                debt_amount,
            )
        } else {
            let reserve = item
                .reserve
                .as_ref()
                .ok_or_else(|| DefiError::Parse("reserve".into()))?;
            let amount = item
                .amount
                .as_ref()
                .ok_or_else(|| DefiError::Parse("amount".into()))?;
            (
                reserve.underlying_token.symbol.clone(),
                reserve.underlying_token.address.clone(),
                parse_dec(&amount.amount.value)?,
                None,
                None,
            )
        };

    Ok(Some(DefiEvent {
        id: portfolio_core::model::new_id(),
        account_id: account_id.to_string(),
        chain: chain.to_string(),
        market: market.to_string(),
        tx_hash: tx_hash.to_lowercase(),
        log_index: 0,
        event_type,
        asset,
        asset_address: Some(asset_address),
        amount,
        // The API's usd fields are not at-date (ADR 0001): the app fills this from CoinGecko.
        value_usd_at_date: None,
        debt_asset,
        debt_amount,
        is_debt: false,
        date,
        classification: Classification::default_for(event_type),
        reviewed: false,
        reason: None,
        note: None,
        borrow_round_id: None,
        destination_wallet_id: None,
        source_wallet_id: None,
        source_amount: None,
        ignored: false,
    }))
}

/// Assigns `log_index` = occurrence index among events with the same (chain, tx hash, type),
/// ordered by (asset address, amount). Deterministic regardless of the API's page order, so
/// re-syncing yields the same natural key `(chain, txHash, logIndex, type)`.
pub fn assign_log_indexes(events: &mut [DefiEvent]) {
    let mut groups: BTreeMap<(String, String, String), Vec<usize>> = BTreeMap::new();
    for (i, e) in events.iter().enumerate() {
        groups
            .entry((
                e.chain.clone(),
                e.tx_hash.to_lowercase(),
                format!("{:?}", e.event_type),
            ))
            .or_default()
            .push(i);
    }
    for idxs in groups.values() {
        let mut sorted = idxs.clone();
        sorted.sort_by(|&a, &b| {
            let ka = (
                events[a]
                    .asset_address
                    .clone()
                    .unwrap_or_default()
                    .to_lowercase(),
                events[a].amount,
            );
            let kb = (
                events[b]
                    .asset_address
                    .clone()
                    .unwrap_or_default()
                    .to_lowercase(),
                events[b].amount,
            );
            ka.cmp(&kb)
        });
        for (n, &i) in sorted.iter().enumerate() {
            events[i].log_index = n as u32;
        }
    }
}
