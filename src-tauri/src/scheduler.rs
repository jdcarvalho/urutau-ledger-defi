//! Background jobs: optional auto-refresh (off/5/15/60 min) of quotes and Aave accounts,
//! catalog renewal every 7 days, and rebalancing notifications (RF3.3, RF8.6).

use chrono::{DateTime, Utc};
use tauri::{AppHandle, Emitter, Manager};

use crate::services as svc;
use crate::state::Ctx;

use std::time::Duration;

/// Urutau Sync looks every 30 s, locally, for changes to send.
const URUTAU_SYNC_TICK: Duration = Duration::from_secs(30);
/// With nothing to send, it asks the service for news every 5 minutes; after a failure (offline,
/// unpaid) it also waits this long, so a computer doesn't keep knocking.
const URUTAU_SYNC_IDLE: Duration = Duration::from_secs(5 * 60);

/// Whether to sync now: a local change goes out at the next tick; otherwise every 5 minutes.
fn urutau_sync_due(since_last: Option<Duration>, pending: bool, last_failed: bool) -> bool {
    match since_last {
        None => true,
        Some(d) if d >= URUTAU_SYNC_IDLE => true,
        Some(_) => pending && !last_failed,
    }
}

fn start_urutau_sync(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(5)).await;
        let mut last: Option<(std::time::Instant, bool)> = None;
        loop {
            let ctx = app.state::<Ctx>();
            let (on, pending) = {
                let store = ctx.store();
                let on = store.sync_enabled().unwrap_or(false);
                (on, on && store.outbox_len().unwrap_or(0) > 0)
            };
            let since = last.map(|(t, _)| t.elapsed());
            let failed = last.is_some_and(|(_, f)| f);
            if on && urutau_sync_due(since, pending, failed) {
                let result = crate::commands::do_urutau_sync(&app, &ctx).await;
                if let Err(e) = &result {
                    tracing::warn!("urutau sync: {} {}", e.code, e.message);
                }
                last = Some((std::time::Instant::now(), result.is_err()));
            } else if !on {
                last = None;
            }
            tokio::time::sleep(URUTAU_SYNC_TICK).await;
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

#[cfg(test)]
mod urutau_sync_tests {
    use super::*;

    #[test]
    fn changes_go_out_at_once_and_news_are_fetched_every_five_minutes() {
        let min = |m: u64| Some(Duration::from_secs(m * 60));
        assert!(urutau_sync_due(None, false, false), "right after opening");
        assert!(urutau_sync_due(min(1), true, false), "a local change");
        assert!(!urutau_sync_due(min(1), false, false), "nothing new: wait");
        assert!(
            urutau_sync_due(min(5), false, false),
            "five minutes: fetch news"
        );
        assert!(
            !urutau_sync_due(min(1), true, true),
            "failed: don't knock every 30 s"
        );
        assert!(
            urutau_sync_due(min(5), true, true),
            "failed: try again after five minutes"
        );
    }
}
