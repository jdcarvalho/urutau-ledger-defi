//! Tauri commands: the only entry point of the UI (see ui/src/api.ts).

use std::path::PathBuf;

use chrono::{DateTime, Utc};
use portfolio_core::api::*;
use portfolio_core::cost::{BuySimulation, PositionStats};
use portfolio_core::defi::{DefiAccount, DefiEvent, ReconciliationLine};
use portfolio_core::model::{Asset, Transaction, Wallet};
use portfolio_core::portfolio::PortfolioView;
use portfolio_core::quote::CatalogCoin;
use portfolio_core::settings::Settings;
use tauri::{AppHandle, Emitter, State};

use crate::boot::{self, Boot};
use crate::db_crypt;
use crate::services as svc;
use crate::state::{CmdError, CmdResult, Ctx};
use crate::{db_location, secrets, tray};

fn changed(app: &AppHandle) {
    tray::update(app);
}

// ---------- state ----------

#[tauri::command]
pub fn get_state(ctx: State<'_, Ctx>) -> CmdResult<AppState> {
    svc::app_state(&ctx)
}

#[tauri::command]
pub fn get_portfolio_view(
    ctx: State<'_, Ctx>,
    wallet_id: Option<String>,
) -> CmdResult<PortfolioView> {
    svc::portfolio_view(&ctx.store(), wallet_id.as_deref())
}

// ---------- updates ----------

/// Newer published release than this app, if any. Automatic checks (`force = false`) respect the
/// "check for updates" preference and reuse the last answer for a few hours.
#[tauri::command]
pub async fn check_for_update(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    force: bool,
) -> CmdResult<Option<portfolio_core::update::UpdateInfo>> {
    if !force && !ctx.store().settings()?.check_updates {
        return Ok(None);
    }
    let current = app.package_info().version.to_string();
    let info = crate::updates::check(&current, force)
        .await
        .map_err(|e| CmdError::new("update_check_failed", e))?;
    let supported = crate::updates::self_update_supported();
    Ok(info.map(|mut i| {
        i.can_install &= supported;
        i
    }))
}

/// Downloads, verifies and installs the newer release, then restarts the app. Only runs when the
/// person clicks "Update now"; progress arrives as `update-progress` events.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> CmdResult<()> {
    crate::updates::install(&app)
        .await
        .map_err(|e| CmdError::new("update_install_failed", e))?;
    app.restart()
}

/// Opens one of the project's pages (release notes, download page) in the default browser.
#[tauri::command]
pub fn open_external(app: AppHandle, url: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    if !crate::updates::is_allowed_url(&url) {
        return Err(CmdError::new("url_not_allowed", url));
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CmdError::new("open_failed", e.to_string()))
}

/// Fatal UI errors are written to the app log (stderr) for diagnosis.
#[tauri::command]
pub fn log_ui_error(message: String) {
    eprintln!("[ui] {message}");
}

#[tauri::command]
pub fn take_pending_file(boot: State<'_, Boot>) -> Option<String> {
    boot.pending_file.lock().unwrap().take()
}

// ---------- wallets ----------

#[tauri::command]
pub fn create_wallet(app: AppHandle, ctx: State<'_, Ctx>, input: WalletInput) -> CmdResult<Wallet> {
    let w = svc::create_wallet(&ctx.store(), input)?;
    changed(&app);
    Ok(w)
}

#[tauri::command]
pub fn update_wallet(app: AppHandle, ctx: State<'_, Ctx>, wallet: Wallet) -> CmdResult<Wallet> {
    wallet.validate()?;
    let store = ctx.store();
    let existing = store.wallet(&wallet.id)?;
    let assets: Vec<String> = store
        .assets_of(&wallet.id)?
        .into_iter()
        .map(|a| a.id)
        .collect();
    let mut w = wallet;
    w.created_at = existing.created_at;
    w.cash_asset_ids.retain(|id| assets.contains(id));
    store.upsert_wallet(&w)?;
    // New target/band: forget dismissed suggestions.
    if existing.cash_target_pct != w.cash_target_pct
        || existing.rebalance_band_pct != w.rebalance_band_pct
    {
        store.set_rebalance_state::<svc::Dismissal>(&w.id, None)?;
    }
    drop(store);
    changed(&app);
    Ok(w)
}

#[tauri::command]
pub fn delete_wallet(app: AppHandle, ctx: State<'_, Ctx>, id: String) -> CmdResult<()> {
    ctx.store().delete_wallet(&id)?;
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn reorder_wallets(ctx: State<'_, Ctx>, ids: Vec<String>) -> CmdResult<()> {
    let mut store = ctx.store();
    store.atomic(|s| {
        for (i, id) in ids.iter().enumerate() {
            let mut w = s.wallet(id)?;
            w.order = i as i32;
            s.upsert_wallet(&w)?;
        }
        Ok(())
    })?;
    Ok(())
}

// ---------- assets & transactions ----------

#[tauri::command]
pub fn add_asset(ctx: State<'_, Ctx>, input: AssetInput) -> CmdResult<Asset> {
    svc::add_asset(&ctx.store(), input)
}

#[tauri::command]
pub fn update_asset(app: AppHandle, ctx: State<'_, Ctx>, asset: Asset) -> CmdResult<Asset> {
    asset.validate()?;
    let store = ctx.store();
    let existing = store.asset(&asset.id)?;
    let mut a = asset;
    a.wallet_id = existing.wallet_id; // moving assets is done with transfers
    store.upsert_asset(&a)?;
    drop(store);
    changed(&app);
    Ok(a)
}

#[tauri::command]
pub fn delete_asset(app: AppHandle, ctx: State<'_, Ctx>, id: String) -> CmdResult<()> {
    let store = ctx.store();
    let a = store.asset(&id)?;
    let mut w = store.wallet(&a.wallet_id)?;
    w.cash_asset_ids.retain(|c| c != &id);
    store.upsert_wallet(&w)?;
    store.delete_asset(&id)?;
    drop(store);
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn list_transactions(
    ctx: State<'_, Ctx>,
    asset_ids: Vec<String>,
) -> CmdResult<Vec<Transaction>> {
    let store = ctx.store();
    let mut out = vec![];
    for id in asset_ids {
        out.extend(store.transactions_of(&id)?);
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.date));
    Ok(out)
}

#[tauri::command]
pub async fn save_transaction(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    input: TransactionInput,
) -> CmdResult<Transaction> {
    let t = svc::save_transaction(&ctx, input).await?;
    changed(&app);
    Ok(t)
}

/// Fetches a quote for a coin right away (used when a coin is picked in the transaction form).
#[tauri::command]
pub async fn fetch_quote(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    coin_id: String,
    symbol: String,
) -> CmdResult<bool> {
    let ok = svc::ensure_quote(&ctx, &coin_id, &symbol).await?;
    changed(&app);
    Ok(ok)
}

#[tauri::command]
pub fn delete_transaction(app: AppHandle, ctx: State<'_, Ctx>, id: String) -> CmdResult<()> {
    svc::delete_transaction(&mut ctx.store(), &id)?;
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn transfer(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    input: TransferInput,
) -> CmdResult<Vec<Transaction>> {
    let r = svc::transfer(&mut ctx.store(), input)?;
    changed(&app);
    Ok(r)
}

#[tauri::command]
pub fn swap(app: AppHandle, ctx: State<'_, Ctx>, input: SwapInput) -> CmdResult<Vec<Transaction>> {
    let r = svc::swap(&mut ctx.store(), input)?;
    changed(&app);
    Ok(r)
}

#[tauri::command]
pub async fn price_quote(
    ctx: State<'_, Ctx>,
    query: PriceQuery,
) -> CmdResult<Option<rust_decimal::Decimal>> {
    svc::price_quote(&ctx, query).await
}

/// Brazilian income tax report for a year.
#[tauri::command]
pub async fn tax_report_br(
    ctx: State<'_, Ctx>,
    year: i32,
) -> CmdResult<portfolio_core::tax_br::TaxReportBr> {
    svc::tax_br::tax_report_br(&ctx, year).await
}

/// Writes the tax report of a year as CSV (Portuguese spreadsheet format) at `path`.
#[tauri::command]
pub async fn export_tax_report_br(
    ctx: State<'_, Ctx>,
    year: i32,
    path: String,
) -> CmdResult<String> {
    svc::tax_br::export_tax_report_br(&ctx, year, &path).await
}

#[tauri::command]
pub fn simulate_buy(
    ctx: State<'_, Ctx>,
    input: SimulateBuyInput,
) -> CmdResult<Option<BuySimulation>> {
    svc::simulate(&ctx.store(), &input)
}

#[tauri::command]
pub fn get_position(ctx: State<'_, Ctx>, asset_id: String) -> CmdResult<PositionStats> {
    svc::position(&ctx.store(), &asset_id)
}

// ---------- quotes ----------

/// Manual or automatic refresh; emits `quotes-updated` and checks rebalancing.
pub async fn do_refresh(app: &AppHandle, ctx: &Ctx) -> RefreshResult {
    let r = svc::refresh_quotes(ctx).await;
    let _ = app.emit("quotes-updated", &r);
    crate::scheduler::after_quotes(app, ctx);
    tray::update(app);
    r
}

#[tauri::command]
pub async fn refresh_quotes(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    force: bool,
) -> CmdResult<RefreshResult> {
    let _ = force; // manual and automatic refreshes follow the same 60 s rule
    let r = do_refresh(&app, &ctx).await;
    // The Aave positions too, so health factors and liquidation prices match the new quotes.
    sync_all_defi(&app, &ctx).await;
    Ok(r)
}

/// Syncs every Aave account, one after the other (manual and automatic refresh).
pub async fn sync_all_defi(app: &AppHandle, ctx: &Ctx) {
    let accounts: Vec<String> = ctx
        .store()
        .defi_accounts()
        .unwrap_or_default()
        .into_iter()
        .map(|a| a.id)
        .collect();
    for id in accounts {
        do_sync(app, ctx, &id).await;
    }
}

#[tauri::command]
pub async fn search_catalog(ctx: State<'_, Ctx>, query: String) -> CmdResult<Vec<CatalogCoin>> {
    let r = ctx.store().search_catalog(&query, 20)?;
    Ok(r)
}

#[tauri::command]
pub async fn get_candles(
    ctx: State<'_, Ctx>,
    coin_id: String,
    symbol: Option<String>,
    interval: CandleInterval,
    before: Option<DateTime<Utc>>,
    in_base: bool,
    fresh: bool,
) -> CmdResult<CandleSeries> {
    svc::candles(
        &ctx,
        &coin_id,
        symbol.as_deref(),
        interval,
        before,
        in_base,
        fresh,
    )
    .await
}

#[tauri::command]
pub fn get_chart_indicators(
    ctx: State<'_, Ctx>,
) -> CmdResult<std::collections::BTreeMap<String, serde_json::Value>> {
    Ok(ctx.store().chart_indicators()?)
}

#[tauri::command]
pub fn save_chart_indicators(
    ctx: State<'_, Ctx>,
    changes: std::collections::BTreeMap<String, serde_json::Value>,
) -> CmdResult<()> {
    svc::save_chart_indicators(&ctx.store(), &changes)
}

#[tauri::command]
pub fn list_drawings(ctx: State<'_, Ctx>, coin_id: String) -> CmdResult<Vec<ChartDrawing>> {
    Ok(ctx.store().drawings(&coin_id)?)
}

#[tauri::command]
pub fn save_drawing(ctx: State<'_, Ctx>, drawing: ChartDrawing) -> CmdResult<()> {
    svc::save_drawing(&ctx.store(), &drawing)
}

#[tauri::command]
pub fn delete_drawing(ctx: State<'_, Ctx>, id: String) -> CmdResult<()> {
    Ok(ctx.store().delete_drawing(&id)?)
}

// ---------- rebalancing ----------

#[tauri::command]
pub fn get_rebalance(ctx: State<'_, Ctx>, wallet_id: String) -> CmdResult<RebalanceView> {
    svc::rebalance_view(&ctx.store(), &wallet_id)
}

#[tauri::command]
pub fn apply_rebalance(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    wallet_id: String,
) -> CmdResult<Vec<Transaction>> {
    let r = svc::apply_rebalance(&mut ctx.store(), &wallet_id)?;
    changed(&app);
    Ok(r)
}

#[tauri::command]
pub fn dismiss_rebalance(
    ctx: State<'_, Ctx>,
    wallet_id: String,
    mode: RebalanceDismissal,
) -> CmdResult<()> {
    svc::dismiss_rebalance(&ctx.store(), &wallet_id, mode)
}

// ---------- JSON ----------

fn json_path(path: &str) -> CmdResult<PathBuf> {
    let p = PathBuf::from(path);
    if p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("json"))
        != Some(true)
    {
        return Err(CmdError::new("io.not_json", "only .json files"));
    }
    Ok(p)
}

#[tauri::command]
pub fn export_json(
    ctx: State<'_, Ctx>,
    path: String,
    wallet_id: Option<String>,
) -> CmdResult<String> {
    let p = json_path(&path)?;
    let file = portfolio_io::export(&ctx.store(), &ctx.version, wallet_id.as_deref())?;
    portfolio_io::write_file(&p, &file)?;
    Ok(p.to_string_lossy().into())
}

#[tauri::command]
pub fn preview_import(path: String) -> CmdResult<ImportPreview> {
    let p = json_path(&path)?;
    Ok(portfolio_io::read_file(&p)?.1)
}

/// Imports a file. The coin catalog is brought up to date first (a fresh install may not have
/// it yet), imported coins are completed from it (logo, name), and quotes are fetched right
/// after, so the imported positions show up priced.
#[tauri::command]
pub async fn apply_import(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    path: String,
    mode: ImportMode,
) -> CmdResult<ImportResult> {
    let p = json_path(&path)?;
    let (file, preview) = portfolio_io::read_file(&p)?;
    let file = file.ok_or_else(|| portfolio_io::IoError::Invalid(preview.errors))?;
    // Offline or rate-limited: import anyway; the catalog is renewed later in the background.
    if let Err(e) = svc::ensure_catalog(&ctx).await {
        tracing::warn!("catalog before import: {}", e.message);
    }
    let mut store = ctx.store();
    // Automatic backup before every import (last 10 kept).
    let backup = portfolio_io::backup(&store, &ctx.backups_dir(), &ctx.version)?;
    let applied = portfolio_io::apply(&mut store, &file, mode)?;
    // Files from before one network per Aave account may bring accounts with several.
    svc::split_multichain_accounts(&mut store)?;
    store.rekey_defi_events()?;
    let accounts: Vec<String> = store.defi_accounts()?.into_iter().map(|a| a.id).collect();
    for a in accounts {
        let _ = svc::sync_hold_entries(&mut store, &a);
    }
    let _ = svc::complete_assets_from_catalog(&store);
    drop(store);
    ctx.reconfigure();
    changed(&app);
    // Prices for what came in, without holding the dialog (the UI updates on `quotes-updated`).
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move {
        use tauri::Manager;
        let ctx = app2.state::<Ctx>();
        do_refresh(&app2, &ctx).await;
    });
    Ok(ImportResult {
        backup_path: backup.to_string_lossy().into(),
        wallets: applied.wallets,
        transactions: applied.transactions,
        defi_events: applied.defi_events,
    })
}

// ---------- CoinMarketCap CSV ----------

const MAX_CSV_BYTES: u64 = 20 * 1024 * 1024;

fn read_cmc_csv(path: &str) -> CmdResult<portfolio_io::cmc::CmcFile> {
    let p = PathBuf::from(path);
    if p.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("csv"))
        != Some(true)
    {
        return Err(CmdError::new("io.not_csv", "only .csv files"));
    }
    let too_big = std::fs::metadata(&p)
        .map_err(|e| CmdError::new("io.read_failed", e.to_string()))?
        .len()
        > MAX_CSV_BYTES;
    if too_big {
        return Err(CmdError::new("io.too_big", "file too large"));
    }
    let bytes = std::fs::read(&p).map_err(|e| CmdError::new("io.read_failed", e.to_string()))?;
    Ok(portfolio_io::cmc::parse(&String::from_utf8_lossy(&bytes)))
}

/// Reads a CoinMarketCap transaction history and says where each token would go in the wallet.
/// The catalog is brought up to date first so tokens can be matched to coins.
#[tauri::command]
pub async fn preview_cmc_import(
    ctx: State<'_, Ctx>,
    path: String,
    wallet_id: String,
) -> CmdResult<CmcPreview> {
    let file = read_cmc_csv(&path)?;
    if let Err(e) = svc::ensure_catalog(&ctx).await {
        tracing::warn!("catalog before CMC preview: {}", e.message);
    }
    svc::cmc_import::preview(&ctx.store(), &file, &path, &wallet_id)
}

#[tauri::command]
pub async fn apply_cmc_import(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    path: String,
    wallet_id: String,
    choices: Vec<CmcChoice>,
) -> CmdResult<CmcImportResult> {
    let file = read_cmc_csv(&path)?;
    let mut store = ctx.store();
    let backup = portfolio_io::backup(&store, &ctx.backups_dir(), &ctx.version)?;
    let applied = svc::cmc_import::apply(&mut store, &file, &wallet_id, &choices)?;
    let _ = svc::complete_assets_from_catalog(&store);
    drop(store);
    changed(&app);
    if applied.transactions > 0 {
        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            use tauri::Manager;
            let ctx = app2.state::<Ctx>();
            do_refresh(&app2, &ctx).await;
        });
    }
    Ok(CmcImportResult {
        backup_path: backup.to_string_lossy().into(),
        transactions: applied.transactions,
        duplicates: applied.duplicates,
        assets_created: applied.assets_created,
    })
}

#[tauri::command]
pub fn list_backups(ctx: State<'_, Ctx>) -> CmdResult<Vec<BackupInfo>> {
    Ok(portfolio_io::list_backups(&ctx.backups_dir())?)
}

// ---------- preferences ----------

#[tauri::command]
pub fn save_settings(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    settings: Settings,
) -> CmdResult<Settings> {
    let mut s = settings;
    s.base_currency = s.base_currency.to_uppercase();
    s.display_units = s
        .display_units
        .iter()
        .map(|u| u.trim().to_uppercase())
        .filter(|u| !u.is_empty())
        .collect();
    s.display_units.dedup();
    s.validate()?;
    ctx.store().save_settings(&s)?;
    ctx.reconfigure();
    changed(&app);
    Ok(s)
}

#[tauri::command]
pub fn set_api_key(ctx: State<'_, Ctx>, provider: String, key: Option<String>) -> CmdResult<()> {
    if !["coingecko", "coinmarketcap"].contains(&provider.as_str()) {
        return Err(CmdError::new("settings.invalid_provider", provider));
    }
    secrets::set(&provider, key.as_deref()).map_err(|e| CmdError::new("keyring.error", e))?;
    ctx.reconfigure();
    Ok(())
}

#[tauri::command]
pub fn has_api_key(provider: String) -> bool {
    secrets::has(&provider)
}

// ---------- Aave ----------

#[tauri::command]
pub async fn save_defi_account(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    input: DefiAccountInput,
) -> CmdResult<DefiAccount> {
    let a = svc::save_defi_account(&ctx, input).await?;
    changed(&app);
    Ok(a)
}

#[tauri::command]
pub fn set_defi_leverage_plan(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    input: DefiLeveragePlanInput,
) -> CmdResult<DefiAccount> {
    let a = svc::set_defi_leverage_plan(&ctx.store(), input)?;
    changed(&app);
    Ok(a)
}

#[tauri::command]
pub async fn probe_defi_account(
    ctx: State<'_, Ctx>,
    address: String,
    chains: Vec<String>,
) -> CmdResult<DefiProbe> {
    svc::probe_defi_account(&ctx, &address, &chains).await
}

#[tauri::command]
pub fn delete_defi_account(app: AppHandle, ctx: State<'_, Ctx>, id: String) -> CmdResult<()> {
    let mut store = ctx.store();
    // Remove HOLD entries generated by this account's withdrawals.
    let event_ids: Vec<String> = store.defi_events(&id)?.into_iter().map(|e| e.id).collect();
    let txs: Vec<String> = store
        .transactions()?
        .into_iter()
        .filter(|t| {
            t.defi_event_id
                .as_ref()
                .is_some_and(|e| event_ids.contains(e))
        })
        .map(|t| t.id)
        .collect();
    store.atomic(|s| {
        for t in &txs {
            s.delete_transaction(t)?;
        }
        s.delete_defi_account(&id)
    })?;
    drop(store);
    changed(&app);
    Ok(())
}

pub async fn do_sync(app: &AppHandle, ctx: &Ctx, account_id: &str) -> SyncResult {
    let r = svc::sync_defi(ctx, account_id).await;
    if r.snapshot_at.is_some() {
        crate::hf_alert::check(app, ctx, account_id);
    }
    let _ = app.emit(
        "defi-synced",
        serde_json::json!({ "accountId": account_id, "result": &r }),
    );
    tray::update(app);
    // Historical USD values are filled in the background (rate-limited provider).
    let app2 = app.clone();
    let id = account_id.to_string();
    tauri::async_runtime::spawn(async move {
        use tauri::Manager;
        let ctx = app2.state::<Ctx>();
        if svc::backfill_event_prices(&ctx, &id).await > 0 {
            let _ = app2.emit(
                "defi-synced",
                serde_json::json!({ "accountId": id, "result": null }),
            );
        }
    });
    r
}

#[tauri::command]
pub async fn sync_defi(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    account_id: String,
) -> CmdResult<SyncResult> {
    Ok(do_sync(&app, &ctx, &account_id).await)
}

// --- Urutau Sync -------------------------------------------------------------------------

/// Sends and receives (the database is not locked while the network answers); then reads the
/// history of Aave accounts that arrived and derives the wallet entries of those whose records
/// changed. Emits `urutau-synced` with the status.
pub async fn do_urutau_sync(app: &AppHandle, ctx: &Ctx) -> CmdResult<UrutauSyncRun> {
    let _one = ctx.urutau_sync_lock.lock().await;
    let prepared = svc::urutau_sync::prepare(&mut ctx.store());
    let result = match prepared {
        Ok(out) => {
            let base = svc::urutau_sync::api_base();
            match tauri::async_runtime::spawn_blocking(move || {
                svc::urutau_sync::exchange(&base, out)
            })
            .await
            {
                Ok(Ok(ex)) => svc::urutau_sync::finish(&mut ctx.store(), ex),
                Ok(Err(e)) => Err(e),
                Err(e) => Err(CmdError::new("sync.error", e.to_string())),
            }
        }
        Err(e) => Err(e),
    };
    let _ = svc::urutau_sync::record(&ctx.store(), &result);
    if let Ok((run, accounts)) = &result {
        for id in accounts {
            let unread = ctx
                .store()
                .defi_account(id)
                .is_ok_and(|a| a.last_synced_at.is_none());
            if unread {
                // A new account from another device: read its history here.
                do_sync(app, ctx, id).await;
            } else {
                let _ = svc::sync_hold_entries(&mut ctx.store(), id);
            }
        }
        // Classifications that waited for the history just read.
        let mut store = ctx.store();
        if let Ok(more) = svc::urutau_sync::apply_waiting(&mut store) {
            for id in more {
                let _ = svc::sync_hold_entries(&mut store, &id);
            }
        }
        drop(store);
        if run.applied > 0 || !accounts.is_empty() {
            tray::update(app);
        }
    }
    let status = svc::urutau_sync::status(&ctx.store()).ok();
    let _ = app.emit(
        "urutau-synced",
        serde_json::json!({ "status": status, "run": result.as_ref().ok().map(|r| &r.0) }),
    );
    result.map(|r| r.0)
}

#[tauri::command]
pub fn urutau_sync_status(ctx: State<'_, Ctx>) -> CmdResult<UrutauSyncStatus> {
    svc::urutau_sync::status(&ctx.store())
}

#[tauri::command]
pub fn urutau_sync_new_key() -> CmdResult<String> {
    svc::urutau_sync::new_recovery_key()
}

/// Runs a setup step off the async workers: deriving the key from the recovery key (Argon2id) and
/// talking to the service take a moment.
async fn blocking_with_store<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&mut portfolio_store::Store) -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    let app2 = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        use tauri::Manager;
        let ctx = app2.state::<Ctx>();
        let mut store = ctx.store();
        f(&mut store)
    })
    .await
    .map_err(|e| CmdError::new("sync.error", e.to_string()))?
}

/// First device: creates the account (anonymous number) with the key wrapped by `recovery_key`, then
/// tries a first sync (it waits for the payment).
#[tauri::command]
pub async fn urutau_sync_subscribe(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    recovery_key: String,
) -> CmdResult<UrutauSyncStatus> {
    blocking_with_store(&app, move |s| svc::urutau_sync::subscribe(s, &recovery_key)).await?;
    let _ = do_urutau_sync(&app, &ctx).await;
    svc::urutau_sync::status(&ctx.store())
}

/// Another device: joins the account with its number and recovery key, then syncs.
#[tauri::command]
pub async fn urutau_sync_join(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    account: String,
    recovery_key: String,
) -> CmdResult<UrutauSyncStatus> {
    blocking_with_store(&app, move |s| {
        svc::urutau_sync::join(s, &account, &recovery_key)
    })
    .await?;
    let _ = do_urutau_sync(&app, &ctx).await;
    svc::urutau_sync::status(&ctx.store())
}

/// Opens the payment page of this device's account (annual subscription) in the browser, in the
/// app's language.
#[tauri::command]
pub fn urutau_sync_pay(app: AppHandle, ctx: State<'_, Ctx>, lang: String) -> CmdResult<()> {
    use tauri_plugin_opener::OpenerExt;
    let url = svc::urutau_sync::pay_url(&ctx.store(), &lang)?;
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| CmdError::new("open_failed", e.to_string()))
}

#[tauri::command]
pub async fn urutau_sync_now(app: AppHandle, ctx: State<'_, Ctx>) -> CmdResult<UrutauSyncRun> {
    do_urutau_sync(&app, &ctx).await
}

#[tauri::command]
pub async fn urutau_sync_disable(ctx: State<'_, Ctx>) -> CmdResult<UrutauSyncStatus> {
    let _one = ctx.urutau_sync_lock.lock().await;
    let mut store = ctx.store();
    svc::urutau_sync::disable(&mut store)?;
    svc::urutau_sync::status(&store)
}

/// Runs a call to the service off the async workers, without holding the database.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> CmdResult<T> + Send + 'static,
) -> CmdResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| CmdError::new("sync.error", e.to_string()))?
}

/// Phones and browsers linked to the account, which only read.
#[tauri::command]
pub async fn urutau_sync_phones(ctx: State<'_, Ctx>) -> CmdResult<UrutauSyncPhones> {
    let base = svc::urutau_sync::api_base();
    let conn = svc::urutau_sync::account_connection(&ctx.store(), &base)?;
    blocking(move || svc::urutau_sync::phones(&conn)).await
}

/// Makes a one-time code to link a phone or browser.
#[tauri::command]
pub async fn urutau_sync_link_phone(ctx: State<'_, Ctx>) -> CmdResult<UrutauSyncLink> {
    let base = svc::urutau_sync::api_base();
    let (conn, code, reader) = svc::urutau_sync::new_link(&ctx.store(), &base)?;
    blocking(move || svc::urutau_sync::register_link(&conn, code, &reader)).await
}

/// Unlinks a phone or browser, or cancels a code not used yet.
#[tauri::command]
pub async fn urutau_sync_unlink_phone(ctx: State<'_, Ctx>, id: String) -> CmdResult<()> {
    let base = svc::urutau_sync::api_base();
    let conn = svc::urutau_sync::account_connection(&ctx.store(), &base)?;
    blocking(move || Ok(conn.delete_reader(&id)?)).await
}

/// Deletes the Urutau Sync account from the service, for every device; the data here stays.
#[tauri::command]
pub async fn urutau_sync_delete_account(
    app: AppHandle,
    ctx: State<'_, Ctx>,
) -> CmdResult<UrutauSyncStatus> {
    let _one = ctx.urutau_sync_lock.lock().await;
    blocking_with_store(&app, |s| {
        svc::urutau_sync::delete_account(s, &svc::urutau_sync::api_base())
    })
    .await?;
    svc::urutau_sync::status(&ctx.store())
}

#[tauri::command]
pub fn get_defi_position(ctx: State<'_, Ctx>, account_id: String) -> CmdResult<DefiPositionView> {
    svc::defi_position(&ctx.store(), &account_id)
}

#[tauri::command]
pub fn classify_event(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    input: ClassifyInput,
) -> CmdResult<DefiEvent> {
    let e = svc::classify_event(&mut ctx.store(), input)?;
    changed(&app);
    Ok(e)
}

#[tauri::command]
pub fn set_events_ignored(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    event_ids: Vec<String>,
    ignored: bool,
) -> CmdResult<u32> {
    let n = svc::set_events_ignored(&mut ctx.store(), &event_ids, ignored)?;
    changed(&app);
    Ok(n)
}

#[tauri::command]
pub fn list_new_deposits(ctx: State<'_, Ctx>) -> CmdResult<Vec<DefiEvent>> {
    svc::new_deposits(&ctx.store())
}

#[tauri::command]
pub fn project_withdraw(
    ctx: State<'_, Ctx>,
    input: ProjectWithdrawInput,
) -> CmdResult<ProjectWithdrawResult> {
    svc::project_withdraw(&ctx.store(), &input)
}

#[tauri::command]
pub fn create_adjustment(
    ctx: State<'_, Ctx>,
    account_id: String,
    line: ReconciliationLine,
) -> CmdResult<DefiEvent> {
    svc::create_adjustment(&ctx.store(), &account_id, &line)
}

fn database_info_of(ctx: &Ctx) -> DatabaseInfo {
    let path = ctx.db_path.lock().unwrap().clone();
    let default = db_location::default_path(&ctx.data_dir);
    let encrypted = ctx.store().is_encrypted();
    let plain = portfolio_io::list_backups(&ctx.backups_dir())
        .map(|v| v.iter().filter(|b| !b.encrypted).count())
        .unwrap_or(0);
    DatabaseInfo {
        encrypted,
        password: encrypted && db_location::key_file(&path).exists(),
        plain_backups: plain as u32,
        path: path.to_string_lossy().into(),
        default_path: default.to_string_lossy().into(),
        is_default: path == default,
        missing_path: ctx
            .db_missing
            .lock()
            .unwrap()
            .as_ref()
            .map(|p| p.to_string_lossy().into()),
    }
}

#[tauri::command]
pub fn database_info(ctx: State<'_, Ctx>) -> DatabaseInfo {
    database_info_of(&ctx)
}

/// Moves the database to another folder: a consistent copy is written there, opened and
/// remembered, and only then the old file is removed. Nothing changes if any step fails.
#[tauri::command]
pub fn move_database(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    dest_dir: String,
) -> CmdResult<DatabaseInfo> {
    let current = ctx.db_path.lock().unwrap().clone();
    // The lock is held until the switch, so no write lands in the old file after the copy.
    let mut store = ctx.store();
    let target = db_location::move_to(
        &mut store,
        &current,
        dest_dir.trim().as_ref(),
        &ctx.data_dir,
    )
    .map_err(|(code, msg)| CmdError::new(code, msg))?;
    drop(store);
    *ctx.db_path.lock().unwrap() = target;
    *ctx.db_missing.lock().unwrap() = None;
    db_location::remove_db_files(&current);
    changed(&app);
    Ok(database_info_of(&ctx))
}

// ---------- database encryption ----------
//
// `async` in the attribute: they run off the main thread, which has to stay free for the system's
// prompts and the menu.

/// Whether the database is open and, if not, what opens it. Works with the database closed, like
/// the next two.
#[tauri::command(async)]
pub fn database_status(app: AppHandle) -> DatabaseStatus {
    boot::status(&app)
}

/// Opens the encrypted database: with the password, with the recovery key or, with neither, with
/// the key in the OS vault.
#[tauri::command(async)]
pub fn open_database(
    app: AppHandle,
    password: Option<String>,
    recovery_key: Option<String>,
) -> CmdResult<DatabaseStatus> {
    let given = db_crypt::Given {
        password,
        recovery_key,
    };
    boot::open(&app, &given)?;
    Ok(boot::status(&app))
}

/// Uses the database of another folder instead of the one that doesn't open.
#[tauri::command(async)]
pub fn use_other_database(app: AppHandle, dir: String, create: bool) -> CmdResult<DatabaseStatus> {
    boot::use_other(&app, dir.trim().as_ref(), create)?;
    Ok(boot::status(&app))
}

/// A recovery key to show; nothing is stored until `encrypt_database`.
#[tauri::command]
pub fn new_database_key() -> CmdResult<String> {
    db_crypt::new_recovery_key()
}

/// Saves the recovery key as text. Not in the database's folder: whoever got one would get both.
#[tauri::command(async)]
pub fn save_database_key(ctx: State<'_, Ctx>, path: String, recovery_key: String) -> CmdResult<()> {
    let p = PathBuf::from(&path);
    let folder = |p: &std::path::Path| p.parent().and_then(|d| d.canonicalize().ok());
    let db = ctx.db_path.lock().unwrap().clone();
    if folder(&p).is_some() && folder(&p) == folder(&db) {
        return Err(CmdError::new("db.key_beside_db", path));
    }
    std::fs::write(&p, format!("{recovery_key}\n"))
        .map_err(|e| CmdError::new("db.key_not_saved", e.to_string()))
}

/// Asks the system authentication before something only the owner should do. A computer without
/// any goes on: there is nothing to ask.
async fn confirm_identity(ctx: &Ctx) -> CmdResult<()> {
    let (_, _, pt) = lock_settings(ctx);
    ctx.lock.lock().unwrap().prompting(true);
    let r = crate::lock::authenticate(pt).await;
    ctx.lock.lock().unwrap().prompting(false);
    match r {
        Err(e) if e.code != "lock.unavailable" => Err(e),
        _ => Ok(()),
    }
}

/// After the database file was replaced. `db.reopen` means this process was left without a
/// database (the file on disk is right): only starting again is safe.
fn replaced(app: &AppHandle, result: CmdResult<()>) -> CmdResult<()> {
    if result.as_ref().is_err_and(|e| e.code == "db.reopen") {
        eprintln!("restarting: {:?}", result);
        app.restart();
    }
    result
}

/// Encrypts the database with `recovery_key`, opened by a password or, without one, by the vault.
#[tauri::command(async)]
pub fn encrypt_database(
    app: AppHandle,
    boot: State<'_, Boot>,
    ctx: State<'_, Ctx>,
    recovery_key: String,
    password: Option<String>,
) -> CmdResult<DatabaseInfo> {
    let path = ctx.db_path.lock().unwrap().clone();
    let result = db_crypt::encrypt(
        // Held until the switch, so no write lands in the old file after the copy.
        &mut ctx.store(),
        &path,
        &boot.vault,
        &recovery_key,
        password.as_deref(),
        portfolio_sync::crypto::KdfParams::default(),
    );
    replaced(&app, result)?;
    Ok(database_info_of(&ctx))
}

#[tauri::command]
pub async fn decrypt_database(
    app: AppHandle,
    boot: State<'_, Boot>,
    ctx: State<'_, Ctx>,
) -> CmdResult<DatabaseInfo> {
    confirm_identity(&ctx).await?;
    let path = ctx.db_path.lock().unwrap().clone();
    let result = db_crypt::decrypt(&mut ctx.store(), &path, &boot.vault);
    replaced(&app, result)?;
    Ok(database_info_of(&ctx))
}

/// Sets or changes the password, or removes it (`None`: the key goes back to the vault).
#[tauri::command]
pub async fn set_database_password(
    boot: State<'_, Boot>,
    ctx: State<'_, Ctx>,
    password: Option<String>,
) -> CmdResult<DatabaseInfo> {
    if let Some(p) = &password {
        db_crypt::check_password(p)?;
    }
    confirm_identity(&ctx).await?;
    let path = ctx.db_path.lock().unwrap().clone();
    db_crypt::set_password(
        &ctx.store(),
        &path,
        &boot.vault,
        password.as_deref(),
        portfolio_sync::crypto::KdfParams::default(),
    )?;
    Ok(database_info_of(&ctx))
}

/// Shows the recovery key again.
#[tauri::command]
pub async fn database_recovery_key(ctx: State<'_, Ctx>) -> CmdResult<String> {
    confirm_identity(&ctx).await?;
    let key = db_crypt::recovery_key(&ctx.store())?;
    Ok(key)
}

/// Deletes the JSON automatic backups, readable by anyone. Returns how many they were.
#[tauri::command(async)]
pub fn delete_plain_backups(ctx: State<'_, Ctx>) -> CmdResult<u32> {
    Ok(portfolio_io::delete_plain_backups(&ctx.backups_dir())?)
}

/// Restores an encrypted automatic backup. `recovery_key` is for one made with another key.
#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    ctx: State<'_, Ctx>,
    path: String,
    recovery_key: Option<String>,
) -> CmdResult<()> {
    let known = portfolio_io::list_backups(&ctx.backups_dir())?;
    if !known.iter().any(|b| b.encrypted && b.path == path) {
        return Err(CmdError::new(
            "db.restore_failed",
            "not an automatic backup",
        ));
    }
    // A sync halfway through would write its result into the restored database.
    let _sync = ctx.urutau_sync_lock.lock().await;
    let _refresh = ctx.refresh_lock.lock().await;
    let db = ctx.db_path.lock().unwrap().clone();
    let result = {
        let mut store = ctx.store();
        // The backup being restored may be the oldest one, dropped to make room for this.
        let kept = db_location::hold(&PathBuf::from(&path), &db)
            .map_err(|e| CmdError::new("db.restore_failed", e.to_string()))?;
        let r = portfolio_io::backup(&store, &ctx.backups_dir(), &ctx.version)
            .map_err(CmdError::from)
            .and_then(|_| db_crypt::restore(&mut store, &db, &kept, recovery_key.as_deref()));
        let _ = std::fs::remove_file(&kept);
        r
    };
    replaced(&app, result)?;
    ctx.reconfigure();
    ctx.notified.lock().unwrap().clear();
    ctx.history_prefetched.lock().unwrap().clear();
    // Sync is off now: its card in Preferences follows.
    let status = svc::urutau_sync::status(&ctx.store()).ok();
    let _ = app.emit(
        "urutau-synced",
        serde_json::json!({ "status": status, "run": null }),
    );
    changed(&app);
    Ok(())
}

fn lock_settings(ctx: &Ctx) -> (bool, std::time::Duration, bool) {
    let s = ctx.store().settings().unwrap_or_default();
    (
        s.app_lock,
        std::time::Duration::from_secs(u64::from(s.app_lock_grace_minutes) * 60),
        s.language.starts_with("pt"),
    )
}

/// Whether the interface is locked now.
#[tauri::command]
pub fn lock_status(ctx: State<'_, Ctx>) -> bool {
    let (enabled, _, _) = lock_settings(&ctx);
    let mut l = ctx.lock.lock().unwrap();
    if !enabled {
        l.unlock();
    }
    l.is_locked()
}

/// Locks if still away past the grace period, and hides the amounts in the menu bar.
fn lock_if_away(app: &AppHandle, ctx: &Ctx) {
    let (enabled, grace, _) = lock_settings(ctx);
    let locked = ctx
        .lock
        .lock()
        .unwrap()
        .tick(enabled, grace, std::time::Instant::now());
    if locked {
        tray::update(app);
        // The lock screen is already up when the window comes back.
        let _ = app.emit("app-locked", serde_json::json!({ "manual": false }));
    }
}

/// Locks on purpose (toolbar button, ⌘L, tray). Only with the lock turned on in Preferences.
pub fn lock_now_inner(app: &AppHandle, ctx: &Ctx) -> CmdResult<()> {
    let (enabled, _, _) = lock_settings(ctx);
    if !enabled {
        return Err(CmdError::new("lock.disabled", "app lock is off"));
    }
    ctx.lock.lock().unwrap().lock_now();
    tray::update(app);
    let _ = app.emit("app-locked", serde_json::json!({ "manual": true }));
    Ok(())
}

#[tauri::command]
pub fn lock_now(app: AppHandle, ctx: State<'_, Ctx>) -> CmdResult<()> {
    lock_now_inner(&app, &ctx)
}

/// The window was hidden or went to the background. When the grace period ends with the window
/// still away, the app locks right then (the menu bar must not show amounts meanwhile).
#[tauri::command]
pub fn app_away(app: AppHandle, ctx: State<'_, Ctx>) {
    ctx.lock.lock().unwrap().away(std::time::Instant::now());
    let (enabled, grace, _) = lock_settings(&ctx);
    if !enabled {
        return;
    }
    lock_if_away(&app, &ctx);
    tauri::async_runtime::spawn(async move {
        // A little past the deadline, so the check sees it elapsed.
        tokio::time::sleep(grace + std::time::Duration::from_millis(200)).await;
        use tauri::Manager;
        let ctx = app.state::<Ctx>();
        lock_if_away(&app, &ctx);
    });
}

/// The window is visible again; returns whether it must be unlocked.
#[tauri::command]
pub fn app_back(app: AppHandle, ctx: State<'_, Ctx>) -> bool {
    let (enabled, grace, _) = lock_settings(&ctx);
    let locked = ctx
        .lock
        .lock()
        .unwrap()
        .back(enabled, grace, std::time::Instant::now());
    if locked {
        tray::update(&app);
    }
    locked
}

/// Asks the system authentication (fingerprint, Touch ID, Windows Hello or password) and unlocks
/// on success. Also used to confirm before turning the lock on.
#[tauri::command]
pub async fn authenticate_user(app: AppHandle, ctx: State<'_, Ctx>) -> CmdResult<()> {
    let (_, _, pt) = lock_settings(&ctx);
    ctx.lock.lock().unwrap().prompting(true);
    let r = crate::lock::authenticate(pt).await;
    let mut l = ctx.lock.lock().unwrap();
    l.prompting(false);
    if r.is_ok() {
        l.unlock();
    }
    drop(l);
    tray::update(&app);
    r
}
