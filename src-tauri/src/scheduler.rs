//! Background jobs: optional auto-refresh (off/5/15/60 min) of quotes and Aave accounts,
//! catalog renewal every 7 days, and rebalancing notifications (RF3.3, RF8.6).

use chrono::{DateTime, Utc};
use tauri::{AppHandle, Emitter, Manager};

use crate::services as svc;
use crate::state::Ctx;

/// Urutau Sync: shortly after opening, then every minute while it is on.
const URUTAU_SYNC_EVERY_SECS: u64 = 60;

fn start_urutau_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        loop {
            let ctx = app.state::<Ctx>();
            let on = ctx.store().sync_enabled().unwrap_or(false);
            if on {
                if let Err(e) = crate::commands::do_urutau_sync(&app, &ctx).await {
                    tracing::warn!("urutau sync: {} {}", e.code, e.message);
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(URUTAU_SYNC_EVERY_SECS)).await;
        }
    });
}

pub fn start(app: AppHandle) {
    start_urutau_sync(app.clone());
    tauri::async_runtime::spawn(async move {
        // Catalog for autocomplete (once, then renewed every 7 days).
        {
            let ctx = app.state::<Ctx>();
            if let Err(e) = svc::ensure_catalog(&ctx).await {
                tracing::warn!("catalog download failed: {}", e.message);
            }
        }
        let mut last_auto: Option<DateTime<Utc>> = None;
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            let ctx = app.state::<Ctx>();
            let minutes = ctx
                .store()
                .settings()
                .map(|s| s.auto_refresh_minutes)
                .unwrap_or(0);
            if minutes == 0 {
                continue;
            }
            let due = last_auto.is_none_or(|t| (Utc::now() - t).num_minutes() >= minutes as i64);
            if !due {
                continue;
            }
            last_auto = Some(Utc::now());
            crate::commands::do_refresh(&app, &ctx).await;
            let accounts: Vec<String> = ctx
                .store()
                .defi_accounts()
                .unwrap_or_default()
                .into_iter()
                .map(|a| a.id)
                .collect();
            for id in accounts {
                crate::commands::do_sync(&app, &ctx, &id).await;
            }
            let _ = svc::ensure_catalog(&ctx).await;
        }
    });
}

/// After each quote refresh: emit `rebalance-suggested` once per new suggestion.
pub fn after_quotes(app: &AppHandle, ctx: &Ctx) {
    let active = svc::active_suggestions(&ctx.store());
    let mut notified = ctx.notified.lock().unwrap();
    let active_ids: Vec<String> = active.iter().map(|(w, _)| w.id.clone()).collect();
    notified.retain(|id, _| active_ids.contains(id));
    for (wallet, view) in active {
        let Some(s) = view.suggestion else { continue };
        let is_buy = s.action == portfolio_core::rebalance::RebalanceAction::Buy;
        if notified.get(&wallet.id) == Some(&is_buy) {
            continue;
        }
        notified.insert(wallet.id.clone(), is_buy);
        let _ = app.emit(
            "rebalance-suggested",
            serde_json::json!({ "walletId": wallet.id }),
        );
        // The OS notification is sent by the UI (settings.notifications) to avoid duplicates.
    }
}
