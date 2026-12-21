//! Read-only Aave positions (RF7): AaveKit GraphQL API first, on-chain RPC as fallback.
//!
//! The app never asks for private keys, seeds or wallet connections: only a public address.

mod chains;
mod error;
pub mod graphql;
mod num;
pub mod rpc;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use alloy_primitives::{Address, U256};
use alloy_sol_types::SolCall;
use chrono::{DateTime, Utc};
use portfolio_core::api::{DefiSnapshot, MarketState, ReservePosition};
use portfolio_core::defi::DefiEvent;
use rust_decimal::{Decimal, MathematicalOps};
use serde_json::json;

pub use chains::{
    address_book, chain_id, chain_slug, default_rpc, MarketAddresses, SUPPORTED_CHAINS,
};
pub use error::DefiError;
use graphql::{GqlBorrow, GqlHistoryPage, GqlMarket, GqlMarketState, GqlSupply, GraphqlClient};
use num::from_units;
use rpc::{
    decode_user_reserves, namehash, parse_address, ray_mul, IAaveOracle, IERC20Meta, IEnsRegistry,
    IEnsResolver, IPool, IPoolAddressesProvider, IUiPoolDataProviderV3, RpcClient, ENS_REGISTRY,
};

pub struct AaveService {
    http: reqwest::Client,
    gql: GraphqlClient,
    rpc_urls: BTreeMap<String, String>,
}

impl AaveService {
    /// `endpoint`: GraphQL URL (default v3; pass the v4 URL or a mock). `rpc_urls`: chain slug →
    /// HTTPS RPC overriding the public defaults.
    pub fn new(endpoint: Option<String>, rpc_urls: BTreeMap<String, String>) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(25))
            .user_agent(concat!("urutau/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        let gql = GraphqlClient {
            http: http.clone(),
            endpoint: endpoint.unwrap_or_else(|| graphql::DEFAULT_ENDPOINT.to_string()),
        };
        AaveService {
            http,
            gql,
            rpc_urls,
        }
    }

    fn rpc(&self, chain: &str) -> Result<RpcClient<'_>, DefiError> {
        let url = self
            .rpc_urls
            .get(chain)
            .filter(|u| !u.trim().is_empty())
            .cloned()
            .or_else(|| default_rpc(chain).map(str::to_string))
            .ok_or_else(|| DefiError::UnsupportedChain(chain.to_string()))?;
        Ok(RpcClient {
            http: &self.http,
            url,
        })
    }

    fn chain_ids(chains: &[String]) -> Result<Vec<u64>, DefiError> {
        chains
            .iter()
            .map(|c| chain_id(c).ok_or_else(|| DefiError::UnsupportedChain(c.clone())))
            .collect()
    }

    async fn markets(&self, chains: &[String]) -> Result<Vec<GqlMarket>, DefiError> {
        let ids = Self::chain_ids(chains)?;
        let markets = self.gql.markets(&ids).await?;
        Ok(markets
            .into_iter()
            .filter(|m| ids.contains(&m.chain.chain_id))
            .collect())
    }

    /// Current position on every Aave V3 market of `chains`.
    pub async fn fetch_snapshot(
        &self,
        account_id: &str,
        address: &str,
        chains: &[String],
    ) -> Result<DefiSnapshot, DefiError> {
        let user = parse_address(address)?;
        Self::chain_ids(chains)?;
        let mut snap = match self.snapshot_api(account_id, user, chains).await {
            Ok(s) => s,
            Err(api_err) => {
                tracing::warn!("Aave API failed ({api_err}); falling back to RPC");
                self.snapshot_rpc(account_id, user, chains).await.map_err(
                    |rpc_err| match api_err {
                        DefiError::RateLimited { .. } => api_err,
                        _ => DefiError::Rpc(format!("API: {api_err}; RPC: {rpc_err}")),
                    },
                )?
            }
        };
        for c in chains {
            if snap.blocks.contains_key(c) {
                continue;
            }
            if let Ok(b) = self.rpc(c)?.block_number().await {
                snap.blocks.insert(c.clone(), b);
            }
        }
        Ok(snap)
    }

    async fn snapshot_api(
        &self,
        account_id: &str,
        user: Address,
        chains: &[String],
    ) -> Result<DefiSnapshot, DefiError> {
        let markets = self.markets(chains).await?;
        let mut snap = empty_snapshot(account_id, "api");
        if markets.is_empty() {
            return Ok(snap);
        }
        let inputs: Vec<_> = markets
            .iter()
            .map(|m| json!({ "address": m.address, "chainId": m.chain.chain_id }))
            .collect();
        let user_s = format!("{user:#x}");
        let supplies: Vec<GqlSupply> = self
            .gql
            .query(
                &graphql::supplies_query(),
                json!({ "markets": inputs, "user": user_s, "collateralsOnly": false, "orderBy": { "balance": "DESC" } }),
                "userSupplies",
            )
            .await?;
        let borrows: Vec<GqlBorrow> = self
            .gql
            .query(
                &graphql::borrows_query(),
                json!({ "markets": inputs, "user": user_s, "orderBy": { "debt": "DESC" } }),
                "userBorrows",
            )
            .await?;
        snap.supplies = supplies
            .iter()
            .map(graphql::map_supply)
            .collect::<Result<_, _>>()?;
        snap.borrows = borrows
            .iter()
            .map(graphql::map_borrow)
            .collect::<Result<_, _>>()?;

        let active: BTreeSet<(u64, String)> = supplies
            .iter()
            .map(|s| &s.market)
            .chain(borrows.iter().map(|b| &b.market))
            .map(|m| (m.chain.chain_id, m.address.to_lowercase()))
            .collect();
        for m in markets
            .iter()
            .filter(|m| active.contains(&(m.chain.chain_id, m.address.to_lowercase())))
        {
            let state: GqlMarketState = self
                .gql
                .query(
                    graphql::MARKET_STATE_QUERY,
                    json!({ "market": m.address, "user": user_s, "chainId": m.chain.chain_id }),
                    "userMarketState",
                )
                .await?;
            let chain = chain_slug(m.chain.chain_id).unwrap_or_default();
            snap.markets
                .push(graphql::map_market_state(chain, m, &state)?);
        }
        Ok(snap)
    }

    async fn snapshot_rpc(
        &self,
        account_id: &str,
        user: Address,
        chains: &[String],
    ) -> Result<DefiSnapshot, DefiError> {
        let mut snap = empty_snapshot(account_id, "rpc");
        for chain in chains {
            let book =
                address_book(chain).ok_or_else(|| DefiError::UnsupportedChain(chain.clone()))?;
            let rpc = self.rpc(chain)?;
            let pool = parse_address(&book.pool)?;
            let provider = parse_address(&book.pool_addresses_provider)?;
            let ui = parse_address(&book.ui_pool_data_provider)?;

            let raw = rpc
                .call_raw(
                    ui,
                    IUiPoolDataProviderV3::getUserReservesDataCall { provider, user }.abi_encode(),
                )
                .await?;
            let reserves = decode_user_reserves(&raw)?;
            let oracle = rpc
                .call(provider, IPoolAddressesProvider::getPriceOracleCall {})
                .await?;

            let mut weighted_apy = Decimal::ZERO;
            for r in reserves.iter().filter(|r| {
                !r.scaled_a_token_balance.is_zero()
                    || !r.scaled_variable_debt.is_zero()
                    || !r.principal_stable_debt.is_zero()
            }) {
                let symbol = rpc
                    .call(r.asset, IERC20Meta::symbolCall {})
                    .await
                    .unwrap_or_else(|_| format!("{:#x}", r.asset));
                let name = rpc
                    .call(r.asset, IERC20Meta::nameCall {})
                    .await
                    .unwrap_or_else(|_| symbol.clone());
                let decimals = rpc.call(r.asset, IERC20Meta::decimalsCall {}).await? as u32;
                // Oracle prices are in USD with 8 decimals on V3 markets.
                let price = from_units(
                    rpc.call(oracle, IAaveOracle::getAssetPriceCall { asset: r.asset })
                        .await?,
                    8,
                )?;
                let data = rpc
                    .call(pool, IPool::getReserveDataCall { asset: r.asset })
                    .await?;
                let base = ReservePosition {
                    chain: chain.clone(),
                    market: book.pool.clone(),
                    market_name: book.market.clone(),
                    asset: symbol,
                    asset_address: format!("{:#x}", r.asset),
                    asset_name: name,
                    image: None,
                    amount: Decimal::ZERO,
                    usd: Decimal::ZERO,
                    usd_per_token: price,
                    apy: Decimal::ZERO,
                    is_collateral: false,
                };
                if !r.scaled_a_token_balance.is_zero() {
                    let index = rpc
                        .call(
                            pool,
                            IPool::getReserveNormalizedIncomeCall { asset: r.asset },
                        )
                        .await?;
                    let amount = from_units(ray_mul(r.scaled_a_token_balance, index), decimals)?;
                    let apy = rate_to_apy(U256::from(data.currentLiquidityRate))?;
                    weighted_apy += amount * price * apy;
                    snap.supplies.push(ReservePosition {
                        amount,
                        usd: amount * price,
                        apy,
                        is_collateral: r.usage_as_collateral,
                        ..base.clone()
                    });
                }
                let debt_raw = if r.scaled_variable_debt.is_zero() {
                    U256::ZERO
                } else {
                    let index = rpc
                        .call(
                            pool,
                            IPool::getReserveNormalizedVariableDebtCall { asset: r.asset },
                        )
                        .await?;
                    ray_mul(r.scaled_variable_debt, index)
                } + r.principal_stable_debt;
                if !debt_raw.is_zero() {
                    let amount = from_units(debt_raw, decimals)?;
                    let apy = rate_to_apy(U256::from(data.currentVariableBorrowRate))?;
                    weighted_apy -= amount * price * apy;
                    snap.borrows.push(ReservePosition {
                        amount,
                        usd: amount * price,
                        apy,
                        ..base
                    });
                }
            }

            let acc = rpc
                .call(pool, IPool::getUserAccountDataCall { user })
                .await?;
            let collateral = from_units(acc.totalCollateralBase, 8)?;
            let debt = from_units(acc.totalDebtBase, 8)?;
            if !collateral.is_zero() || !debt.is_zero() {
                let net = collateral - debt;
                snap.markets.push(MarketState {
                    chain: chain.clone(),
                    market: book.pool.clone(),
                    market_name: book.market.clone(),
                    health_factor: if debt.is_zero() || acc.healthFactor == U256::MAX {
                        None
                    } else {
                        Some(from_units(acc.healthFactor, 18)?)
                    },
                    total_collateral_usd: collateral,
                    total_debt_usd: debt,
                    net_worth_usd: net,
                    // Basis points → fraction, like the API.
                    ltv: from_units(acc.ltv, 4)?,
                    liquidation_threshold: from_units(acc.currentLiquidationThreshold, 4)?,
                    net_apy: if net.is_zero() {
                        Decimal::ZERO
                    } else {
                        weighted_apy / net
                    },
                });
            }
            if let Ok(b) = rpc.block_number().await {
                snap.blocks.insert(chain.clone(), b);
            }
        }
        Ok(snap)
    }

    /// Event history (supply, withdraw, borrow, repay, liquidation) on every market of `chains`,
    /// oldest first. `since` limits to events at or after that instant (incremental sync).
    pub async fn fetch_history(
        &self,
        account_id: &str,
        address: &str,
        chains: &[String],
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<DefiEvent>, DefiError> {
        let user = format!("{:#x}", parse_address(address)?);
        let markets = self.markets(chains).await?;
        let mut events = vec![];
        for m in &markets {
            let chain = chain_slug(m.chain.chain_id).unwrap_or_default();
            // Incremental: newest first, stop at the first page that crosses `since`.
            let order = if since.is_some() { "DESC" } else { "ASC" };
            let mut cursor: Option<String> = None;
            loop {
                let page = self
                    .history_page(m, &user, order, cursor.as_deref())
                    .await?;
                let mut crossed = false;
                for item in &page.items {
                    let Some(ev) = graphql::map_history_item(item, account_id, chain, &m.address)?
                    else {
                        continue;
                    };
                    match since {
                        Some(s) if ev.date < s => crossed = true,
                        _ => events.push(ev),
                    }
                }
                match page.page_info.next {
                    Some(next) if !crossed && !page.items.is_empty() => cursor = Some(next),
                    _ => break,
                }
            }
        }
        graphql::assign_log_indexes(&mut events);
        // Same id on every device that reads this history (needs the log index).
        for e in &mut events {
            e.id = e.deterministic_id(&user);
        }
        events.sort_by(|a, b| {
            (a.date, &a.tx_hash, a.log_index).cmp(&(b.date, &b.tx_hash, b.log_index))
        });
        Ok(events)
    }

    /// One page of a market's transaction history.
    async fn history_page(
        &self,
        m: &GqlMarket,
        user: &str,
        order: &str,
        cursor: Option<&str>,
    ) -> Result<GqlHistoryPage, DefiError> {
        let mut req = json!({
            "market": m.address,
            "user": user,
            "chainId": m.chain.chain_id,
            "filter": ["SUPPLY", "BORROW", "REPAY", "WITHDRAW", "LIQUIDATION_CALL"],
            "orderBy": { "date": order },
            "pageSize": "FIFTY",
        });
        if let Some(c) = cursor {
            req["cursor"] = json!(c);
        }
        self.gql
            .query(&graphql::history_query(), req, "userTransactionHistory")
            .await
    }

    /// Whether the address has any supply, withdraw, borrow, repay or liquidation on `chains`
    /// (one page per market, no full download).
    pub async fn has_history(&self, address: &str, chains: &[String]) -> Result<bool, DefiError> {
        let user = format!("{:#x}", parse_address(address)?);
        for m in &self.markets(chains).await? {
            if !self
                .history_page(m, &user, "DESC", None)
                .await?
                .items
                .is_empty()
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Validates a 0x address (returned lowercase) or resolves an ENS name on Ethereum.
    pub async fn resolve_address(&self, input: &str) -> Result<String, DefiError> {
        let t = input.trim();
        if t.starts_with("0x") || t.starts_with("0X") {
            return Ok(format!("{:#x}", parse_address(t)?));
        }
        if !t.contains('.') || t.chars().any(char::is_whitespace) {
            return Err(DefiError::InvalidAddress(input.to_string()));
        }
        let node = namehash(&t.to_lowercase());
        let rpc = self.rpc("ethereum")?;
        let registry = parse_address(ENS_REGISTRY)?;
        let resolver = rpc
            .call(registry, IEnsRegistry::resolverCall { node })
            .await?;
        if resolver == Address::ZERO {
            return Err(DefiError::InvalidAddress(input.to_string()));
        }
        let addr = rpc.call(resolver, IEnsResolver::addrCall { node }).await?;
        if addr == Address::ZERO {
            return Err(DefiError::InvalidAddress(input.to_string()));
        }
        Ok(format!("{addr:#x}"))
    }
}

fn empty_snapshot(account_id: &str, source: &str) -> DefiSnapshot {
    DefiSnapshot {
        account_id: account_id.to_string(),
        supplies: vec![],
        borrows: vec![],
        markets: vec![],
        blocks: BTreeMap::new(),
        fetched_at: Utc::now(),
        source: source.to_string(),
    }
}

/// Ray APR (per-second compounding on-chain) → APY fraction, approximated as e^APR − 1.
fn rate_to_apy(rate: U256) -> Result<Decimal, DefiError> {
    let apr = from_units(rate, 27)?;
    Ok((apr.checked_exp().unwrap_or(Decimal::ONE) - Decimal::ONE).round_dp(18))
}
