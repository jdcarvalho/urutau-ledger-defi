//! Health factor alert: an operating system notification when an Aave market falls below the limit
//! set in Preferences. Sent from here, not from the interface, so it also works with the window
//! hidden or the app locked.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};
use portfolio_core::api::{DefiSnapshot, MarketState};
use rust_decimal::Decimal;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;

use crate::services as svc;
use crate::state::Ctx;
use crate::tray;

/// With the app open, each position is read at least this often, even with auto-refresh off.
const WATCH_MINUTES: i64 = 15;
const WATCH_TICK: std::time::Duration = std::time::Duration::from_secs(30);

/// Health factor at the last warning, by (account, chain, market).
pub type Warned = HashMap<(String, String, String), Decimal>;

/// How far above the limit a market must go before a new fall counts as another one, so a health
/// factor swinging around the limit doesn't warn at every reading.
fn recovered(hf: Decimal, limit: Decimal) -> bool {
    hf >= limit + Decimal::new(5, 2)
}

/// Warns on the first fall below the limit and then only when the distance to liquidation (health
/// factor 1) halved since the last warning: 1.48, 1.24, 1.12…
fn should_warn(last: Option<Decimal>, hf: Decimal, limit: Decimal) -> bool {
    match last {
        _ if hf >= limit => false,
        None => true,
        Some(last) => {
            last > Decimal::ONE && (hf - Decimal::ONE) * Decimal::TWO <= last - Decimal::ONE
        }
    }
}

/// Markets of the snapshot to warn about now; keeps `warned` up to date.
fn to_warn(warned: &mut Warned, snap: &DefiSnapshot, limit: Decimal) -> Vec<MarketState> {
    let key = |m: &MarketState| (snap.account_id.clone(), m.chain.clone(), m.market.clone());
    warned.retain(|k, _| {
        k.0 != snap.account_id
            || snap
                .markets
                .iter()
                .any(|m| key(m) == *k && m.health_factor.is_some_and(|h| !recovered(h, limit)))
    });
    let mut out = Vec::new();
    for m in &snap.markets {
        let Some(hf) = m.health_factor else { continue };
        if should_warn(warned.get(&key(m)).copied(), hf, limit) {
            warned.insert(key(m), hf);
            out.push(m.clone());
        }
    }
    out
}

/// Title and body. A locked app gives away neither the account nor the number.
fn text(label: &str, m: &MarketState, limit: Decimal, pt: bool, locked: bool) -> (String, String) {
    let num = |d: Decimal| {
        let s = tray::hf_text(d);
        if pt {
            s.replace('.', ",")
        } else {
            s
        }
    };
    let hf = m.health_factor.unwrap_or_default();
    if locked {
        return if pt {
            (
                "Health factor abaixo do seu limite".into(),
                "Abra o Urutau para ver a posição.".into(),
            )
        } else {
            (
                "Health factor below your limit".into(),
                "Open Urutau to see the position.".into(),
            )
        };
    }
    let title = if pt {
        format!("Health factor em {}", num(hf))
    } else {
        format!("Health factor at {}", num(hf))
    };
    let place = format!("{label} · {}", m.market_name);
    let body = match (hf < Decimal::ONE, pt) {
        (true, true) => format!("{place}: a posição já pode ser liquidada."),
        (true, false) => format!("{place}: the position can already be liquidated."),
        (false, true) => format!(
            "{place}: abaixo do seu limite de {}. A liquidação começa abaixo de 1,00.",
            num(limit)
        ),
        (false, false) => format!(
            "{place}: below your limit of {}. Liquidation starts below 1.00.",
            num(limit)
        ),
    };
    (title, body)
}

/// After a fresh reading of an account: notifies and tells the interface.
pub fn check(app: &AppHandle, ctx: &Ctx, account_id: &str) {
    let (settings, account, snap) = {
        let store = ctx.store();
        let (Ok(s), Ok(a), Ok(Some(p))) = (
            store.settings(),
            store.defi_account(account_id),
            store.defi_snapshot(account_id),
        ) else {
            return;
        };
        (s, a, p)
    };
    if !settings.health_factor_notify {
        ctx.hf_warned.lock().unwrap().clear();
        return;
    }
    let limit = settings.health_factor_alert;
    let markets = to_warn(&mut ctx.hf_warned.lock().unwrap(), &snap, limit);
    let locked = ctx.lock.lock().unwrap().is_locked();
    for m in markets {
        let pt = settings.language.starts_with("pt");
        let (title, body) = text(&account.label, &m, limit, pt, locked);
        if let Err(e) = app.notification().builder().title(title).body(body).show() {
            tracing::warn!("health factor notification: {e}");
        }
        let _ = app.emit(
            "health-factor-low",
            serde_json::json!({
                "accountId": account.id,
                "label": account.label,
                "marketName": m.market_name,
                "healthFactor": m.health_factor,
                "limit": limit,
            }),
        );
    }
}

/// Whether a position must be read again: neither read nor tried in the last 15 minutes.
fn due(now: DateTime<Utc>, read: Option<DateTime<Utc>>, tried: Option<DateTime<Utc>>) -> bool {
    read.max(tried)
        .is_none_or(|t| now - t >= Duration::minutes(WATCH_MINUTES))
}

/// Reads only the position (not the history) of the accounts that auto-refresh left behind.
pub fn start(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        let mut tried: HashMap<String, DateTime<Utc>> = HashMap::new();
        loop {
            tokio::time::sleep(WATCH_TICK).await;
            let ctx = app.state::<Ctx>();
            let accounts: Vec<_> = {
                let store = ctx.store();
                if !store.settings().is_ok_and(|s| s.health_factor_notify) {
                    continue;
                }
                store
                    .defi_accounts()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|a| {
                        let read = store.defi_snapshot(&a.id).ok().flatten();
                        (a.id, read.map(|s| s.fetched_at))
                    })
                    .collect()
            };
            for (id, read) in accounts {
                if !due(Utc::now(), read, tried.get(&id).copied()) {
                    continue;
                }
                tried.insert(id.clone(), Utc::now());
                match svc::refresh_defi_snapshot(&ctx, &id).await {
                    Ok(()) => {
                        check(&app, &ctx, &id);
                        let _ = app.emit(
                            "defi-synced",
                            serde_json::json!({ "accountId": id, "result": null }),
                        );
                        tray::update(&app);
                    }
                    Err(e) => tracing::warn!("health factor check: {} {}", e.code, e.message),
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn market(id: &str, hf: Option<Decimal>) -> MarketState {
        MarketState {
            chain: "ethereum".into(),
            market: id.into(),
            market_name: "AaveV3Ethereum".into(),
            health_factor: hf,
            total_collateral_usd: dec!(10000),
            total_debt_usd: dec!(5000),
            net_worth_usd: dec!(5000),
            ltv: dec!(0.7),
            liquidation_threshold: dec!(0.78),
            net_apy: dec!(0),
        }
    }

    fn snap(account: &str, markets: Vec<MarketState>) -> DefiSnapshot {
        DefiSnapshot {
            account_id: account.into(),
            supplies: vec![],
            borrows: vec![],
            markets,
            blocks: Default::default(),
            fetched_at: Utc::now(),
            source: "api".into(),
        }
    }

    /// Which readings of one market warn, with the limit at 1.5.
    fn warnings(readings: &[Option<Decimal>]) -> Vec<bool> {
        let mut warned = Warned::new();
        readings
            .iter()
            .map(|h| !to_warn(&mut warned, &snap("a", vec![market("m", *h)]), dec!(1.5)).is_empty())
            .collect()
    }

    #[test]
    fn warns_once_and_again_only_when_the_distance_to_liquidation_halves() {
        let r = [dec!(1.6), dec!(1.48), dec!(1.47), dec!(1.3), dec!(1.24)].map(Some);
        assert_eq!(warnings(&r), [false, true, false, false, true]);
        let r = [dec!(1.1), dec!(0.99), dec!(0.95)].map(Some);
        assert_eq!(warnings(&r), [true, true, false]);
        assert_eq!(warnings(&[Some(dec!(1.5))]), [false], "at the limit");
    }

    #[test]
    fn swinging_around_the_limit_is_one_fall_and_a_recovery_arms_it_again() {
        let r = [dec!(1.49), dec!(1.51), dec!(1.49)].map(Some);
        assert_eq!(warnings(&r), [true, false, false]);
        let r = [dec!(1.49), dec!(1.55), dec!(1.49)].map(Some);
        assert_eq!(warnings(&r), [true, false, true]);
        let r = [Some(dec!(1.49)), None, Some(dec!(1.49))];
        assert_eq!(warnings(&r), [true, false, true], "debt repaid");
    }

    #[test]
    fn accounts_and_markets_warn_on_their_own() {
        let mut w = Warned::new();
        let low = Some(dec!(1.2));
        let two = snap("a", vec![market("m1", low), market("m2", low)]);
        assert_eq!(to_warn(&mut w, &two, dec!(1.5)).len(), 2);
        assert_eq!(
            to_warn(&mut w, &snap("b", vec![market("m1", low)]), dec!(1.5)).len(),
            1
        );
        assert!(
            to_warn(&mut w, &two, dec!(1.5)).is_empty(),
            "reading another account doesn't forget this one"
        );
    }

    #[test]
    fn the_text_truncates_and_a_locked_app_reveals_nothing() {
        let m = market("m", Some(dec!(1.479)));
        let (title, body) = text("Main", &m, dec!(1.5), true, false);
        assert_eq!(title, "Health factor em 1,47");
        assert!(body.contains("Main") && body.contains("1,50"), "{body}");
        let (title, body) = text("Main", &m, dec!(1.5), false, true);
        assert!(!format!("{title}{body}").contains("1.4"));
        assert!(!format!("{title}{body}").contains("Main"));
        let m = market("m", Some(dec!(0.99)));
        let (_, body) = text("Main", &m, dec!(1.5), false, false);
        assert!(body.contains("already be liquidated"));
    }

    #[test]
    fn a_position_is_read_every_fifteen_minutes_unless_it_was_just_read_or_tried() {
        let now = Utc::now();
        let ago = |m: i64| Some(now - Duration::minutes(m));
        assert!(due(now, None, None));
        assert!(!due(now, ago(5), None));
        assert!(due(now, ago(15), None));
        assert!(!due(now, ago(60), ago(3)), "offline: don't insist");
    }
}
