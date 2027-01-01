//! Tray / menu bar icon (C2.16): total, 24h change, lowest health factor, Refresh button.

use rust_decimal::Decimal;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Manager, Wry};

use crate::services as svc;
use crate::state::Ctx;

const TRAY_ID: &str = "main";

struct Labels {
    title: String,
    total: String,
    change: String,
    hf: Option<String>,
    pt: bool,
    /// App lock turned on: offer "Lock now" (when not locked yet).
    can_lock: bool,
}

/// Health factor with 2 decimals, truncated like Aave's own site (1.479 → 1.47), so the risk never
/// looks lower than it is.
pub fn hf_text(h: Decimal) -> String {
    format!("{:.2}", h.trunc_with_scale(2))
}

fn labels(ctx: &Ctx) -> Labels {
    let store = ctx.store();
    let settings = store.settings().unwrap_or_default();
    let pt = settings.language.starts_with("pt");
    let view = svc::portfolio_view(&store, None).ok();
    let (total, change) = match &view {
        Some(v) => (v.summary.total, v.summary.change_24h_pct),
        None => (Decimal::ZERO, None),
    };
    // Locked app: no amounts in the menu bar either.
    let locked = ctx.lock.lock().unwrap().is_locked();
    let money = if settings.privacy_mode || locked {
        "••••".to_string()
    } else {
        svc::compact_money(total, &settings.base_currency, &settings.language)
    };
    let change_s = match change.filter(|_| !locked) {
        Some(c) => {
            let arrow = if c >= Decimal::ZERO { "▲" } else { "▼" };
            let s = format!("{arrow} {:+.2}%", c.round_dp(2));
            if pt {
                s.replace('.', ",")
            } else {
                s
            }
        }
        None => "—".into(),
    };
    let hf = store
        .defi_snapshots()
        .unwrap_or_default()
        .iter()
        .filter_map(|s| s.min_health_factor())
        .min()
        .filter(|_| !locked)
        .map(|h| {
            let alert = if h < settings.health_factor_alert {
                " ⚠"
            } else {
                ""
            };
            let s = format!("{}{alert}", hf_text(h));
            if pt {
                s.replace('.', ",")
            } else {
                s
            }
        });
    Labels {
        title: money.clone(),
        total: if pt {
            format!("Saldo total: {money}")
        } else {
            format!("Total balance: {money}")
        },
        change: if pt {
            format!("Variação 24h: {change_s}")
        } else {
            format!("24h change: {change_s}")
        },
        hf: hf.map(|h| {
            if pt {
                format!("Menor health factor: {h}")
            } else {
                format!("Lowest health factor: {h}")
            }
        }),
        pt,
        can_lock: settings.app_lock && !locked,
    }
}

fn build_menu(app: &AppHandle, l: &Labels) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-total",
        &l.total,
        false,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-change",
        &l.change,
        false,
        None::<&str>,
    )?)?;
    if let Some(hf) = &l.hf {
        menu.append(&MenuItem::with_id(app, "tray-hf", hf, false, None::<&str>)?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-refresh",
        if l.pt {
            "Atualizar cotações"
        } else {
            "Refresh quotes"
        },
        true,
        None::<&str>,
    )?)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-open",
        if l.pt {
            "Abrir o Urutau"
        } else {
            "Open Urutau"
        },
        true,
        None::<&str>,
    )?)?;
    if l.can_lock {
        menu.append(&MenuItem::with_id(
            app,
            "tray-lock",
            if l.pt { "Bloquear agora" } else { "Lock now" },
            true,
            None::<&str>,
        )?)?;
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "tray-quit",
        if l.pt { "Sair" } else { "Quit" },
        true,
        None::<&str>,
    )?)?;
    Ok(menu)
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let ctx = app.state::<Ctx>();
    let l = labels(&ctx);
    let menu = build_menu(app, &l)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("Urutau")
        .show_menu_on_left_click(true)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "tray-refresh" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let ctx = app.state::<Ctx>();
                    crate::commands::do_refresh(&app, &ctx).await;
                });
            }
            "tray-open" => show_main(app),
            "tray-lock" => {
                let ctx = app.state::<Ctx>();
                let _ = crate::commands::lock_now_inner(app, &ctx);
            }
            "tray-quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let tray = builder.build(app)?;
    #[cfg(target_os = "macos")]
    let _ = tray.set_title(Some(&l.title));
    let _ = tray;
    Ok(())
}

/// Refreshes the tray labels after any change (cheap: one portfolio view).
pub fn update(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(TRAY_ID) else {
        return;
    };
    let ctx = app.state::<Ctx>();
    let l = labels(&ctx);
    if let Ok(menu) = build_menu(app, &l) {
        let _ = tray.set_menu(Some(menu));
    }
    #[cfg(target_os = "macos")]
    let _ = tray.set_title(Some(&l.title));
    let _ = l.title;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_factor_is_truncated() {
        assert_eq!(hf_text(Decimal::new(14789, 4)), "1.47");
        assert_eq!(hf_text(Decimal::new(1196, 3)), "1.19");
        assert_eq!(hf_text(Decimal::new(15, 1)), "1.50");
    }
}
