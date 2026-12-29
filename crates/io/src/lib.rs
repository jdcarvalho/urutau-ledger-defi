//! JSON export / import (RF5, C1.21–C1.23, C2.14).
//!
//! The file is the portable source of truth: transactions are stored and every derived value
//! (quantity, average cost, P&L) is recomputed. Quotes are not exported.

pub mod cmc;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use portfolio_core::api::{BackupInfo, ImportIssue, ImportMode, ImportPreview};
use portfolio_core::defi::{BorrowRound, DefiAccount, DefiEvent};
use portfolio_core::model::{Asset, Transaction, Wallet};
use portfolio_core::settings::Settings;
use portfolio_store::{Store, StoreError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Current file format. v1 = MVP; v2 adds `defiAccounts` (v1.1).
pub const SCHEMA_VERSION: u32 = 2;
pub const SCHEMA: &str = include_str!("../../../schema/portfolio.schema.json");
pub const MAX_BACKUPS: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum IoError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("file error: {0}")]
    File(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid file")]
    Invalid(Vec<ImportIssue>),
}

impl IoError {
    pub fn code(&self) -> &'static str {
        match self {
            IoError::Store(_) => "store.error",
            IoError::File(_) => "io.file",
            IoError::Json(_) => "import.invalid_json",
            IoError::Invalid(_) => "import.invalid_schema",
        }
    }
}

pub type IoResult<T> = Result<T, IoError>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PortfolioFile {
    pub schema_version: u32,
    pub exported_at: DateTime<Utc>,
    pub app_version: String,
    pub base_currency: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<Settings>,
    pub wallets: Vec<WalletFile>,
    #[serde(default)]
    pub defi_accounts: Vec<DefiAccountFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WalletFile {
    #[serde(flatten)]
    pub wallet: Wallet,
    #[serde(default)]
    pub assets: Vec<AssetFile>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AssetFile {
    #[serde(flatten)]
    pub asset: Asset,
    #[serde(default)]
    pub transactions: Vec<Transaction>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DefiAccountFile {
    #[serde(flatten)]
    pub account: DefiAccount,
    #[serde(default)]
    pub events: Vec<DefiEvent>,
    #[serde(default)]
    pub borrow_rounds: Vec<BorrowRound>,
}

impl PortfolioFile {
    pub fn counts(&self) -> (u32, u32, u32, u32, u32) {
        let assets = self.wallets.iter().map(|w| w.assets.len()).sum::<usize>();
        let txs = self
            .wallets
            .iter()
            .flat_map(|w| &w.assets)
            .map(|a| a.transactions.len())
            .sum::<usize>();
        let events = self
            .defi_accounts
            .iter()
            .map(|a| a.events.len())
            .sum::<usize>();
        (
            self.wallets.len() as u32,
            assets as u32,
            txs as u32,
            self.defi_accounts.len() as u32,
            events as u32,
        )
    }
}

// ---------------- export ----------------

/// Builds the file from the store. `wallet_id` exports a single wallet (no DeFi accounts).
pub fn export(
    store: &Store,
    app_version: &str,
    wallet_id: Option<&str>,
) -> IoResult<PortfolioFile> {
    let settings = store.settings()?;
    let mut txs_by_asset: std::collections::HashMap<String, Vec<Transaction>> = Default::default();
    for mut t in store.transactions()? {
        let k = std::mem::take(&mut t.asset_id);
        txs_by_asset.entry(k).or_default().push(t);
    }
    let all_assets = store.assets()?;
    let wallets = store
        .wallets()?
        .into_iter()
        .filter(|w| wallet_id.is_none_or(|id| w.id == id))
        .map(|wallet| {
            let assets = all_assets
                .iter()
                .filter(|a| a.wallet_id == wallet.id)
                .map(|a| {
                    let transactions = txs_by_asset.remove(&a.id).unwrap_or_default();
                    let mut asset = a.clone();
                    asset.wallet_id.clear();
                    AssetFile {
                        asset,
                        transactions,
                    }
                })
                .collect();
            WalletFile { wallet, assets }
        })
        .collect();
    let defi_accounts = if wallet_id.is_some() {
        vec![]
    } else {
        store
            .defi_accounts()?
            .into_iter()
            .map(|account| {
                let events = store
                    .defi_events(&account.id)?
                    .into_iter()
                    .map(|mut e| {
                        e.account_id.clear();
                        e
                    })
                    .collect();
                let borrow_rounds = store
                    .borrow_rounds(&account.id)?
                    .into_iter()
                    .map(|mut r| {
                        r.account_id.clear();
                        r
                    })
                    .collect();
                Ok(DefiAccountFile {
                    account,
                    events,
                    borrow_rounds,
                })
            })
            .collect::<IoResult<Vec<_>>>()?
    };
    Ok(PortfolioFile {
        schema_version: SCHEMA_VERSION,
        exported_at: Utc::now(),
        app_version: app_version.into(),
        base_currency: settings.base_currency.clone(),
        settings: Some(settings),
        wallets,
        defi_accounts,
    })
}

/// Writes atomically: temp file in the same folder, then rename.
pub fn write_file(path: &Path, file: &PortfolioFile) -> IoResult<()> {
    let text = serde_json::to_string_pretty(file)?;
    let tmp = path.with_extension("json.tmp");
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

// ---------------- import ----------------

/// `/wallets/0/assets/2/quantity` → `wallets[0].assets[2].quantity`
pub fn pointer_to_path(pointer: &str) -> String {
    let mut out = String::new();
    for seg in pointer.split('/').filter(|s| !s.is_empty()) {
        let seg = seg.replace("~1", "/").replace("~0", "~");
        if seg.chars().all(|c| c.is_ascii_digit()) {
            out.push_str(&format!("[{seg}]"));
        } else {
            if !out.is_empty() {
                out.push('.');
            }
            out.push_str(&seg);
        }
    }
    out
}

/// Upgrades older files in memory. v1 → v2: no structural change (DeFi accounts absent).
fn migrate(mut v: Value) -> Value {
    let ver = v.get("schemaVersion").and_then(Value::as_u64).unwrap_or(1);
    if ver < 2 {
        if let Some(o) = v.as_object_mut() {
            o.entry("defiAccounts")
                .or_insert_with(|| Value::Array(vec![]));
        }
    }
    v
}

fn issue(path: impl Into<String>, message: impl Into<String>) -> ImportIssue {
    ImportIssue {
        path: path.into(),
        message: message.into(),
    }
}

/// Parses, validates (JSON Schema + domain rules) and builds the preview. Never touches the store.
pub fn parse(text: &str) -> (Option<PortfolioFile>, ImportPreview) {
    let mut preview = ImportPreview {
        valid: false,
        errors: vec![],
        schema_version: None,
        exported_at: None,
        app_version: None,
        wallets: 0,
        assets: 0,
        transactions: 0,
        defi_accounts: 0,
        defi_events: 0,
        wallet_names: vec![],
    };
    let raw: Value = match serde_json::from_str(text) {
        Ok(v) => v,
        Err(e) => {
            preview.errors.push(issue(
                "",
                format!(
                    "JSON inválido (linha {}, coluna {}): {e}",
                    e.line(),
                    e.column()
                ),
            ));
            return (None, preview);
        }
    };
    preview.schema_version = raw
        .get("schemaVersion")
        .and_then(Value::as_u64)
        .map(|v| v as u32);
    if preview.schema_version.is_some_and(|v| v > SCHEMA_VERSION) {
        preview.errors.push(issue(
            "schemaVersion",
            format!(
                "arquivo de versão mais nova ({}) que o app suporta ({SCHEMA_VERSION})",
                preview.schema_version.unwrap()
            ),
        ));
        return (None, preview);
    }
    let schema: Value = serde_json::from_str(SCHEMA).expect("bundled schema is valid JSON");
    let validator = jsonschema::validator_for(&schema).expect("bundled schema compiles");
    for err in validator.iter_errors(&raw).take(50) {
        preview.errors.push(issue(
            pointer_to_path(&err.instance_path.to_string()),
            err.to_string(),
        ));
    }
    if !preview.errors.is_empty() {
        return (None, preview);
    }
    let migrated = migrate(raw);
    let file: PortfolioFile = match serde_path_to_error::deserialize(&migrated) {
        Ok(f) => f,
        Err(e) => {
            preview
                .errors
                .push(issue(e.path().to_string(), e.inner().to_string()));
            return (None, preview);
        }
    };
    preview.errors.extend(domain_issues(&file));
    let (w, a, t, d, e) = file.counts();
    preview.wallets = w;
    preview.assets = a;
    preview.transactions = t;
    preview.defi_accounts = d;
    preview.defi_events = e;
    preview.exported_at = Some(file.exported_at);
    preview.app_version = Some(file.app_version.clone());
    preview.wallet_names = file.wallets.iter().map(|w| w.wallet.name.clone()).collect();
    preview.valid = preview.errors.is_empty();
    (preview.valid.then_some(file), preview)
}

fn domain_issues(file: &PortfolioFile) -> Vec<ImportIssue> {
    let mut out = vec![];
    let mut ids = std::collections::HashSet::new();
    let mut dup = |id: &str, path: String, out: &mut Vec<ImportIssue>| {
        if !ids.insert(id.to_string()) {
            out.push(issue(path, format!("id duplicado: {id}")));
        }
    };
    for (wi, w) in file.wallets.iter().enumerate() {
        let wp = format!("wallets[{wi}]");
        dup(&w.wallet.id, format!("{wp}.id"), &mut out);
        if let Err(e) = w.wallet.validate() {
            out.push(issue(
                format!("{wp}.{}", e.field.unwrap_or_default()),
                e.code,
            ));
        }
        let asset_ids: std::collections::HashSet<&str> =
            w.assets.iter().map(|a| a.asset.id.as_str()).collect();
        for (ci, c) in w.wallet.cash_asset_ids.iter().enumerate() {
            if !asset_ids.contains(c.as_str()) {
                out.push(issue(
                    format!("{wp}.cashAssetIds[{ci}]"),
                    "ativo de caixa não pertence à carteira",
                ));
            }
        }
        for (ai, a) in w.assets.iter().enumerate() {
            let ap = format!("{wp}.assets[{ai}]");
            dup(&a.asset.id, format!("{ap}.id"), &mut out);
            let mut asset = a.asset.clone();
            asset.wallet_id = w.wallet.id.clone();
            if let Err(e) = asset.validate() {
                out.push(issue(
                    format!("{ap}.{}", e.field.unwrap_or_default()),
                    e.code,
                ));
            }
            for (ti, t) in a.transactions.iter().enumerate() {
                let tp = format!("{ap}.transactions[{ti}]");
                dup(&t.id, format!("{tp}.id"), &mut out);
                if let Err(e) = t.validate() {
                    out.push(issue(
                        format!("{tp}.{}", e.field.unwrap_or_default()),
                        e.code,
                    ));
                }
            }
        }
    }
    for (di, d) in file.defi_accounts.iter().enumerate() {
        let dp = format!("defiAccounts[{di}]");
        dup(&d.account.id, format!("{dp}.id"), &mut out);
        for (ei, e) in d.events.iter().enumerate() {
            dup(&e.id, format!("{dp}.events[{ei}].id"), &mut out);
            if !portfolio_core::defi::Classification::allowed(e.event_type, e.classification) {
                out.push(issue(
                    format!("{dp}.events[{ei}].classification"),
                    "classificação não permitida para o tipo do evento",
                ));
            }
        }
    }
    out
}

pub fn read_file(path: &Path) -> IoResult<(Option<PortfolioFile>, ImportPreview)> {
    let text = fs::read_to_string(path)?;
    Ok(parse(&text))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Applied {
    pub wallets: u32,
    pub transactions: u32,
    pub defi_events: u32,
}

/// Writes the file into the store in one SQL transaction.
/// Replace: everything is deleted first. Merge: same id → updated, new → added, nothing deleted.
pub fn apply(store: &mut Store, file: &PortfolioFile, mode: ImportMode) -> IoResult<Applied> {
    let r = store.atomic(|s| {
        if mode == ImportMode::Replace {
            s.clear_user_data()?;
            let mut settings = file
                .settings
                .clone()
                .unwrap_or_else(|| s.settings().unwrap_or_default());
            settings.base_currency = file.base_currency.clone();
            s.save_settings(&settings)?;
        }
        let mut applied = Applied::default();
        for w in &file.wallets {
            s.upsert_wallet(&w.wallet)?;
            applied.wallets += 1;
            for a in &w.assets {
                let mut asset = a.asset.clone();
                asset.wallet_id = w.wallet.id.clone();
                s.upsert_asset(&asset)?;
                for t in &a.transactions {
                    let mut t = t.clone();
                    t.asset_id = asset.id.clone();
                    s.upsert_transaction(&t)?;
                    applied.transactions += 1;
                }
            }
        }
        for d in &file.defi_accounts {
            s.upsert_defi_account(&d.account)?;
            for e in &d.events {
                let mut e = e.clone();
                e.account_id = d.account.id.clone();
                s.import_defi_event(&e)?;
                applied.defi_events += 1;
            }
            for r in &d.borrow_rounds {
                let mut r = r.clone();
                r.account_id = d.account.id.clone();
                s.upsert_borrow_round(&r)?;
            }
        }
        Ok(applied)
    })?;
    Ok(r)
}

// ---------------- backups ----------------

/// Saves the full state to `dir/backup-YYYYMMDD-HHMMSS.json` and keeps the last 10. When the
/// database is encrypted the backup is a copy of it instead (`.db`), encrypted with the same key.
pub fn backup(store: &Store, dir: &Path, app_version: &str) -> IoResult<PathBuf> {
    fs::create_dir_all(dir)?;
    let ext = if store.is_encrypted() { "db" } else { "json" };
    let mut path = dir.join(format!(
        "backup-{}.{ext}",
        Utc::now().format("%Y%m%d-%H%M%S%.3f")
    ));
    let mut n = 1;
    while path.exists() {
        path = dir.join(format!(
            "backup-{}-{n}.{ext}",
            Utc::now().format("%Y%m%d-%H%M%S%.3f")
        ));
        n += 1;
    }
    if store.is_encrypted() {
        store.copy_to(&path)?;
    } else {
        write_file(&path, &export(store, app_version, None)?)?;
    }
    prune_backups(dir, MAX_BACKUPS)?;
    Ok(path)
}

pub fn list_backups(dir: &Path) -> IoResult<Vec<BackupInfo>> {
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut v = vec![];
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let encrypted = name.ends_with(".db");
        if name.starts_with("backup-") && (encrypted || name.ends_with(".json")) {
            let meta = entry.metadata()?;
            let created: DateTime<Utc> = meta
                .modified()
                .map(DateTime::from)
                .unwrap_or_else(|_| Utc::now());
            v.push(BackupInfo {
                path: entry.path().to_string_lossy().to_string(),
                created_at: created,
                size_bytes: meta.len(),
                encrypted,
            });
        }
    }
    // Names sort chronologically.
    v.sort_by(|a, b| b.path.cmp(&a.path));
    Ok(v)
}

/// Deletes the readable (`.json`) automatic backups and says how many they were.
pub fn delete_plain_backups(dir: &Path) -> IoResult<u32> {
    let mut n = 0;
    for b in list_backups(dir)?.into_iter().filter(|b| !b.encrypted) {
        fs::remove_file(b.path)?;
        n += 1;
    }
    Ok(n)
}

fn prune_backups(dir: &Path, keep: usize) -> IoResult<()> {
    for old in list_backups(dir)?.into_iter().skip(keep) {
        fs::remove_file(old.path)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
