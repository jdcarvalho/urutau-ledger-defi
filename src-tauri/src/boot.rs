//! Starting with the database closed.
//!
//! An encrypted database may need something from the user, so the app can start without it. Until
//! it opens, [`Ctx`] is **not managed**: every command that uses the database fails instead of
//! seeing an empty one, and there is no tray, no scheduler and no network. [`Boot`] is what
//! exists from the start.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use portfolio_core::api::{DatabaseStatus, DatabaseUnlock};
use portfolio_store::{discard_replaced, file_state, FileState, Store};
use tauri::{AppHandle, Manager};

use crate::db_crypt::{self, Given, OsVault};
use crate::state::{CmdError, CmdResult, Ctx};
use crate::{db_location, scheduler, services, tray};

/// The database waiting to be opened.
#[derive(Debug, Clone)]
struct Closed {
    path: PathBuf,
    /// Moved database that wasn't found (this one is the default).
    missing: Option<PathBuf>,
}

pub struct Boot {
    pub data_dir: PathBuf,
    pub vault: OsVault,
    /// `.json` given by the system, until the UI asks for it.
    pub pending_file: Mutex<Option<String>>,
    /// `None` once the database is open. Held while opening, so it opens only once.
    closed: Mutex<Option<Closed>>,
}

impl Boot {
    pub fn new(data_dir: PathBuf, overridden: bool) -> Self {
        Boot {
            vault: OsVault::new(&data_dir, overridden),
            data_dir,
            pending_file: Mutex::new(None),
            closed: Mutex::new(None),
        }
    }

    fn closed(&self) -> MutexGuard<'_, Option<Closed>> {
        self.closed.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Opens the database if it is a plain one (or a new installation); an encrypted one waits for
/// [`open`]. The vault isn't touched here, so nobody without encryption gets a system prompt.
pub fn start(app: &AppHandle) -> Result<(), String> {
    let boot = app.state::<Boot>();
    let (path, missing) = db_location::resolve(&boot.data_dir);
    match file_state(&path).map_err(|e| e.to_string())? {
        FileState::Encrypted => {
            *boot.closed() = Some(Closed { path, missing });
            Ok(())
        }
        FileState::Missing | FileState::Plain => {
            let store = Store::open(&path).map_err(|e| e.to_string())?;
            ready(app, store, path, missing).map_err(|e| e.to_string())
        }
    }
}

/// The database is open: the rest of the app starts.
fn ready(
    app: &AppHandle,
    mut store: Store,
    path: PathBuf,
    missing: Option<PathBuf>,
) -> tauri::Result<()> {
    if let Err(e) = discard_replaced(&store, &path) {
        eprintln!("discard_replaced: {e:?}");
    }
    // One network per Aave account: split accounts saved with several.
    if let Err(e) = services::split_multichain_accounts(&mut store) {
        eprintln!("split_multichain_accounts: {e:?}");
    }
    // Aave events get the id every device computes the same way (Urutau Sync).
    if let Err(e) = store.rekey_defi_events() {
        eprintln!("rekey_defi_events: {e:?}");
    }
    let data_dir = app.state::<Boot>().data_dir.clone();
    let ctx = Ctx::new(store, data_dir, app.package_info().version.to_string());
    *ctx.db_path.lock().unwrap() = path;
    *ctx.db_missing.lock().unwrap() = missing;
    app.manage(ctx);
    // Again, now in the language of the settings.
    app.set_menu(crate::app_menu(app)?)?;
    tray::create(app)?;
    scheduler::start(app.clone());
    crate::hf_alert::start(app.clone());
    Ok(())
}

pub fn status(app: &AppHandle) -> DatabaseStatus {
    match app.state::<Boot>().closed().as_ref() {
        Some(c) => DatabaseStatus {
            open: false,
            path: c.path.to_string_lossy().into(),
            unlock: Some(if db_location::key_file(&c.path).exists() {
                DatabaseUnlock::Password
            } else {
                DatabaseUnlock::Vault
            }),
        },
        // Open only when the rest of the app exists, whatever is going on here.
        None => {
            let path = app
                .try_state::<Ctx>()
                .map(|c| c.db_path.lock().unwrap().to_string_lossy().into_owned());
            DatabaseStatus {
                open: path.is_some(),
                path: path.unwrap_or_default(),
                unlock: None,
            }
        }
    }
}

/// Opens the encrypted database. Already open is fine.
pub fn open(app: &AppHandle, given: &Given) -> CmdResult<()> {
    let boot = app.state::<Boot>();
    let mut closed = boot.closed();
    let Some(c) = closed.clone() else {
        return Ok(());
    };
    let store = db_crypt::open(&c.path, &boot.vault, given)?;
    ready(app, store, c.path, c.missing)
        .map_err(|e| CmdError::new("db.open_failed", e.to_string()))?;
    *closed = None;
    Ok(())
}

/// Uses the database of another folder instead of the closed one, which stays where it is. A new
/// empty one is only created when the user said so (`create`).
pub fn use_other(app: &AppHandle, dir: &Path, create: bool) -> CmdResult<()> {
    let boot = app.state::<Boot>();
    let mut closed = boot.closed();
    if closed.is_none() {
        return Ok(());
    }
    let failed = |e: String| CmdError::new("db.open_failed", e);
    if !dir.is_dir() {
        return Err(CmdError::new("db.invalid_folder", dir.to_string_lossy()));
    }
    let path = dir.join(db_location::DB_FILE);
    portfolio_store::recover(&path).map_err(|e| failed(e.to_string()))?;
    let state = file_state(&path).map_err(|e| failed(e.to_string()))?;
    if state == FileState::Missing && !create {
        return Err(CmdError::new("db.none_in_folder", path.to_string_lossy()));
    }
    let remember = || {
        db_location::remember(&boot.data_dir, &path)
            .map_err(|e| CmdError::new("db.config_failed", e.to_string()))
    };
    if state == FileState::Encrypted {
        remember()?;
        *closed = Some(Closed {
            path,
            missing: None,
        });
        return Ok(());
    }
    let store = Store::open(&path)?;
    remember()?;
    ready(app, store, path, None).map_err(|e| failed(e.to_string()))?;
    *closed = None;
    Ok(())
}
