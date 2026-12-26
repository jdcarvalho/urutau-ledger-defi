use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use portfolio_core::CoreError;
use portfolio_defi::AaveService;
use portfolio_quotes::{CoinMarketCap, QuoteService};
use portfolio_store::Store;
use serde::Serialize;

use crate::secrets;

/// Error returned to the UI: `{ code, message, field }` (code is an i18n key).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CmdError {
    pub code: String,
    pub message: String,
    pub field: Option<String>,
}

pub type CmdResult<T> = Result<T, CmdError>;

impl CmdError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        CmdError {
            code: code.into(),
            message: message.into(),
            field: None,
        }
    }
}

impl From<CoreError> for CmdError {
    fn from(e: CoreError) -> Self {
        CmdError {
            code: e.code,
            message: e.message,
            field: e.field,
        }
    }
}

impl From<portfolio_store::StoreError> for CmdError {
    fn from(e: portfolio_store::StoreError) -> Self {
        match e {
            portfolio_store::StoreError::NotFound(what) => CmdError::new("not_found", what),
            other => CmdError::new("store.error", other.to_string()),
        }
    }
}

impl From<portfolio_io::IoError> for CmdError {
    fn from(e: portfolio_io::IoError) -> Self {
        let code = e.code();
        match e {
            portfolio_io::IoError::Invalid(issues) => CmdError {
                code: code.into(),
                message: issues
                    .iter()
                    .map(|i| format!("{}: {}", i.path, i.message))
                    .collect::<Vec<_>>()
                    .join("\n"),
                field: issues.first().map(|i| i.path.clone()),
            },
            other => CmdError::new(code, other.to_string()),
        }
    }
}

impl From<portfolio_defi::DefiError> for CmdError {
    fn from(e: portfolio_defi::DefiError) -> Self {
        CmdError::new(e.code(), e.to_string())
    }
}

impl From<portfolio_quotes::QuoteError> for CmdError {
    fn from(e: portfolio_quotes::QuoteError) -> Self {
        CmdError::new(e.code(), e.to_string())
    }
}

/// Last rebalancing notification per wallet, to notify once per new suggestion.
pub type Notified = HashMap<String, bool>;

/// Latest USD candles by (coin, requested interval) with the time they were fetched.
pub type CandleCache = HashMap<
    (String, portfolio_core::api::CandleInterval),
    (std::time::Instant, portfolio_core::api::CandleSeries),
>;

pub struct Ctx {
    store: Mutex<Store>,
    quotes: RwLock<Arc<QuoteService>>,
    /// History prices always come from CoinGecko (free), whatever the main provider.
    pub history: Arc<QuoteService>,
    aave: RwLock<Arc<AaveService>>,
    pub data_dir: PathBuf,
    /// Database file in use (the default one or where the user moved it).
    pub db_path: Mutex<PathBuf>,
    /// Moved database that wasn't found at startup (the default one was opened instead).
    pub db_missing: Mutex<Option<PathBuf>>,
    /// Interface lock (system authentication to show the app).
    pub lock: crate::lock::SharedLock,
    pub version: String,
    pub pending_file: Mutex<Option<String>>,
    pub refresh_lock: tokio::sync::Mutex<()>,
    /// One Urutau Sync at a time (scheduler and "sync now").
    pub urutau_sync_lock: tokio::sync::Mutex<()>,
    pub notified: Mutex<Notified>,
    /// Candles of the asset chart. Kept after expiry so a rate-limited request can still show
    /// the last series.
    pub candles: Mutex<CandleCache>,
    /// Coins whose daily price series was already downloaded in this session.
    pub history_prefetched: Mutex<std::collections::HashSet<String>>,
}

impl Ctx {
    pub fn new(store: Store, data_dir: PathBuf, version: String) -> Self {
        let settings = store.settings().unwrap_or_default();
        let ctx = Ctx {
            quotes: RwLock::new(Arc::new(build_quote_service(&settings.provider))),
            history: Arc::new(QuoteService::coingecko(secrets::get("coingecko"))),
            aave: RwLock::new(Arc::new(AaveService::new(None, settings.rpc_urls.clone()))),
            store: Mutex::new(store),
            db_path: Mutex::new(crate::db_location::default_path(&data_dir)),
            db_missing: Mutex::new(None),
            lock: Mutex::new(crate::lock::AppLock::new(settings.app_lock)),
            data_dir,
            version,
            pending_file: Mutex::new(None),
            refresh_lock: tokio::sync::Mutex::new(()),
            urutau_sync_lock: tokio::sync::Mutex::new(()),
            notified: Mutex::new(HashMap::new()),
            candles: Mutex::new(HashMap::new()),
            history_prefetched: Mutex::new(Default::default()),
        };
        // 60 s reuse window survives restarts.
        let last = ctx.store().get_kv("last_quote_at").ok().flatten();
        ctx.quotes().set_last_success(last);
        ctx
    }

    pub fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn quotes(&self) -> Arc<QuoteService> {
        self.quotes.read().unwrap().clone()
    }

    pub fn aave(&self) -> Arc<AaveService> {
        self.aave.read().unwrap().clone()
    }

    /// Rebuilds network services after preferences or API keys change.
    pub fn reconfigure(&self) {
        let settings = self.store().settings().unwrap_or_default();
        let last = self.store().get_kv("last_quote_at").ok().flatten();
        let svc = build_quote_service(&settings.provider);
        svc.set_last_success(last);
        *self.quotes.write().unwrap() = Arc::new(svc);
        *self.aave.write().unwrap() = Arc::new(AaveService::new(None, settings.rpc_urls));
    }

    pub fn backups_dir(&self) -> PathBuf {
        self.data_dir.join("backups")
    }
}

fn build_quote_service(provider: &str) -> QuoteService {
    match provider {
        "coinmarketcap" => QuoteService::new(
            Box::new(CoinMarketCap::new(secrets::get("coinmarketcap"))),
            Some(Box::new(portfolio_quotes::Binance::new())),
        ),
        _ => QuoteService::coingecko(secrets::get("coingecko")),
    }
}
