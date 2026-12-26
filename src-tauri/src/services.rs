//! Application logic shared by commands, the auto-refresh scheduler and the tray.
//! Everything here works on `Ctx` only (no AppHandle) so it can be unit-tested.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Duration, Utc};
use portfolio_core::api::*;
use portfolio_core::cost::{compute_position, simulate_buy, BuySimulation, Fx, PositionStats};
use portfolio_core::currency::{is_fiat, is_stablecoin, FIAT};
use portfolio_core::defi::{
    capital_report, normalize_symbol, reconcile, BorrowKind, BorrowRound, Classification,
    DefiAccount, DefiEvent, DefiEventType, OnChainBalance, PriceTable, ReconciliationLine,
};
use portfolio_core::model::*;
use portfolio_core::portfolio::{
    asset_price, build_view, ExternalHolding, PortfolioView, ViewInput,
};
use portfolio_core::quote::{well_known_coin_id, FxTable, Quote};
use portfolio_core::rebalance::{cash_status, suggest, Holding, RebalanceAction};
use portfolio_core::settings::Settings;
use portfolio_core::CoreError;
use portfolio_quotes::CoinRef;
use portfolio_store::Store;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::state::{CmdError, CmdResult, Ctx};

pub mod cmc_import;
pub mod tax_br;
pub mod urutau_sync;

pub const CATALOG_MAX_AGE_DAYS: i64 = 7;

// ---------------------------------------------------------------- portfolio

/// Coin id for a symbol: well-known table first, then the catalog (highest market cap).
pub fn coin_for_symbol(store: &Store, symbol: &str) -> Option<String> {
    let s = normalize_symbol(symbol);
    well_known_coin_id(&s)
        .map(String::from)
        .or_else(|| well_known_coin_id(symbol).map(String::from))
        .or_else(|| store.catalog_by_symbol(&s).ok().flatten().map(|c| c.id))
}

pub fn external_holdings(store: &Store) -> Vec<ExternalHolding> {
    let mut out = vec![];
    for snap in store.defi_snapshots().unwrap_or_default() {
        for (list, is_debt) in [(&snap.supplies, false), (&snap.borrows, true)] {
            for p in list {
                out.push(ExternalHolding {
                    key: format!(
                        "aave:{}:{}:{}:{}",
                        snap.account_id, p.chain, p.asset, is_debt
                    ),
                    symbol: p.asset.clone(),
                    name: p.asset_name.clone(),
                    coin_id: coin_for_symbol(store, &p.asset),
                    quantity: p.amount,
                    value_usd: reserve_usd(p),
                    is_debt,
                    source: "aave".into(),
                });
            }
        }
    }
    out
}

/// Prices of the non-fiat display units, in the base currency.
pub fn unit_prices(
    store: &Store,
    units: &[String],
    quotes: &HashMap<String, Quote>,
    fx: &FxTable,
    base: &str,
) -> BTreeMap<String, Decimal> {
    units
        .iter()
        .filter(|u| !is_fiat(u))
        .filter_map(|u| {
            let coin = coin_for_symbol(store, u)?;
            let p = quotes.get(&coin)?.price_in(base, fx)?;
            Some((u.to_uppercase(), p))
        })
        .collect()
}

pub fn portfolio_view(store: &Store, wallet_id: Option<&str>) -> CmdResult<PortfolioView> {
    let settings = store.settings()?;
    let wallets = store.wallets()?;
    let assets = store.assets()?;
    let txs = store.transactions()?;
    let quotes = store.quotes()?;
    let fx = store.fx()?;
    let units = unit_prices(
        store,
        &settings.display_units,
        &quotes,
        &fx,
        &settings.base_currency,
    );
    let external = if wallet_id.is_none() {
        external_holdings(store)
    } else {
        vec![]
    };
    let mut view = build_view(&ViewInput {
        wallets: &wallets,
        assets: &assets,
        transactions: &txs,
        quotes: &quotes,
        fx: &fx,
        base_currency: &settings.base_currency,
        wallet_id,
        display_units: &settings.display_units,
        unit_prices: &units,
        external: &external,
        now: Utc::now(),
    });
    if settings.hide_small_balances {
        let t = settings.small_balance_threshold;
        view.rows
            .retain(|r| r.is_debt || r.value.is_none_or(|v| v.abs() >= t));
    }
    Ok(view)
}

pub fn position(store: &Store, asset_id: &str) -> CmdResult<PositionStats> {
    let asset = store.asset(asset_id)?;
    let base = store.settings()?.base_currency;
    let fx = store.fx()?;
    Ok(compute_position(
        &store.transactions_of(asset_id)?,
        &asset.symbol,
        &base,
        &fx,
    ))
}

/// Market price of an asset in `currency` (current quote).
pub fn market_price(store: &Store, asset: &Asset, currency: &str) -> Option<Decimal> {
    let quotes = store.quotes().ok()?;
    let fx = store.fx().ok()?;
    asset_price(asset, &quotes, &fx, currency).map(|(p, _)| p)
}

pub fn simulate(store: &Store, input: &SimulateBuyInput) -> CmdResult<Option<BuySimulation>> {
    let fx = store.fx()?;
    let quotes = store.quotes()?;
    let (current, market) = match &input.asset_id {
        Some(id) => {
            let asset = store.asset(id)?;
            let pos = compute_position(
                &store.transactions_of(id)?,
                &asset.symbol,
                &input.currency,
                &fx,
            );
            (pos, market_price(store, &asset, &input.currency))
        }
        None => {
            let p = input
                .coin_id
                .as_ref()
                .and_then(|c| quotes.get(c))
                .and_then(|q| q.price_in(&input.currency, &fx));
            (
                PositionStats {
                    cost_currency: input.currency.clone(),
                    ..Default::default()
                },
                p,
            )
        }
    };
    Ok(simulate_buy(
        &current,
        input.quantity,
        input.unit_price,
        market,
        input.fee,
    ))
}

// ---------------------------------------------------------------- wallets & transactions

pub fn create_wallet(store: &Store, input: WalletInput) -> CmdResult<Wallet> {
    let mut w = Wallet::new(input.name.trim(), input.color);
    w.icon = input.icon;
    w.description = input.description;
    w.order = store
        .wallets()?
        .iter()
        .map(|w| w.order + 1)
        .max()
        .unwrap_or(0);
    w.validate()?;
    store.upsert_wallet(&w)?;
    Ok(w)
}

pub fn add_asset(store: &Store, input: AssetInput) -> CmdResult<Asset> {
    store.wallet(&input.wallet_id)?;
    // Reuse the existing asset of the same coin in this wallet.
    if let Some(existing) = store.assets_of(&input.wallet_id)?.into_iter().find(|a| {
        a.kind == input.kind
            && match input.kind {
                AssetKind::Crypto => a.coin_id == input.coin_id,
                _ => a.symbol.eq_ignore_ascii_case(&input.symbol),
            }
    }) {
        return Ok(existing);
    }
    let a = Asset {
        id: new_id(),
        wallet_id: input.wallet_id.clone(),
        kind: input.kind,
        coin_id: input.coin_id,
        symbol: input.symbol.trim().to_uppercase(),
        name: input.name,
        image: input.image,
        manual_price: input.manual_price,
        manual_price_currency: input.manual_price_currency,
    };
    a.validate()?;
    store.upsert_asset(&a)?;
    // Stablecoins and fiat count as cash by default (RF8.2).
    if a.kind == AssetKind::Fiat || is_stablecoin(&a.symbol) {
        let mut w = store.wallet(&a.wallet_id)?;
        if !w.cash_asset_ids.contains(&a.id) {
            w.cash_asset_ids.push(a.id.clone());
            store.upsert_wallet(&w)?;
        }
    }
    Ok(a)
}

/// Market estimate for a blank price (RF2.6): quote at the purchase date when it is in the
/// past (history cache), otherwise the current quote.
pub async fn estimate_price(
    ctx: &Ctx,
    asset: &Asset,
    currency: &str,
    date: DateTime<Utc>,
) -> Option<Decimal> {
    let today = Utc::now().date_naive();
    if date.date_naive() < today && asset.kind == AssetKind::Crypto {
        if let Some(coin) = &asset.coin_id {
            if let Some(usd) = history_usd(ctx, coin, Some(&asset.symbol), date.date_naive()).await
            {
                let fx = ctx.store().fx().ok()?;
                if let Some(p) = fx.convert(usd, "USD", currency) {
                    return Some(p);
                }
            }
        }
    }
    if let Some(p) = market_price(&ctx.store(), asset, currency) {
        return Some(p);
    }
    // New coin without a cached quote: fetch it now.
    if let Some(coin) = &asset.coin_id {
        if ensure_quote(ctx, coin, &asset.symbol)
            .await
            .unwrap_or(false)
        {
            return market_price(&ctx.store(), asset, currency);
        }
    }
    None
}

/// Makes sure `coin_id` has a quote in the cache: reuses one younger than 5 min, otherwise
/// fetches it now (single coin, with Binance fallback). Returns true when a quote is available.
pub async fn ensure_quote(ctx: &Ctx, coin_id: &str, symbol: &str) -> CmdResult<bool> {
    let fresh = ctx
        .store()
        .quotes()?
        .get(coin_id)
        .is_some_and(|q| (Utc::now() - q.fetched_at).num_seconds() < 300);
    if fresh {
        return Ok(true);
    }
    let cached_fx = ctx.store().fx().unwrap_or_default();
    let fiat: Vec<String> = FIAT.iter().map(|s| s.to_string()).collect();
    let coin = CoinRef {
        coin_id: coin_id.to_string(),
        symbol: symbol.to_uppercase(),
    };
    match ctx
        .quotes()
        .quote_one(&coin, &fiat, &cached_fx, Utc::now())
        .await
    {
        Ok(q) => {
            ctx.store().save_quotes(std::slice::from_ref(&q))?;
            Ok(true)
        }
        // A pegged stablecoin is priced without a quote.
        Err(_) if portfolio_core::currency::stablecoin_peg(symbol).is_some() => Ok(true),
        Err(e) => {
            // Keep an older cached quote if there is one.
            if ctx.store().quotes()?.contains_key(coin_id) {
                return Ok(true);
            }
            Err(e.into())
        }
    }
}

pub async fn save_transaction(ctx: &Ctx, input: TransactionInput) -> CmdResult<Transaction> {
    let asset = ctx.store().asset(&input.asset_id)?;
    let mut unit_price = input.unit_price.or_else(|| {
        input
            .total_paid
            .filter(|_| !input.quantity.is_zero())
            .map(|t| (t - input.fee).max(Decimal::ZERO) / input.quantity)
    });
    let mut price_source = PriceSource::User;
    if unit_price.is_none() && matches!(input.tx_type, TxType::Buy | TxType::Sell) {
        unit_price = estimate_price(ctx, &asset, &input.price_currency, input.date).await;
        if unit_price.is_none() {
            return Err(CmdError::new(
                "tx.no_market_price",
                "no market price available to estimate",
            ));
        }
        price_source = PriceSource::MarketEstimate;
    }
    let store = ctx.store();
    let existing = match &input.id {
        Some(id) => Some(store.transaction(id)?),
        None => None,
    };
    // A swap's two legs must stay consistent: change one by deleting the swap and redoing it.
    if existing.as_ref().is_some_and(|e| e.swap_id.is_some()) {
        return Err(CmdError::new(
            "tx.swap_not_editable",
            "a swap leg cannot be edited; delete the swap and record it again",
        ));
    }
    // Editing an estimated buy without touching the price keeps it "estimated".
    if input.price_source == Some(PriceSource::MarketEstimate)
        && existing
            .as_ref()
            .is_some_and(|e| e.unit_price == unit_price)
    {
        price_source = PriceSource::MarketEstimate;
    }
    let t = Transaction {
        id: input.id.clone().unwrap_or_else(new_id),
        asset_id: input.asset_id,
        tx_type: input.tx_type,
        quantity: input.quantity,
        unit_price,
        price_source,
        price_currency: input.price_currency.to_uppercase(),
        fee: input.fee,
        fee_currency: input.fee_currency.map(|c| c.to_uppercase()),
        funding_source: input.funding_source,
        borrow_round_id: input.borrow_round_id,
        transfer_id: existing.as_ref().and_then(|e| e.transfer_id.clone()),
        swap_id: existing.as_ref().and_then(|e| e.swap_id.clone()),
        origin: existing
            .as_ref()
            .and_then(|e| e.origin)
            .or(Some(TxOrigin::Manual)),
        defi_event_id: existing.as_ref().and_then(|e| e.defi_event_id.clone()),
        date: input.date,
        note: input.note.filter(|n| !n.trim().is_empty()),
    };
    t.validate()?;
    store.upsert_transaction(&t)?;
    Ok(t)
}

/// Transfer between wallets preserving cost: out at average cost, in at the same unit cost.
pub fn transfer(store: &mut Store, input: TransferInput) -> CmdResult<Vec<Transaction>> {
    let from = store.asset(&input.from_asset_id)?;
    store.wallet(&input.to_wallet_id)?;
    if from.wallet_id == input.to_wallet_id {
        return Err(CmdError::new(
            "tx.same_wallet",
            "source and destination are the same wallet",
        ));
    }
    let base = store.settings()?.base_currency;
    let fx = store.fx()?;
    let pos = compute_position(&store.transactions_of(&from.id)?, &from.symbol, &base, &fx);
    if input.quantity + input.fee > pos.quantity {
        return Err(CoreError::validation("quantity", "tx.insufficient_quantity").into());
    }
    let to = add_asset(
        store,
        AssetInput {
            wallet_id: input.to_wallet_id.clone(),
            kind: from.kind,
            coin_id: from.coin_id.clone(),
            symbol: from.symbol.clone(),
            name: from.name.clone(),
            image: from.image.clone(),
            manual_price: from.manual_price,
            manual_price_currency: from.manual_price_currency.clone(),
        },
    )?;
    let transfer_id = new_id();
    let leg = |asset_id: &str, kind: TxType, fee: Decimal| Transaction {
        id: new_id(),
        asset_id: asset_id.into(),
        tx_type: kind,
        quantity: input.quantity,
        unit_price: Some(pos.avg_cost),
        price_source: PriceSource::User,
        price_currency: base.clone(),
        fee,
        fee_currency: Some(from.symbol.clone()),
        funding_source: FundingSource::Own,
        borrow_round_id: None,
        transfer_id: Some(transfer_id.clone()),
        swap_id: None,
        origin: Some(TxOrigin::Manual),
        defi_event_id: None,
        date: input.date,
        note: input.note.clone(),
    };
    // The network fee (in the asset) is paid by the source wallet.
    let out = leg(&from.id, TxType::TransferOut, input.fee);
    let inn = leg(&to.id, TxType::TransferIn, Decimal::ZERO);
    out.validate()?;
    store.atomic(|s| {
        s.upsert_transaction(&out)?;
        s.upsert_transaction(&inn)?;
        Ok(())
    })?;
    Ok(vec![out, inn])
}

/// Swap between two assets (same or different wallets), recorded at market value: the source is
/// sold at `unit_price` (realizing its P&L) and the destination is bought for the same total, so
/// its cost is the value given up. Both legs share a `swap_id` and are deleted together.
pub fn swap(store: &mut Store, input: SwapInput) -> CmdResult<Vec<Transaction>> {
    let from = store.asset(&input.from_asset_id)?;
    let to = store.asset(&input.to_asset_id)?;
    if from.id == to.id {
        return Err(CmdError::new(
            "tx.swap_same_asset",
            "source and destination are the same asset",
        ));
    }
    if input.to_quantity <= Decimal::ZERO {
        return Err(CoreError::validation("toQuantity", "tx.quantity_positive").into());
    }
    if input.unit_price <= Decimal::ZERO {
        return Err(CoreError::validation("unitPrice", "tx.swap_price_positive").into());
    }
    let currency = input.price_currency.to_uppercase();
    let fx = store.fx()?;
    let pos = compute_position(
        &store.transactions_of(&from.id)?,
        &from.symbol,
        &currency,
        &fx,
    );
    if input.from_quantity > pos.quantity {
        return Err(CoreError::validation("quantity", "tx.insufficient_quantity").into());
    }
    let value = input.from_quantity * input.unit_price;
    // Swapping a position bought only with borrowed money keeps the destination as leverage.
    let funding = if pos.own_quantity.is_zero() && pos.leverage_quantity > Decimal::ZERO {
        FundingSource::Leverage
    } else {
        FundingSource::Own
    };
    let swap_id = new_id();
    let leg =
        |asset_id: &str, kind: TxType, quantity: Decimal, unit: Decimal, funding| Transaction {
            id: new_id(),
            asset_id: asset_id.into(),
            tx_type: kind,
            quantity,
            unit_price: Some(unit),
            price_source: PriceSource::User,
            price_currency: currency.clone(),
            fee: Decimal::ZERO,
            fee_currency: None,
            funding_source: funding,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: Some(swap_id.clone()),
            origin: Some(TxOrigin::Swap),
            defi_event_id: None,
            date: input.date,
            note: input.note.clone().filter(|n| !n.trim().is_empty()),
        };
    let sell = leg(
        &from.id,
        TxType::Sell,
        input.from_quantity,
        input.unit_price,
        FundingSource::Own,
    );
    let buy_unit = (value / input.to_quantity).round_dp(12);
    let buy = leg(&to.id, TxType::Buy, input.to_quantity, buy_unit, funding);
    sell.validate()?;
    buy.validate()?;
    store.atomic(|s| {
        s.upsert_transaction(&sell)?;
        s.upsert_transaction(&buy)?;
        Ok(())
    })?;
    Ok(vec![sell, buy])
}

/// Price of an asset in `currency` at `date` (history for past dates), used to suggest the
/// conversion of a swap. Works for an existing asset or for a catalog coin / fiat not added yet.
pub async fn price_quote(ctx: &Ctx, q: PriceQuery) -> CmdResult<Option<Decimal>> {
    let asset = match &q.asset_id {
        Some(id) => ctx.store().asset(id)?,
        None => {
            let symbol = q.symbol.clone().unwrap_or_default().to_uppercase();
            Asset {
                id: String::new(),
                wallet_id: String::new(),
                kind: q.kind.unwrap_or_default(),
                coin_id: q.coin_id.clone(),
                name: symbol.clone(),
                symbol,
                image: None,
                manual_price: None,
                manual_price_currency: None,
            }
        }
    };
    Ok(estimate_price(ctx, &asset, &q.currency.to_uppercase(), q.date).await)
}

pub fn delete_transaction(store: &mut Store, id: &str) -> CmdResult<()> {
    let t = store.transaction(id)?;
    // Deleting one leg of a transfer or of a swap deletes both.
    let linked: Vec<String> = match (&t.transfer_id, &t.swap_id) {
        (Some(tid), _) => store
            .transactions()?
            .into_iter()
            .filter(|x| x.transfer_id.as_deref() == Some(tid))
            .map(|x| x.id)
            .collect(),
        (None, Some(sid)) => store
            .transactions()?
            .into_iter()
            .filter(|x| x.swap_id.as_deref() == Some(sid))
            .map(|x| x.id)
            .collect(),
        (None, None) => vec![t.id.clone()],
    };
    store.atomic(|s| {
        for l in &linked {
            s.delete_transaction(l)?;
        }
        Ok(())
    })?;
    Ok(())
}

// ---------------------------------------------------------------- quotes

pub fn coins_to_refresh(store: &Store, settings: &Settings) -> Vec<CoinRef> {
    let mut set: BTreeMap<String, String> = BTreeMap::new();
    for a in store.assets().unwrap_or_default() {
        if let (AssetKind::Crypto, Some(c)) = (a.kind, &a.coin_id) {
            set.entry(c.clone()).or_insert(a.symbol.clone());
        }
    }
    let mut symbols: Vec<String> = settings
        .display_units
        .iter()
        .filter(|u| !is_fiat(u))
        .cloned()
        .collect();
    for snap in store.defi_snapshots().unwrap_or_default() {
        symbols.extend(
            snap.supplies
                .iter()
                .chain(&snap.borrows)
                .map(|p| p.asset.clone()),
        );
    }
    for acc in store.defi_accounts().unwrap_or_default() {
        symbols.extend(acc.display_units.into_iter().filter(|u| !is_fiat(u)));
    }
    for s in symbols {
        if let Some(c) = coin_for_symbol(store, &s) {
            set.entry(c).or_insert(normalize_symbol(&s));
        }
    }
    // Stablecoins too: their quote shows a depeg (parity is only the fallback).
    set.into_iter()
        .map(|(coin_id, symbol)| CoinRef { coin_id, symbol })
        .collect()
}

/// Age after which the FX table is requested again with the quotes.
pub const FX_MAX_AGE_MINUTES: i64 = 60;

pub async fn refresh_quotes(ctx: &Ctx) -> RefreshResult {
    let _guard = ctx.refresh_lock.lock().await;
    let (coins, cached_fx) = {
        let store = ctx.store();
        let settings = store.settings().unwrap_or_default();
        (
            coins_to_refresh(&store, &settings),
            store.fx().unwrap_or_default(),
        )
    };
    let now = Utc::now();
    // FX moves slowly: ask again only when the cached table is older than FX_MAX_AGE_MINUTES.
    let fx_fresh = !cached_fx.per_usd.is_empty()
        && cached_fx
            .fetched_at
            .is_some_and(|t| (now - t).num_minutes() < FX_MAX_AGE_MINUTES);
    let fiat: Vec<String> = if fx_fresh {
        vec![]
    } else {
        FIAT.iter().map(|s| s.to_string()).collect()
    };
    let out = ctx.quotes().refresh(&coins, &fiat, &cached_fx, now).await;
    let store = ctx.store();
    if !out.quotes.is_empty() {
        let _ = store.save_quotes(&out.quotes);
    }
    if let Some(fx) = &out.fx {
        let _ = store.save_fx(fx);
    }
    if out.error.is_none() && !out.from_cache {
        let _ = store.set_kv("last_quote_at", &now);
    }
    let last: Option<DateTime<Utc>> = store.get_kv("last_quote_at").ok().flatten();
    let symbol_of: HashMap<&str, &str> = coins
        .iter()
        .map(|c| (c.coin_id.as_str(), c.symbol.as_str()))
        .collect();
    RefreshResult {
        updated: out.quotes.len() as u32,
        failed: out
            .failed
            .iter()
            .map(|c| symbol_of.get(c.as_str()).copied().unwrap_or(c).to_string())
            .collect(),
        from_cache: out.from_cache,
        fetched_at: if out.quotes.is_empty() {
            last
        } else {
            Some(now)
        },
        error_code: out
            .error
            .as_ref()
            .map(|e| e.code().to_string())
            .or(out.from_cache.then(|| "quotes.cached".to_string())),
        retry_after_secs: out.retry_after_secs,
        used_fallback: out.used_fallback,
    }
}

/// Downloads the coin catalog when missing or older than 7 days.
pub async fn ensure_catalog(ctx: &Ctx) -> CmdResult<bool> {
    let fresh = {
        let store = ctx.store();
        let size = store.catalog_size()?;
        let at = store.catalog_updated_at()?;
        size > 0 && at.is_some_and(|t| Utc::now() - t < Duration::days(CATALOG_MAX_AGE_DAYS))
    };
    if fresh {
        return Ok(false);
    }
    let coins = ctx.history.provider().catalog().await?;
    ctx.store().replace_catalog(&coins)?;
    Ok(true)
}

/// Fills what imported coins may lack (logo, proper name) from the catalog. Returns how many
/// assets changed.
pub fn complete_assets_from_catalog(store: &Store) -> CmdResult<usize> {
    let mut changed = 0;
    for w in store.wallets()? {
        for mut a in store.assets_of(&w.id)? {
            let Some(coin) = a.coin_id.as_deref() else {
                continue;
            };
            let Some(c) = store.catalog_by_id(coin)? else {
                continue;
            };
            let mut touched = false;
            if a.image.is_none() && c.image.is_some() {
                a.image = c.image.clone();
                touched = true;
            }
            // A name that is just the ticker gets the coin's name ("BTC" → "Bitcoin").
            if a.name.eq_ignore_ascii_case(&a.symbol) && !c.name.eq_ignore_ascii_case(&a.symbol) {
                a.name = c.name.clone();
                touched = true;
            }
            if touched {
                store.upsert_asset(&a)?;
                changed += 1;
            }
        }
    }
    Ok(changed)
}

/// USD price of a coin on a day: cache first, then CoinGecko history.
/// USD price of a coin on a day. Order: local cache → one daily series per coin per session
/// (Binance candles by symbol, up to 1000 days, or CoinGecko 365 days) → one CoinGecko call for
/// that day. The series fills hundreds of days with a single request, sparing the quota.
pub async fn history_usd(
    ctx: &Ctx,
    coin_id: &str,
    symbol: Option<&str>,
    day: chrono::NaiveDate,
) -> Option<Decimal> {
    if let Ok(Some(p)) = ctx.store().price_at(coin_id, day) {
        return Some(p);
    }
    let first_time = ctx
        .history_prefetched
        .lock()
        .unwrap()
        .insert(coin_id.to_string());
    if first_time {
        prefetch_history(ctx, coin_id, symbol).await;
        if let Ok(Some(p)) = ctx.store().price_at(coin_id, day) {
            return Some(p);
        }
    }
    // A stablecoin missing from the series is taken at parity, sparing a request per day.
    if symbol.is_some_and(usd_stable) {
        return Some(Decimal::ONE);
    }
    // Last resort: one CoinGecko request for that day (~30 req/min on the free plan).
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    let p = ctx
        .history
        .provider()
        .history_usd(coin_id, day)
        .await
        .ok()
        .flatten()?;
    let _ = ctx.store().save_price_at(coin_id, day, p);
    Some(p)
}

/// A symbol can belong to another coin on Binance: its last price must be near the coin's
/// current quote. Without a quote to compare, the symbol is trusted.
fn same_coin(store: &Store, coin_id: &str, last: Option<Decimal>) -> bool {
    let current = store
        .quotes()
        .ok()
        .and_then(|q| q.get(coin_id).and_then(|q| q.prices.get("usd").copied()));
    match (current, last) {
        (Some(c), Some(last)) if !c.is_zero() => ((last - c) / c).abs() < Decimal::new(15, 2),
        _ => true,
    }
}

/// Downloads a daily USD series for a coin and stores one price per past day.
async fn prefetch_history(ctx: &Ctx, coin_id: &str, symbol: Option<&str>) {
    let mut points = vec![];
    if let Some(sym) = symbol.filter(|s| !s.is_empty()) {
        if let Ok(p) = portfolio_quotes::Binance::new().chart_usd(sym, 1000).await {
            if same_coin(&ctx.store(), coin_id, p.last().map(|p| p.p)) {
                points = p;
            }
        }
    }
    if points.len() < 2 {
        if let Ok(p) = ctx.history.provider().chart(coin_id, "usd", 365).await {
            points = p;
        }
    }
    let today = Utc::now().date_naive();
    let mut by_day: BTreeMap<chrono::NaiveDate, Decimal> = BTreeMap::new();
    for pt in points {
        let d = pt.t.date_naive();
        if d < today {
            by_day.entry(d).or_insert(pt.p);
        }
    }
    if by_day.is_empty() {
        return;
    }
    let _ = ctx.store().atomic(|s| {
        for (d, p) in &by_day {
            s.save_price_at(coin_id, *d, *p)?;
        }
        Ok(())
    });
}

// ---------------------------------------------------------------- rebalancing

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dismissal {
    pub mode: RebalanceDismissal,
    pub adjustment: Decimal,
}

pub fn wallet_holdings(store: &Store, wallet: &Wallet) -> CmdResult<Vec<Holding>> {
    let base = store.settings()?.base_currency;
    let quotes = store.quotes()?;
    let fx = store.fx()?;
    let mut out = vec![];
    for a in store.assets_of(&wallet.id)? {
        let pos = compute_position(&store.transactions_of(&a.id)?, &a.symbol, &base, &fx);
        if pos.quantity.is_zero() {
            continue;
        }
        let Some((price, _)) = asset_price(&a, &quotes, &fx, &base) else {
            continue;
        };
        out.push(Holding {
            asset_id: a.id.clone(),
            symbol: a.symbol.clone(),
            quantity: pos.quantity,
            price,
            avg_cost: pos.avg_cost,
            is_cash: wallet.cash_asset_ids.contains(&a.id),
        });
    }
    Ok(out)
}

pub fn rebalance_view(store: &Store, wallet_id: &str) -> CmdResult<RebalanceView> {
    let wallet = store.wallet(wallet_id)?;
    let Some(target) = wallet.cash_target_pct else {
        return Ok(RebalanceView {
            wallet_id: wallet_id.into(),
            status: None,
            suggestion: None,
            dismissed: false,
        });
    };
    let holdings = wallet_holdings(store, &wallet)?;
    let status = cash_status(&holdings, target, wallet.rebalance_band_pct);
    let suggestion = suggest(&holdings, target, wallet.rebalance_band_pct);
    let mut dismissed = false;
    if let Some(d) = store.rebalance_state::<Dismissal>(wallet_id)? {
        let still = match d.mode {
            // Postponed until cash goes back into the band and leaves it again.
            RebalanceDismissal::Postpone => !status.in_band,
            // Ignored while the suggested amount stays within ±10% and the same direction.
            RebalanceDismissal::Ignore => {
                let a = status.adjustment;
                !d.adjustment.is_zero()
                    && a.is_sign_positive() == d.adjustment.is_sign_positive()
                    && ((a - d.adjustment) / d.adjustment).abs() <= Decimal::new(1, 1)
            }
        };
        if still && suggestion.is_some() {
            dismissed = true;
        } else if !still {
            store.set_rebalance_state::<Dismissal>(wallet_id, None)?;
        }
    }
    Ok(RebalanceView {
        wallet_id: wallet_id.into(),
        status: Some(status),
        suggestion,
        dismissed,
    })
}

/// Records the suggestion: one buy/sell per asset and the opposite cash movement.
pub fn apply_rebalance(store: &mut Store, wallet_id: &str) -> CmdResult<Vec<Transaction>> {
    let view = rebalance_view(store, wallet_id)?;
    let s = view
        .suggestion
        .ok_or_else(|| CmdError::new("rebalance.none", "no suggestion"))?;
    let base = store.settings()?.base_currency;
    let mut wallet = store.wallet(wallet_id)?;
    let now = Utc::now();
    let mk = |asset_id: &str, kind: TxType, q: Decimal, p: Decimal| Transaction {
        id: new_id(),
        asset_id: asset_id.into(),
        tx_type: kind,
        quantity: q,
        unit_price: Some(p),
        price_source: PriceSource::User,
        price_currency: base.clone(),
        fee: Decimal::ZERO,
        fee_currency: None,
        funding_source: FundingSource::Own,
        borrow_round_id: None,
        transfer_id: None,
        swap_id: None,
        origin: Some(TxOrigin::Rebalance),
        defi_event_id: None,
        date: now,
        note: Some("rebalance".into()),
    };
    let mut txs = vec![];
    for leg in s.legs.iter().filter(|l| !l.quantity.is_zero()) {
        let kind = if s.action == RebalanceAction::Buy {
            TxType::Buy
        } else {
            TxType::Sell
        };
        txs.push(mk(&leg.asset_id, kind, leg.quantity, leg.price));
    }
    let moved: Decimal = s.legs.iter().map(|l| l.quantity * l.price).sum();
    // Cash leg: fiat in the base currency preferred, else the first cash asset, else create one.
    let assets = store.assets_of(wallet_id)?;
    let cash_asset = assets
        .iter()
        .find(|a| {
            wallet.cash_asset_ids.contains(&a.id)
                && a.kind == AssetKind::Fiat
                && a.symbol.eq_ignore_ascii_case(&base)
        })
        .or_else(|| {
            assets
                .iter()
                .find(|a| wallet.cash_asset_ids.contains(&a.id))
        })
        .cloned();
    let cash_asset = match cash_asset {
        Some(a) => a,
        None => {
            let a = Asset {
                id: new_id(),
                wallet_id: wallet_id.into(),
                kind: AssetKind::Fiat,
                coin_id: None,
                symbol: base.clone(),
                name: base.clone(),
                image: None,
                manual_price: None,
                manual_price_currency: None,
            };
            store.upsert_asset(&a)?;
            wallet.cash_asset_ids.push(a.id.clone());
            store.upsert_wallet(&wallet)?;
            a
        }
    };
    let cash_price = market_price(store, &cash_asset, &base).unwrap_or(Decimal::ONE);
    let cash_qty = if cash_price.is_zero() {
        moved
    } else {
        moved / cash_price
    };
    let cash_qty = cash_qty.round_dp(8);
    let cash_tx = if cash_asset.kind == AssetKind::Fiat {
        let signed = if s.action == RebalanceAction::Buy {
            -cash_qty
        } else {
            cash_qty
        };
        mk(&cash_asset.id, TxType::Adjustment, signed, cash_price)
    } else {
        let kind = if s.action == RebalanceAction::Buy {
            TxType::Sell
        } else {
            TxType::Buy
        };
        mk(&cash_asset.id, kind, cash_qty, cash_price)
    };
    txs.push(cash_tx);
    store.atomic(|st| {
        for t in &txs {
            st.upsert_transaction(t)?;
        }
        st.set_rebalance_state::<Dismissal>(wallet_id, None)?;
        Ok(())
    })?;
    Ok(txs)
}

pub fn dismiss_rebalance(
    store: &Store,
    wallet_id: &str,
    mode: RebalanceDismissal,
) -> CmdResult<()> {
    let view = rebalance_view(store, wallet_id)?;
    let adjustment = view.status.map(|s| s.adjustment).unwrap_or_default();
    store.set_rebalance_state(wallet_id, Some(&Dismissal { mode, adjustment }))?;
    Ok(())
}

/// Wallets that currently have a visible (not dismissed) suggestion.
pub fn active_suggestions(store: &Store) -> Vec<(Wallet, RebalanceView)> {
    store
        .wallets()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| !w.archived && w.cash_target_pct.is_some())
        .filter_map(|w| {
            let v = rebalance_view(store, &w.id).ok()?;
            (v.suggestion.is_some() && !v.dismissed).then_some((w, v))
        })
        .collect()
}

// ---------------------------------------------------------------- DeFi

pub fn normalize_input_chains(chains: &[String]) -> CmdResult<Vec<String>> {
    let mut v: Vec<String> = chains
        .iter()
        .map(|c| c.trim().to_lowercase())
        .filter(|c| !c.is_empty())
        .collect();
    v.sort();
    v.dedup();
    if v.is_empty() {
        return Err(CoreError::validation("chains", "defi.chains_required").into());
    }
    for c in &v {
        if portfolio_defi::chain_id(c).is_none() {
            return Err(CmdError::new("defi.unsupported_chain", c.clone()));
        }
    }
    Ok(v)
}

/// Display name of a network slug ("arbitrum" → "Arbitrum").
pub fn chain_name(chain: &str) -> String {
    let mut c = chain.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => String::new(),
    }
}

/// Wallet transactions generated by an account's events (withdrawals to HOLD, supply outflows).
fn generated_txs(store: &Store, account_id: &str) -> CmdResult<Vec<String>> {
    let event_ids: BTreeSet<String> = store
        .defi_events(account_id)?
        .into_iter()
        .map(|e| e.id)
        .collect();
    Ok(store
        .transactions()?
        .into_iter()
        .filter(|t| {
            t.defi_event_id
                .as_ref()
                .is_some_and(|e| event_ids.contains(e))
        })
        .map(|t| t.id)
        .collect())
}

/// Reads what the address holds on the network before the account is saved: whether the
/// position is empty and whether there are earlier transactions (the app then asks whether to
/// classify them or to start from now).
pub async fn probe_defi_account(
    ctx: &Ctx,
    address: &str,
    chains: &[String],
) -> CmdResult<DefiProbe> {
    let aave = ctx.aave();
    let address = aave.resolve_address(address.trim()).await?;
    let chains = normalize_input_chains(chains)?;
    let snap = aave.fetch_snapshot("probe", &address, &chains).await?;
    let has_position = snap
        .supplies
        .iter()
        .chain(&snap.borrows)
        .any(|p| !p.amount.is_zero());
    // With a position, history is always read: no need to look.
    let has_history = !has_position && aave.has_history(&address, &chains).await?;
    Ok(DefiProbe {
        has_position,
        has_history,
    })
}

/// One Aave account reads one network. Several networks of the same address are several
/// accounts, each with its own history, capital and result.
pub async fn save_defi_account(ctx: &Ctx, input: DefiAccountInput) -> CmdResult<DefiAccount> {
    let raw = input.address.trim().to_string();
    let address = ctx.aave().resolve_address(&raw).await?;
    let ens = (!raw.starts_with("0x")).then(|| raw.clone());
    let chains = normalize_input_chains(&input.chains)?;
    if chains.len() != 1 {
        return Err(CoreError::validation("chains", "defi.one_chain").into());
    }
    let mut store = ctx.store();
    let existing = match &input.id {
        Some(id) => Some(store.defi_account(id)?),
        None => None,
    };
    if store.defi_accounts()?.iter().any(|a| {
        Some(&a.id) != input.id.as_ref()
            && a.address.eq_ignore_ascii_case(&address)
            && a.chains == chains
    }) {
        return Err(CoreError::validation("chains", "defi.duplicate_account").into());
    }
    // Another address or network is another position: what was read for the old one goes.
    let reset = existing
        .as_ref()
        .is_some_and(|e| !e.address.eq_ignore_ascii_case(&address) || e.chains != chains);
    let keep = existing.as_ref().filter(|_| !reset);
    let mut acc = DefiAccount {
        id: input.id.clone().unwrap_or_default(),
        protocol: existing
            .as_ref()
            .map(|e| e.protocol.clone())
            .unwrap_or_else(|| "aave-v3".into()),
        address,
        ens: ens.or_else(|| keep.and_then(|e| e.ens.clone())),
        label: if input.label.trim().is_empty() {
            "Aave V3".into()
        } else {
            input.label.trim().into()
        },
        chains,
        display_units: input
            .display_units
            .iter()
            .map(|u| u.trim().to_uppercase())
            .filter(|u| !u.is_empty())
            .collect(),
        last_synced_block: keep
            .map(|e| e.last_synced_block.clone())
            .unwrap_or_default(),
        last_synced_at: keep.and_then(|e| e.last_synced_at),
        // A kept account keeps its cutoff; a new or reset one gets it from the user's answer.
        history_start: match keep {
            Some(e) => e.history_start,
            None => input.skip_past_history.then(Utc::now),
        },
        target_leverage: existing.as_ref().and_then(|e| e.target_leverage),
        reserve_usd: existing.as_ref().and_then(|e| e.reserve_usd),
    };
    // Same address and network → same id on every device (Urutau Sync). Another address or
    // network is another account: the old one goes, with what was read for it.
    let old_id = acc.id.clone();
    if existing.is_none() || reset {
        acc.id = acc.deterministic_id();
    }
    let stale = if reset {
        generated_txs(&store, &old_id)?
    } else {
        vec![]
    };
    store.atomic(|s| {
        if reset {
            for t in &stale {
                s.delete_transaction(t)?;
            }
            s.clear_defi_account_data(&old_id)?;
        }
        if !old_id.is_empty() && old_id != acc.id {
            s.delete_defi_account(&old_id)?;
        }
        s.upsert_defi_account(&acc)
    })?;
    Ok(acc)
}

/// Highest target leverage accepted: past it the health factor sits too close to 1 to be useful.
const MAX_TARGET_LEVERAGE: i64 = 20;

/// Saves the leverage plan of an Aave account (target leverage and stablecoin reserve).
pub fn set_defi_leverage_plan(
    store: &Store,
    input: DefiLeveragePlanInput,
) -> CmdResult<DefiAccount> {
    if input
        .target_leverage
        .is_some_and(|l| l <= Decimal::ONE || l > Decimal::from(MAX_TARGET_LEVERAGE))
    {
        return Err(CoreError::validation("targetLeverage", "defi.target_leverage_range").into());
    }
    if input.reserve_usd.is_some_and(|r| r.is_sign_negative()) {
        return Err(CoreError::validation("reserveUsd", "defi.reserve_negative").into());
    }
    let mut acc = store.defi_account(&input.account_id)?;
    acc.target_leverage = input.target_leverage.map(|l| l.normalize());
    acc.reserve_usd = input
        .reserve_usd
        .filter(|r| !r.is_zero())
        .map(|r| r.normalize());
    store.upsert_defi_account(&acc)?;
    Ok(acc)
}

/// Before one network per account, an account could read several. Each extra network becomes
/// its own account (same address, label suffixed with the network), taking its events, borrow
/// rounds, part of the last snapshot and last block along. Returns the accounts created.
pub fn split_multichain_accounts(store: &mut Store) -> CmdResult<usize> {
    let mut created = 0;
    for acc in store.defi_accounts()? {
        if acc.chains.len() <= 1 {
            continue;
        }
        let events = store.defi_events(&acc.id)?;
        let rounds = store.borrow_rounds(&acc.id)?;
        let snap = store.defi_snapshot(&acc.id)?;
        let part = |id: &str, chain: &str| DefiAccount {
            id: id.into(),
            label: format!("{} · {}", acc.label, chain_name(chain)),
            chains: vec![chain.into()],
            last_synced_block: acc
                .last_synced_block
                .iter()
                .filter(|(k, _)| k.as_str() == chain)
                .map(|(k, v)| (k.clone(), *v))
                .collect(),
            ..acc.clone()
        };
        let snap_part = |id: &str, chain: &str| {
            snap.as_ref().map(|sn| DefiSnapshot {
                account_id: id.into(),
                supplies: sn
                    .supplies
                    .iter()
                    .filter(|p| p.chain == chain)
                    .cloned()
                    .collect(),
                borrows: sn
                    .borrows
                    .iter()
                    .filter(|p| p.chain == chain)
                    .cloned()
                    .collect(),
                markets: sn
                    .markets
                    .iter()
                    .filter(|m| m.chain == chain)
                    .cloned()
                    .collect(),
                blocks: sn
                    .blocks
                    .iter()
                    .filter(|(k, _)| k.as_str() == chain)
                    .map(|(k, v)| (k.clone(), *v))
                    .collect(),
                fetched_at: sn.fetched_at,
                source: sn.source.clone(),
            })
        };
        let chain_of: HashMap<&str, &str> = events
            .iter()
            .map(|e| (e.id.as_str(), e.chain.as_str()))
            .collect();
        let mut accounts = vec![part(&acc.id, &acc.chains[0])];
        let mut snaps: Vec<DefiSnapshot> = snap_part(&acc.id, &acc.chains[0]).into_iter().collect();
        let mut moved_events = vec![];
        let mut moved_rounds = vec![];
        for chain in &acc.chains[1..] {
            let id = new_id();
            accounts.push(part(&id, chain));
            snaps.extend(snap_part(&id, chain));
            for e in events.iter().filter(|e| &e.chain == chain) {
                moved_events.push(DefiEvent {
                    account_id: id.clone(),
                    ..e.clone()
                });
            }
            // A round goes along when all its events are on this network.
            for r in rounds.iter().filter(|r| {
                !r.event_ids.is_empty()
                    && r.event_ids
                        .iter()
                        .all(|e| chain_of.get(e.as_str()) == Some(&chain.as_str()))
            }) {
                moved_rounds.push(BorrowRound {
                    account_id: id.clone(),
                    ..r.clone()
                });
            }
        }
        store.atomic(|s| {
            for a in &accounts {
                s.upsert_defi_account(a)?;
            }
            for e in &moved_events {
                s.move_defi_event(e)?;
            }
            for r in &moved_rounds {
                s.move_borrow_round(r)?;
            }
            for sn in &snaps {
                s.save_defi_snapshot(sn)?;
            }
            Ok(())
        })?;
        // Capital and results are now per network: rebuild the wallet entries of each part.
        for a in &accounts {
            sync_hold_entries(store, &a.id)?;
        }
        created += accounts.len() - 1;
    }
    Ok(created)
}

/// Where a sync starts reading history: one day before the last sync (overlap is deduplicated
/// by natural key), never before the cutoff the user chose when adding the account.
pub fn history_since(acc: &DefiAccount) -> Option<DateTime<Utc>> {
    match (
        acc.last_synced_at.map(|t| t - Duration::days(1)),
        acc.history_start,
    ) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// Reads the on-chain position and new history events. Existing classifications are kept.
pub async fn sync_defi(ctx: &Ctx, account_id: &str) -> SyncResult {
    let mut result = SyncResult {
        new_events: 0,
        snapshot_at: None,
        source: None,
        blocks: Default::default(),
        error_code: None,
        error_message: None,
    };
    let acc = match ctx.store().defi_account(account_id) {
        Ok(a) => a,
        Err(e) => {
            result.error_code = Some("not_found".into());
            result.error_message = Some(e.to_string());
            return result;
        }
    };
    let aave = ctx.aave();
    match aave
        .fetch_snapshot(&acc.id, &acc.address, &acc.chains)
        .await
    {
        Ok(snap) => {
            result.snapshot_at = Some(snap.fetched_at);
            result.source = Some(snap.source.clone());
            result.blocks = snap.blocks.clone();
            let _ = ctx.store().save_defi_snapshot(&snap);
        }
        Err(e) => {
            // Failure never erases the cached snapshot nor classifications.
            result.error_code = Some(e.code().into());
            result.error_message = Some(e.to_string());
        }
    }
    let since = history_since(&acc);
    match aave
        .fetch_history(&acc.id, &acc.address, &acc.chains, since)
        .await
    {
        Ok(events) => {
            let added = ctx.store().merge_synced_events(&events).unwrap_or(0);
            result.new_events = added;
        }
        Err(e) => {
            if result.error_code.is_none() {
                result.error_code = Some(e.code().into());
                result.error_message = Some(e.to_string());
            }
        }
    }
    if result.error_code.is_none() {
        let store = ctx.store();
        if let Ok(mut a) = store.defi_account(account_id) {
            a.last_synced_at = Some(Utc::now());
            for (k, v) in &result.blocks {
                a.last_synced_block.insert(k.clone(), *v);
            }
            let _ = store.upsert_defi_account(&a);
        }
    }
    let _ = sync_hold_entries(&mut ctx.store(), account_id);
    result
}

/// USD value of an on-chain reserve at the oracle (Chainlink) price, so a stablecoin depeg
/// shows; a stablecoin without an oracle price is taken at 1 USD.
pub fn reserve_usd(p: &ReservePosition) -> Decimal {
    if p.usd.is_zero() && usd_stable(&p.asset) {
        p.amount
    } else {
        p.usd
    }
}

/// USD-pegged stablecoin: 1 USD is its fallback price when there is no quote.
fn usd_stable(symbol: &str) -> bool {
    portfolio_core::currency::stablecoin_peg(&normalize_symbol(symbol)) == Some("USD")
        || portfolio_core::currency::stablecoin_peg(symbol) == Some("USD")
}

/// Fills `valueUsdAtDate` of events without it from the price history (stablecoins included;
/// one without a coin or history is taken at 1 USD).
/// Slow on the first sync (rate limits), so it runs in the background. Returns how many were filled.
pub async fn backfill_event_prices(ctx: &Ctx, account_id: &str) -> u32 {
    let events: Vec<DefiEvent> = ctx.store().defi_events(account_id).unwrap_or_default();
    let mut filled = 0;
    for mut e in events.into_iter().filter(|e| {
        e.value_usd_at_date.is_none() && !e.ignored && e.event_type != DefiEventType::Adjustment
    }) {
        let coin = coin_for_symbol(&ctx.store(), &e.asset);
        let price = match coin {
            Some(c) => {
                let sym = normalize_symbol(&e.asset);
                history_usd(ctx, &c, Some(&sym), e.date.date_naive()).await
            }
            None => usd_stable(&e.asset).then_some(Decimal::ONE),
        };
        if let Some(p) = price {
            e.value_usd_at_date = Some((p * e.amount.abs()).round_dp(8));
            if ctx.store().upsert_defi_event(&e).is_ok() {
                filled += 1;
            }
        }
    }
    if filled > 0 {
        let _ = sync_hold_entries(&mut ctx.store(), account_id);
    }
    filled
}

/// USD prices for the capital engine: snapshot prices, quotes and the history cache.
pub fn price_table(
    store: &Store,
    events: &[DefiEvent],
    snapshot: Option<&DefiSnapshot>,
    units: &[String],
) -> PriceTable {
    let mut t = PriceTable::default();
    let quotes = store.quotes().unwrap_or_default();
    let fx = store.fx().unwrap_or_default();
    let mut symbols: BTreeSet<String> = events.iter().map(|e| normalize_symbol(&e.asset)).collect();
    symbols.extend(units.iter().map(|u| normalize_symbol(u)));
    for s in &symbols {
        if let Some(q) = coin_for_symbol(store, s).and_then(|c| quotes.get(&c).cloned()) {
            if let Some(p) = q.prices.get("usd") {
                t.set_now(s, *p);
            }
        }
        if is_fiat(s) {
            if let Some(r) = fx.rate(s, "USD") {
                t.set_now(s, r);
            }
        }
    }
    if let Some(snap) = snapshot {
        // On-chain (Chainlink) prices win for the position's own assets.
        for p in snap.supplies.iter().chain(&snap.borrows) {
            if !p.usd_per_token.is_zero() {
                t.set_now(&p.asset, p.usd_per_token);
            }
        }
    }
    // Stablecoins at parity only where no quote, oracle or history gave a price.
    let stables: BTreeSet<String> = symbols
        .iter()
        .cloned()
        .chain(snapshot.into_iter().flat_map(|s| {
            s.supplies
                .iter()
                .chain(&s.borrows)
                .map(|p| normalize_symbol(&p.asset))
        }))
        .filter(|s| usd_stable(s))
        .collect();
    for s in &stables {
        if !t.now.contains_key(s) {
            t.set_now(s, Decimal::ONE);
        }
        for e in events {
            t.set_at(s, e.date, Decimal::ONE);
        }
    }
    for e in events {
        let s = normalize_symbol(&e.asset);
        if let Some(p) = e.price_usd_at_date() {
            t.set_at(&s, e.date, p);
        }
        // Basket prices at every event date, from the history cache.
        for b in &symbols {
            if let Some(c) = coin_for_symbol(store, b) {
                if let Ok(Some(p)) = store.price_at(&c, e.date.date_naive()) {
                    t.set_at(b, e.date, p);
                }
            } else if usd_stable(b) {
                t.set_at(b, e.date, Decimal::ONE);
            }
        }
    }
    t
}

pub fn defi_position(store: &Store, account_id: &str) -> CmdResult<DefiPositionView> {
    let account = store.defi_account(account_id)?;
    let settings = store.settings()?;
    let snapshot = store.defi_snapshot(account_id)?;
    let events = store.defi_events(account_id)?;
    let units = if account.display_units.is_empty() {
        settings.display_units.clone()
    } else {
        account.display_units.clone()
    };
    let prices = price_table(store, &events, snapshot.as_ref(), &units);
    let (coll, debt) = snapshot
        .as_ref()
        .map(|s| {
            (
                s.supplies.iter().map(reserve_usd).sum::<Decimal>(),
                s.borrows.iter().map(reserve_usd).sum::<Decimal>(),
            )
        })
        .unwrap_or_default();
    let report = capital_report(&events, coll, debt, &units, &prices);
    let on_chain: Vec<OnChainBalance> = snapshot
        .as_ref()
        .map(|s| {
            s.supplies
                .iter()
                .map(|p| (p, false))
                .chain(s.borrows.iter().map(|p| (p, true)))
                .map(|(p, is_debt)| OnChainBalance {
                    chain: p.chain.clone(),
                    asset: p.asset.clone(),
                    amount: p.amount,
                    is_debt,
                })
                .collect()
        })
        .unwrap_or_default();
    let reconciliation = if snapshot.is_some() {
        reconcile(&events, &on_chain)
    } else {
        vec![]
    };
    let min_hf = snapshot.as_ref().and_then(|s| s.min_health_factor());
    Ok(DefiPositionView {
        health_factor_alert: min_hf.is_some_and(|h| h < settings.health_factor_alert),
        min_health_factor: min_hf,
        rounds: store.borrow_rounds(account_id)?,
        account,
        snapshot,
        report,
        events,
        reconciliation,
    })
}

pub fn classify_event(store: &mut Store, input: ClassifyInput) -> CmdResult<DefiEvent> {
    let mut e = store.defi_event(&input.event_id)?;
    if !Classification::allowed(e.event_type, input.classification) {
        return Err(CoreError::validation("classification", "defi.invalid_classification").into());
    }
    let reason = input.reason.filter(|r| !r.trim().is_empty());
    if input.classification == Classification::Expense && reason.is_none() {
        return Err(CoreError::validation("reason", "defi.reason_required").into());
    }
    if let Some(w) = &input.destination_wallet_id {
        if e.event_type != DefiEventType::Withdraw {
            return Err(CoreError::validation(
                "destinationWalletId",
                "defi.destination_only_withdraw",
            )
            .into());
        }
        store.wallet(w)?;
    }
    // The source wallet only makes sense for a supply marked as own capital.
    let source_wallet_id = input
        .source_wallet_id
        .filter(|_| input.classification == Classification::OwnCapital);
    let source_amount = input.source_amount.filter(|_| source_wallet_id.is_some());
    if source_amount.is_some_and(|a| a < e.amount) {
        return Err(CoreError::validation("sourceAmount", "defi.source_amount_below").into());
    }
    if let Some(w) = &source_wallet_id {
        if e.event_type != DefiEventType::Supply {
            return Err(CoreError::validation("sourceWalletId", "defi.source_only_supply").into());
        }
        let asset = source_asset(store, w, &e.asset)?.ok_or_else(|| {
            CmdError::from(CoreError::validation(
                "sourceWalletId",
                "defi.source_asset_missing",
            ))
        })?;
        // Balance without this supply's own outflow (re-marking must not count it twice).
        let txs: Vec<Transaction> = store
            .transactions_of(&asset.id)?
            .into_iter()
            .filter(|t| t.defi_event_id.as_deref() != Some(e.id.as_str()))
            .collect();
        let base = store.settings()?.base_currency;
        let pos = compute_position(&txs, &asset.symbol, &base, &store.fx()?);
        if source_amount.unwrap_or(e.amount) > pos.quantity {
            return Err(CoreError::validation("sourceWalletId", "defi.source_insufficient").into());
        }
    }
    e.classification = input.classification;
    e.reason = reason.clone();
    e.note = input.note.filter(|n| !n.trim().is_empty());
    e.reviewed = true;
    if e.event_type == DefiEventType::Withdraw {
        e.destination_wallet_id = input.destination_wallet_id;
    }
    if e.event_type == DefiEventType::Supply {
        e.source_wallet_id = source_wallet_id;
        e.source_amount = source_amount;
    }
    let account_id = e.account_id.clone();
    store.atomic(|s| {
        if e.event_type == DefiEventType::Borrow {
            // One borrow round per classified borrow (RF7.5).
            let kind = if e.classification == Classification::Expense {
                BorrowKind::Expense
            } else {
                BorrowKind::Leverage
            };
            let round_id = e.borrow_round_id.clone().unwrap_or_else(new_id);
            let mut round = s
                .borrow_rounds(&account_id)?
                .into_iter()
                .find(|r| r.id == round_id)
                .unwrap_or(BorrowRound {
                    id: round_id.clone(),
                    account_id: account_id.clone(),
                    kind,
                    reason: String::new(),
                    note: None,
                    event_ids: vec![e.id.clone()],
                    linked_transaction_ids: vec![],
                });
            round.kind = kind;
            round.reason = reason.clone().unwrap_or_default();
            round.note = e.note.clone();
            if !round.event_ids.contains(&e.id) {
                round.event_ids.push(e.id.clone());
            }
            s.upsert_borrow_round(&round)?;
            e.borrow_round_id = Some(round_id);
        }
        s.upsert_defi_event(&e)?;
        Ok(())
    })?;
    // Own capital changed → recompute HOLD entries of every withdrawal (immediate recalculation).
    sync_hold_entries(store, &account_id)?;
    Ok(store.defi_event(&e.id)?)
}

/// Asset of a wallet that holds the coin of an Aave reserve (WBTC → the wallet's BTC).
fn source_asset(store: &Store, wallet_id: &str, reserve: &str) -> CmdResult<Option<Asset>> {
    store.wallet(wallet_id)?;
    let symbol = normalize_symbol(reserve);
    let coin = coin_for_symbol(store, reserve);
    Ok(store.assets_of(wallet_id)?.into_iter().find(|a| {
        a.kind != AssetKind::Fiat
            && (coin.is_some() && a.coin_id == coin || a.symbol.eq_ignore_ascii_case(&symbol))
    }))
}

/// Rebuilds the wallet entries generated by Aave events: the destination-wallet entries of
/// withdrawals ("capital recovered" / "realized profit"), priced at the asset quote at withdrawal
/// time (RF7.6), and the source-wallet outflows of own-capital supplies, at average cost.
pub fn sync_hold_entries(store: &mut Store, account_id: &str) -> CmdResult<()> {
    let view = defi_position(store, account_id)?;
    let splits: HashMap<&str, &portfolio_core::defi::WithdrawalSplit> = view
        .report
        .splits
        .iter()
        .map(|s| (s.event_id.as_str(), s))
        .collect();
    let all_txs = store.transactions()?;
    let event_ids: BTreeSet<&str> = view.events.iter().map(|e| e.id.as_str()).collect();
    let stale: Vec<String> = all_txs
        .iter()
        .filter(|t| {
            t.defi_event_id
                .as_deref()
                .is_some_and(|id| event_ids.contains(id))
        })
        .map(|t| t.id.clone())
        .collect();
    let mut new_txs = vec![];
    let base = store.settings()?.base_currency;
    let fx = store.fx()?;
    for e in view.events.iter().filter(|e| {
        !e.ignored
            && e.event_type == DefiEventType::Supply
            && e.classification == Classification::OwnCapital
    }) {
        let Some(wallet_id) = &e.source_wallet_id else {
            continue;
        };
        // The wallet or its asset may have been removed since: nothing to take out then.
        let Some(asset) = source_asset(store, wallet_id, &e.asset).ok().flatten() else {
            continue;
        };
        let kept: Vec<Transaction> = all_txs
            .iter()
            .filter(|t| t.asset_id == asset.id && !stale.contains(&t.id))
            .cloned()
            .collect();
        let pos = compute_position(&kept, &asset.symbol, &base, &fx);
        // What left the wallet beyond the supply was a fee, paid in the same asset.
        let fee = e
            .source_amount
            .map(|a| a - e.amount)
            .filter(|f| *f > Decimal::ZERO);
        new_txs.push(Transaction {
            id: format!("{}-out", e.id),
            asset_id: asset.id.clone(),
            tx_type: TxType::TransferOut,
            quantity: e.amount,
            unit_price: Some(pos.avg_cost),
            price_source: PriceSource::User,
            price_currency: base.clone(),
            fee: fee.unwrap_or(Decimal::ZERO),
            fee_currency: fee.map(|_| asset.symbol.clone()),
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: Some(TxOrigin::AaveSupply),
            defi_event_id: Some(e.id.clone()),
            date: e.date,
            note: Some(format!("Aave V3 {} {}", e.chain, e.tx_hash)),
        });
    }
    for e in view
        .events
        .iter()
        .filter(|e| !e.ignored && e.event_type == DefiEventType::Withdraw)
    {
        let Some(wallet_id) = &e.destination_wallet_id else {
            continue;
        };
        let unit_usd = e.price_usd_at_date().or_else(|| {
            view.snapshot.as_ref().and_then(|s| {
                s.supplies
                    .iter()
                    .find(|p| p.asset.eq_ignore_ascii_case(&e.asset))
                    .map(|p| p.usd_per_token)
            })
        });
        let (recovered, profit) = match splits.get(e.id.as_str()) {
            Some(s) => (s.recovered_amount, s.profit_amount),
            // No own capital marked: the whole withdrawal is capital recovered (nothing to compare with).
            None => (e.amount, Decimal::ZERO),
        };
        let symbol = normalize_symbol(&e.asset);
        let asset = add_asset(
            store,
            AssetInput {
                wallet_id: wallet_id.clone(),
                kind: AssetKind::Crypto,
                coin_id: coin_for_symbol(store, &e.asset),
                symbol: symbol.clone(),
                name: symbol.clone(),
                image: None,
                manual_price: None,
                manual_price_currency: None,
            },
        )
        .or_else(|_| {
            add_asset(
                store,
                AssetInput {
                    wallet_id: wallet_id.clone(),
                    kind: AssetKind::Manual,
                    coin_id: None,
                    symbol: symbol.clone(),
                    name: symbol.clone(),
                    image: None,
                    manual_price: unit_usd,
                    manual_price_currency: Some("USD".into()),
                },
            )
        })?;
        for (qty, origin, idx) in [
            (recovered, TxOrigin::CapitalRecovered, 0u8),
            (profit, TxOrigin::RealizedProfit, 1u8),
        ] {
            if qty <= Decimal::ZERO {
                continue;
            }
            new_txs.push(Transaction {
                id: format!("{}-{}", e.id, idx),
                asset_id: asset.id.clone(),
                tx_type: TxType::TransferIn,
                quantity: qty,
                unit_price: unit_usd,
                price_source: if e.value_usd_at_date.is_some() {
                    PriceSource::User
                } else {
                    PriceSource::MarketEstimate
                },
                price_currency: "USD".into(),
                fee: Decimal::ZERO,
                fee_currency: None,
                funding_source: FundingSource::Own,
                borrow_round_id: None,
                transfer_id: None,
                swap_id: None,
                origin: Some(origin),
                defi_event_id: Some(e.id.clone()),
                date: e.date,
                note: Some(format!("Aave V3 {} {}", e.chain, e.tx_hash)),
            });
        }
    }
    store.atomic(|s| {
        for id in &stale {
            s.delete_transaction(id)?;
        }
        for t in &new_txs {
            s.upsert_transaction(t)?;
        }
        Ok(())
    })?;
    Ok(())
}

pub fn new_deposits(store: &Store) -> CmdResult<Vec<DefiEvent>> {
    Ok(store
        .all_defi_events()?
        .into_iter()
        .filter(|e| {
            !e.reviewed
                && !e.ignored
                && matches!(e.event_type, DefiEventType::Supply | DefiEventType::Borrow)
        })
        .collect())
}

/// Drops events from the history (`ignored = true`) or brings them back, then rebuilds the
/// wallet entries of every account touched. Returns how many events changed.
pub fn set_events_ignored(
    store: &mut Store,
    event_ids: &[String],
    ignored: bool,
) -> CmdResult<u32> {
    let mut changed = vec![];
    for id in event_ids {
        let mut e = store.defi_event(id)?;
        if e.ignored != ignored {
            e.ignored = ignored;
            changed.push(e);
        }
    }
    store.atomic(|s| {
        for e in &changed {
            s.upsert_defi_event(e)?;
        }
        Ok(())
    })?;
    let accounts: BTreeSet<&str> = changed.iter().map(|e| e.account_id.as_str()).collect();
    for a in accounts {
        sync_hold_entries(store, a)?;
    }
    Ok(changed.len() as u32)
}

pub fn project_withdraw(
    store: &Store,
    input: &ProjectWithdrawInput,
) -> CmdResult<ProjectWithdrawResult> {
    let settings = store.settings()?;
    let snap = store
        .defi_snapshot(&input.account_id)?
        .ok_or_else(|| CmdError::new("defi.no_snapshot", "sync first"))?;
    let market = snap
        .supplies
        .iter()
        .find(|p| p.chain == input.chain && p.asset.eq_ignore_ascii_case(&input.asset))
        .map(|p| (p.market.clone(), p.usd_per_token));
    let (market_addr, price) =
        market.ok_or_else(|| CmdError::new("defi.asset_not_supplied", input.asset.clone()))?;
    let state = snap
        .markets
        .iter()
        .find(|m| m.chain == input.chain && m.market.eq_ignore_ascii_case(&market_addr))
        .ok_or_else(|| CmdError::new("defi.no_snapshot", "market state missing"))?;
    let projected = portfolio_core::defi::projected_health_factor(
        state.total_collateral_usd,
        state.total_debt_usd,
        state.liquidation_threshold,
        input.amount * price,
        None,
    );
    Ok(ProjectWithdrawResult {
        current: state.health_factor,
        below_alert: projected.is_some_and(|h| h < settings.health_factor_alert),
        projected,
    })
}

pub fn create_adjustment(
    store: &Store,
    account_id: &str,
    line: &ReconciliationLine,
) -> CmdResult<DefiEvent> {
    store.defi_account(account_id)?;
    let e = DefiEvent {
        id: new_id(),
        account_id: account_id.into(),
        chain: line.chain.clone(),
        market: String::new(),
        tx_hash: format!("{}{}", portfolio_core::defi::ADJUSTMENT_TX_PREFIX, new_id()),
        log_index: 0,
        event_type: DefiEventType::Adjustment,
        asset: line.asset.clone(),
        asset_address: None,
        amount: line.difference,
        value_usd_at_date: None,
        debt_asset: None,
        debt_amount: None,
        is_debt: line.is_debt,
        date: Utc::now(),
        classification: Classification::Ignored,
        reviewed: true,
        reason: None,
        note: Some(if line.is_interest {
            "juros acumulados".into()
        } else {
            "ajuste de reconciliação".into()
        }),
        borrow_round_id: None,
        destination_wallet_id: None,
        source_wallet_id: None,
        source_amount: None,
        ignored: false,
    };
    store.upsert_defi_event(&e)?;
    Ok(e)
}

// ---------------------------------------------------------------- state

pub fn app_state(ctx: &Ctx) -> CmdResult<AppState> {
    let store = ctx.store();
    Ok(AppState {
        settings: store.settings()?,
        wallets: store.wallets()?,
        assets: store.assets()?,
        defi_accounts: store.defi_accounts()?,
        last_quote_at: store.get_kv("last_quote_at")?,
        catalog_size: store.catalog_size()?,
        new_deposits: new_deposits(&store)?.len() as u32,
        app_version: ctx.version.clone(),
        app_commit: env!("APP_COMMIT").to_string(),
        app_build_date: env!("APP_BUILD_DATE").to_string(),
    })
}

/// Compact money for the tray title, e.g. "R$ 1,23 mi" / "$1.2M".
pub fn compact_money(v: Decimal, currency: &str, lang: &str) -> String {
    use rust_decimal::prelude::ToPrimitive;
    let f = v.to_f64().unwrap_or(0.0); // display only
    let (n, suffix_pt, suffix_en) = if f.abs() >= 1e9 {
        (f / 1e9, " bi", "B")
    } else if f.abs() >= 1e6 {
        (f / 1e6, " mi", "M")
    } else if f.abs() >= 1e3 {
        (f / 1e3, " mil", "K")
    } else {
        (f, "", "")
    };
    let sym = match currency {
        "BRL" => "R$ ",
        "USD" => "$",
        "EUR" => "€",
        "GBP" => "£",
        _ => "",
    };
    if lang.starts_with("pt") {
        format!("{sym}{}{suffix_pt}", format!("{n:.2}").replace('.', ","))
    } else {
        format!("{sym}{n:.2}{suffix_en}")
    }
}

#[cfg(test)]
mod tests;

/// How long the latest candles are reused before asking again: Binance has no monthly quota;
/// CoinGecko does and only publishes closed candles.
fn candles_ttl(source: &str) -> std::time::Duration {
    std::time::Duration::from_secs(if source == "binance" { 50 } else { 15 * 60 })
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

/// Candles for the asset chart, in USD or converted to the base currency with today's FX.
/// Order: fresh cache → Binance (by symbol) → CoinGecko (by id, fixed intervals and no older
/// pages) → last cached series. `before` asks for older candles and only applies to a series
/// that came from Binance (`has_more`).
pub async fn candles(
    ctx: &Ctx,
    coin_id: &str,
    symbol: Option<&str>,
    interval: CandleInterval,
    before: Option<chrono::DateTime<Utc>>,
    in_base: bool,
) -> CmdResult<CandleSeries> {
    let mut series = candles_usd(ctx, coin_id, symbol, interval, before).await?;
    if in_base {
        let base = ctx.store().settings()?.base_currency;
        let fx = ctx.store().fx().unwrap_or_default();
        // Without FX the series stays in USD, and says so.
        if let Some(rate) = fx.rate("USD", &base) {
            for c in &mut series.candles {
                c.open *= rate;
                c.high *= rate;
                c.low *= rate;
                c.close *= rate;
            }
            series.currency = base;
        }
    }
    Ok(series)
}

async fn candles_usd(
    ctx: &Ctx,
    coin_id: &str,
    symbol: Option<&str>,
    interval: CandleInterval,
    before: Option<chrono::DateTime<Utc>>,
) -> CmdResult<CandleSeries> {
    use portfolio_quotes::{Binance, CoinGecko};
    // An interval chosen on a coin from the other source (30m, 4D) becomes the closest one here.
    let on_binance = closest_interval(interval, Binance::INTERVALS);
    let from_binance = |candles: Vec<Candle>| CandleSeries {
        has_more: candles.len() >= Binance::CANDLES_PAGE,
        candles,
        interval: on_binance,
        intervals: Binance::INTERVALS.to_vec(),
        currency: "USD".into(),
        source: "binance".into(),
    };
    let symbol = symbol.filter(|s| !s.is_empty());
    if before.is_some() {
        let sym = symbol.ok_or_else(|| CmdError::new("chart.unavailable", "no symbol"))?;
        return Ok(from_binance(
            Binance::new().candles_usd(sym, on_binance, before).await?,
        ));
    }

    let key = (coin_id.to_string(), interval);
    let cached = ctx.candles.lock().unwrap().get(&key).cloned();
    if let Some((at, s)) = &cached {
        if at.elapsed() < candles_ttl(&s.source) {
            return Ok(s.clone());
        }
    }
    let save = |s: CandleSeries| {
        let entry = (std::time::Instant::now(), s.clone());
        ctx.candles.lock().unwrap().insert(key.clone(), entry);
        s
    };
    if let Some(sym) = symbol {
        if let Ok(c) = Binance::new().candles_usd(sym, on_binance, None).await {
            if c.len() > 1 && same_coin(&ctx.store(), coin_id, c.last().map(|c| c.close)) {
                return Ok(save(from_binance(c)));
            }
        }
    }
    let closest = closest_interval(interval, CoinGecko::INTERVALS);
    let result = ctx.history.provider().candles_usd(coin_id, closest).await;
    let error = match result {
        Ok(candles) if candles.len() > 1 => {
            return Ok(save(CandleSeries {
                candles,
                interval: closest,
                intervals: CoinGecko::INTERVALS.to_vec(),
                currency: "USD".into(),
                source: "coingecko".into(),
                has_more: false,
            }))
        }
        Ok(_) => CmdError::new("chart.unavailable", "chart unavailable"),
        Err(e) => e.into(),
    };
    cached.map(|(_, s)| s).ok_or(error)
}
