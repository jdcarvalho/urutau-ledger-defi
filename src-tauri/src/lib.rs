//! Tauri shell: wires the crates, the commands, the native menu, the tray and file opening.

mod boot;
mod commands;
mod db_crypt;
mod db_location;
mod hf_alert;
mod lock;
mod scheduler;
mod secrets;
pub mod services;
pub mod state;
mod tray;
mod updates;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::{AppHandle, Emitter, Manager, Wry};

use boot::Boot;
use state::Ctx;

/// A `.json` given on the command line (Windows/Linux double-click) or by the OS (macOS).
fn json_arg(args: &[String]) -> Option<String> {
    args.iter()
        .skip(1)
        .find(|a| a.to_lowercase().ends_with(".json") && std::path::Path::new(a).exists())
        .cloned()
}

/// "1.1.1 (abc1234)" — shown in About.
pub fn version_label(app: &AppHandle) -> String {
    let v = app.package_info().version.to_string();
    match env!("APP_COMMIT") {
        "" => v,
        c => format!("{v} ({c})"),
    }
}

fn open_file(app: &AppHandle, path: String) {
    // Kept until the UI asks for it (it may not be listening yet), and emitted for a running UI.
    *app.state::<Boot>().pending_file.lock().unwrap() = Some(path.clone());
    let _ = app.emit("open-file", path);
    tray::show_main(app);
}

pub(crate) fn app_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let pt = app
        .try_state::<Ctx>()
        .and_then(|ctx| ctx.store().settings().ok())
        .map(|s| s.language.starts_with("pt"))
        .unwrap_or(true);
    let t = |pt_s: &'static str, en: &'static str| if pt { pt_s } else { en };
    // Shortcuts are handled by the UI (single source), so items carry no accelerators.
    let item = |id: &str, label: &str| MenuItem::with_id(app, id, label, true, None::<&str>);
    let file = Submenu::with_items(
        app,
        t("Arquivo", "File"),
        true,
        &[
            &item("new-wallet", t("Nova carteira  ⌘N", "New wallet  ⌘N"))?,
            &item(
                "new-transaction",
                t("Nova transação  ⌘T", "New transaction  ⌘T"),
            )?,
            &PredefinedMenuItem::separator(app)?,
            &item("import", t("Importar JSON…  ⌘O", "Import JSON…  ⌘O"))?,
            &item(
                "import-cmc",
                t("Importar da CoinMarketCap…", "Import from CoinMarketCap…"),
            )?,
            &item("export", t("Exportar JSON…  ⌘E", "Export JSON…  ⌘E"))?,
            &PredefinedMenuItem::separator(app)?,
            &item("preferences", t("Preferências…", "Preferences…"))?,
            #[cfg(not(target_os = "macos"))]
            &item("donate", t("Apoiar o Urutau…", "Support Urutau…"))?,
            #[cfg(not(target_os = "macos"))]
            &PredefinedMenuItem::quit(app, None)?,
        ],
    )?;
    let edit = Submenu::with_items(
        app,
        t("Editar", "Edit"),
        true,
        &[
            &PredefinedMenuItem::undo(app, None)?,
            &PredefinedMenuItem::redo(app, None)?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::cut(app, None)?,
            &PredefinedMenuItem::copy(app, None)?,
            &PredefinedMenuItem::paste(app, None)?,
            &PredefinedMenuItem::select_all(app, None)?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        t("Visualizar", "View"),
        true,
        &[
            &item("refresh", t("Atualizar cotações  ⌘R", "Refresh quotes  ⌘R"))?,
            &item("privacy", t("Modo privacidade  ⇧⌘H", "Privacy mode  ⇧⌘H"))?,
            &PredefinedMenuItem::separator(app)?,
            &PredefinedMenuItem::fullscreen(app, None)?,
        ],
    )?;
    let window = Submenu::with_items(
        app,
        t("Janela", "Window"),
        true,
        &[
            &PredefinedMenuItem::minimize(app, None)?,
            &PredefinedMenuItem::close_window(app, None)?,
        ],
    )?;
    #[cfg(target_os = "macos")]
    {
        let app_sub = Submenu::with_items(
            app,
            "Urutau",
            true,
            &[
                &PredefinedMenuItem::about(
                    app,
                    None,
                    Some(tauri::menu::AboutMetadata {
                        version: Some(version_label(app)),
                        short_version: Some(app.package_info().version.to_string()),
                        copyright: Some(format!("build {}", env!("APP_BUILD_DATE"))),
                        ..Default::default()
                    }),
                )?,
                &PredefinedMenuItem::separator(app)?,
                &item("preferences", t("Preferências…", "Preferences…"))?,
                &item("donate", t("Apoiar o Urutau…", "Support Urutau…"))?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::hide(app, None)?,
                &PredefinedMenuItem::hide_others(app, None)?,
                &PredefinedMenuItem::separator(app)?,
                &PredefinedMenuItem::quit(app, None)?,
            ],
        )?;
        Menu::with_items(app, &[&app_sub, &file, &edit, &view, &window])
    }
    #[cfg(not(target_os = "macos"))]
    {
        Menu::with_items(app, &[&file, &edit, &view, &window])
    }
}

pub fn run() {
    tracing::info!("starting");
    let mut builder = tauri::Builder::default();
    #[cfg(desktop)]
    {
        // Second launch (double-click on a .json while running) forwards the file.
        builder = builder.plugin(tauri_plugin_single_instance::init(
            |app, argv, _cwd| match json_arg(&argv) {
                Some(p) => open_file(app, p),
                None => tray::show_main(app),
            },
        ));
    }
    let app = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        // macOS: the red button hides the window; the app keeps running in the Dock and the
        // menu bar. ⌘Q / "Sair" quits for real.
        .on_window_event(|window, event| {
            #[cfg(target_os = "macos")]
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            let _ = (window, event);
        })
        .setup(|app| {
            // PORTFOLIO_DATA_DIR overrides the data folder (E2E tests, portable installs).
            let custom_dir = std::env::var_os("PORTFOLIO_DATA_DIR");
            let overridden = custom_dir.is_some();
            let dir = match custom_dir {
                Some(d) => std::path::PathBuf::from(d),
                None => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&dir)?;
            let boot = Boot::new(dir, overridden);
            let args: Vec<String> = std::env::args().collect();
            *boot.pending_file.lock().unwrap() = json_arg(&args);
            app.manage(boot);

            let handle = app.handle().clone();
            app.set_menu(app_menu(&handle)?)?;
            app.on_menu_event(|app, event| {
                let id = event.id().as_ref().to_string();
                if [
                    "new-wallet",
                    "new-transaction",
                    "refresh",
                    "export",
                    "import",
                    "import-cmc",
                    "preferences",
                    "privacy",
                    "donate",
                ]
                .contains(&id.as_str())
                {
                    let _ = app.emit("menu", id);
                }
            });
            // Tray and background jobs start with the database, now or once it is unlocked.
            boot::start(&handle)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_state,
            commands::database_info,
            commands::lock_status,
            commands::app_away,
            commands::app_back,
            commands::authenticate_user,
            commands::lock_now,
            commands::move_database,
            commands::database_status,
            commands::open_database,
            commands::use_other_database,
            commands::new_database_key,
            commands::save_database_key,
            commands::encrypt_database,
            commands::decrypt_database,
            commands::set_database_password,
            commands::database_recovery_key,
            commands::delete_plain_backups,
            commands::restore_backup,
            commands::get_portfolio_view,
            commands::take_pending_file,
            commands::log_ui_error,
            commands::check_for_update,
            commands::install_update,
            commands::open_external,
            commands::fetch_quote,
            commands::create_wallet,
            commands::update_wallet,
            commands::delete_wallet,
            commands::reorder_wallets,
            commands::add_asset,
            commands::update_asset,
            commands::delete_asset,
            commands::list_transactions,
            commands::save_transaction,
            commands::delete_transaction,
            commands::transfer,
            commands::swap,
            commands::price_quote,
            commands::tax_report_br,
            commands::export_tax_report_br,
            commands::simulate_buy,
            commands::get_position,
            commands::refresh_quotes,
            commands::search_catalog,
            commands::get_candles,
            commands::get_chart_indicators,
            commands::save_chart_indicators,
            commands::list_drawings,
            commands::save_drawing,
            commands::delete_drawing,
            commands::get_rebalance,
            commands::apply_rebalance,
            commands::dismiss_rebalance,
            commands::export_json,
            commands::preview_import,
            commands::apply_import,
            commands::preview_cmc_import,
            commands::apply_cmc_import,
            commands::list_backups,
            commands::save_settings,
            commands::set_api_key,
            commands::has_api_key,
            commands::save_defi_account,
            commands::set_defi_leverage_plan,
            commands::set_events_ignored,
            commands::probe_defi_account,
            commands::delete_defi_account,
            commands::sync_defi,
            commands::urutau_sync_status,
            commands::urutau_sync_new_key,
            commands::urutau_sync_subscribe,
            commands::urutau_sync_join,
            commands::urutau_sync_pay,
            commands::urutau_sync_now,
            commands::urutau_sync_disable,
            commands::urutau_sync_phones,
            commands::urutau_sync_link_phone,
            commands::urutau_sync_unlink_phone,
            commands::urutau_sync_delete_account,
            commands::get_defi_position,
            commands::classify_event,
            commands::list_new_deposits,
            commands::project_withdraw,
            commands::create_adjustment,
        ])
        .build(tauri::generate_context!())
        .expect("error while building the app");

    app.run(|app, event| {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        if let tauri::RunEvent::Opened { urls } = &event {
            if let Some(path) = urls
                .iter()
                .filter_map(|u| u.to_file_path().ok())
                .find(|p| p.extension().is_some_and(|e| e == "json"))
            {
                open_file(app, path.to_string_lossy().into());
            }
        }
        // Clicking the Dock icon brings the hidden window back.
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = &event {
            tray::show_main(app);
        }
        let _ = (app, event);
    });
}
