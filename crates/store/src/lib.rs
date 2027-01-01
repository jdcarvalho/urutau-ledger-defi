//! Local persistence on SQLite (C1.2).
//!
//! Each entity is a row keyed by id with a few indexed columns and the full record as JSON
//! (`data`), so the domain types stay the single source of the shape. Schema changes go
//! through numbered migrations tracked in `PRAGMA user_version`. Multi-row changes run inside
//! SQL transactions (atomic writes).

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, NaiveDate, Utc};
use portfolio_core::api::{ChartDrawing, DefiSnapshot};
use portfolio_core::defi::{BorrowRound, DefiAccount, DefiEvent};
use portfolio_core::model::{Asset, Transaction, Wallet};
use portfolio_core::quote::{CatalogCoin, FxTable, Quote};
use portfolio_core::settings::Settings;
use portfolio_sync::crypto::Key;
use rusqlite::{params, Connection, OptionalExtension};
use rust_decimal::Decimal;
use serde::{de::DeserializeOwned, Serialize};

mod encryption;
mod sync;
pub use encryption::{discard_replaced, file_state, recover, sibling, FileState};
pub use sync::ApplyReport;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0} not found")]
    NotFound(String),
    #[error("sync: {0}")]
    Sync(String),
    /// Encrypted with another key, opened without one, or not a database at all.
    #[error("the key does not open this database")]
    WrongKey,
    #[error("file error: {0}")]
    File(#[from] std::io::Error),
    /// The converted copy is not identical to the original: the original stays in use.
    #[error("the copy does not match the original: {0}")]
    Mismatch(String),
    /// The database could not be opened again after a failed replacement. The file on disk is
    /// right, but this process has no database: the app has to restart.
    #[error("the database has to be opened again: {0}")]
    Reopen(String),
}

pub type StoreResult<T> = Result<T, StoreError>;

const MIGRATIONS: &[&str] = &[
    // v1 — MVP
    r#"
    CREATE TABLE wallets (id TEXT PRIMARY KEY, ord INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL);
    CREATE TABLE assets (id TEXT PRIMARY KEY, wallet_id TEXT NOT NULL REFERENCES wallets(id) ON DELETE CASCADE, data TEXT NOT NULL);
    CREATE INDEX assets_wallet ON assets(wallet_id);
    CREATE TABLE transactions (id TEXT PRIMARY KEY, asset_id TEXT NOT NULL REFERENCES assets(id) ON DELETE CASCADE, date TEXT NOT NULL, data TEXT NOT NULL);
    CREATE INDEX transactions_asset ON transactions(asset_id, date);
    CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE price_cache (coin_id TEXT PRIMARY KEY, fetched_at TEXT NOT NULL, data TEXT NOT NULL);
    CREATE TABLE catalog (id TEXT PRIMARY KEY, symbol TEXT NOT NULL, name TEXT NOT NULL, rank INTEGER, data TEXT NOT NULL);
    CREATE INDEX catalog_symbol ON catalog(symbol);
    CREATE TABLE rebalance_state (wallet_id TEXT PRIMARY KEY, data TEXT NOT NULL);
    "#,
    // v2 — Aave (v1.1)
    r#"
    CREATE TABLE defi_accounts (id TEXT PRIMARY KEY, data TEXT NOT NULL);
    CREATE TABLE defi_events (
        id TEXT PRIMARY KEY,
        account_id TEXT NOT NULL REFERENCES defi_accounts(id) ON DELETE CASCADE,
        chain TEXT NOT NULL, tx_hash TEXT NOT NULL, log_index INTEGER NOT NULL, type TEXT NOT NULL,
        date TEXT NOT NULL, data TEXT NOT NULL,
        UNIQUE(account_id, chain, tx_hash, log_index, type)
    );
    CREATE INDEX defi_events_account ON defi_events(account_id, date);
    CREATE TABLE borrow_rounds (id TEXT PRIMARY KEY, account_id TEXT NOT NULL REFERENCES defi_accounts(id) ON DELETE CASCADE, data TEXT NOT NULL);
    CREATE TABLE defi_snapshots (account_id TEXT PRIMARY KEY REFERENCES defi_accounts(id) ON DELETE CASCADE, data TEXT NOT NULL);
    CREATE TABLE price_history (coin_id TEXT NOT NULL, day TEXT NOT NULL, usd TEXT NOT NULL, PRIMARY KEY (coin_id, day));
    "#,
    // v3 — PTAX for the income tax report (v1.21)
    r#"
    CREATE TABLE fx_history (currency TEXT NOT NULL, day TEXT NOT NULL, buy TEXT NOT NULL, sell TEXT NOT NULL, PRIMARY KEY (currency, day));
    "#, // v4 — Urutau Sync: change log and per-record versions (see sync.rs)
    sync::MIGRATION,
    // v5 — Urutau Sync: Aave accounts, borrow rounds, manual adjustments and classifications
    sync::MIGRATION_DEFI,
    // v6 — Urutau Sync: resending keeps each record's real version
    sync::MIGRATION_RESEND,
    // v7 — Urutau Sync: the supply's source amount travels too
    sync::MIGRATION_SOURCE_AMOUNT,
    // v8 — drawings on the asset charts
    r#"
    CREATE TABLE chart_drawings (id TEXT PRIMARY KEY, coin_id TEXT NOT NULL, data TEXT NOT NULL);
    CREATE INDEX chart_drawings_coin ON chart_drawings(coin_id);
    "#,
    // v9 — Urutau Sync: chart drawings and indicators
    sync::MIGRATION_CHARTS,
    // v10 — Urutau Sync: history read from Aave and the wallet entries derived from it
    sync::MIGRATION_HISTORY,
];

pub const SCHEMA_VERSION: u32 = MIGRATIONS.len() as u32;

/// Settings with this prefix hold the chart's indicators, one each, and travel in Urutau Sync.
pub(crate) const CHART_INDICATOR: &str = "chart.indicator.";

pub struct Store {
    conn: Connection,
    /// Set when the file is encrypted.
    key: Option<Key>,
}

fn to_json<T: Serialize>(v: &T) -> StoreResult<String> {
    Ok(serde_json::to_string(v)?)
}

fn from_json<T: DeserializeOwned>(s: &str) -> StoreResult<T> {
    Ok(serde_json::from_str(s)?)
}

impl Store {
    pub fn open(path: &Path) -> StoreResult<Self> {
        Self::init(Connection::open(path)?, None)
    }

    /// Writes a consistent copy of the whole database to `path` (which must not exist), encrypted
    /// with the same key when the database is.
    pub fn copy_to(&self, path: &Path) -> StoreResult<()> {
        self.conn
            .execute("VACUUM INTO ?1", [path.to_string_lossy().as_ref()])?;
        Ok(())
    }

    pub fn in_memory() -> StoreResult<Self> {
        Self::init(Connection::open_in_memory()?, None)
    }

    fn init(conn: Connection, key: Option<Key>) -> StoreResult<Self> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;",
        )?;
        let mut s = Store { conn, key };
        s.migrate()?;
        Ok(s)
    }

    pub fn schema_version(&self) -> StoreResult<u32> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    fn migrate(&mut self) -> StoreResult<()> {
        let current = self.schema_version()? as usize;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as u32)?;
            tx.commit()?;
        }
        Ok(())
    }

    /// Runs `f` inside one SQL transaction (all or nothing).
    pub fn atomic<T>(&mut self, f: impl FnOnce(&Store) -> StoreResult<T>) -> StoreResult<T> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(v) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(e)
            }
        }
    }

    fn list<T: DeserializeOwned>(
        &self,
        sql: &str,
        p: impl rusqlite::Params,
    ) -> StoreResult<Vec<T>> {
        let mut st = self.conn.prepare_cached(sql)?;
        let rows = st.query_map(p, |r| r.get::<_, String>(0))?;
        rows.map(|r| from_json(&r?)).collect()
    }

    fn one<T: DeserializeOwned>(
        &self,
        sql: &str,
        p: impl rusqlite::Params,
    ) -> StoreResult<Option<T>> {
        let v: Option<String> = self.conn.query_row(sql, p, |r| r.get(0)).optional()?;
        v.map(|s| from_json(&s)).transpose()
    }

    // ---------- wallets ----------

    pub fn wallets(&self) -> StoreResult<Vec<Wallet>> {
        self.list("SELECT data FROM wallets ORDER BY ord, rowid", [])
    }

    pub fn wallet(&self, id: &str) -> StoreResult<Wallet> {
        self.one("SELECT data FROM wallets WHERE id = ?1", [id])?
            .ok_or_else(|| StoreError::NotFound(format!("wallet {id}")))
    }

    pub fn upsert_wallet(&self, w: &Wallet) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO wallets (id, ord, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET ord = excluded.ord, data = excluded.data",
            params![w.id, w.order, to_json(w)?],
        )?;
        Ok(())
    }

    pub fn delete_wallet(&self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM wallets WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---------- assets ----------

    pub fn assets(&self) -> StoreResult<Vec<Asset>> {
        self.list("SELECT data FROM assets ORDER BY rowid", [])
    }

    pub fn assets_of(&self, wallet_id: &str) -> StoreResult<Vec<Asset>> {
        self.list(
            "SELECT data FROM assets WHERE wallet_id = ?1 ORDER BY rowid",
            [wallet_id],
        )
    }

    pub fn asset(&self, id: &str) -> StoreResult<Asset> {
        self.one("SELECT data FROM assets WHERE id = ?1", [id])?
            .ok_or_else(|| StoreError::NotFound(format!("asset {id}")))
    }

    pub fn upsert_asset(&self, a: &Asset) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO assets (id, wallet_id, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET wallet_id = excluded.wallet_id, data = excluded.data",
            params![a.id, a.wallet_id, to_json(a)?],
        )?;
        Ok(())
    }

    pub fn delete_asset(&self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM assets WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---------- transactions ----------

    pub fn transactions(&self) -> StoreResult<Vec<Transaction>> {
        self.list("SELECT data FROM transactions ORDER BY date, rowid", [])
    }

    pub fn transactions_of(&self, asset_id: &str) -> StoreResult<Vec<Transaction>> {
        self.list(
            "SELECT data FROM transactions WHERE asset_id = ?1 ORDER BY date, rowid",
            [asset_id],
        )
    }

    pub fn transaction(&self, id: &str) -> StoreResult<Transaction> {
        self.one("SELECT data FROM transactions WHERE id = ?1", [id])?
            .ok_or_else(|| StoreError::NotFound(format!("transaction {id}")))
    }

    pub fn upsert_transaction(&self, t: &Transaction) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO transactions (id, asset_id, date, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET asset_id = excluded.asset_id, date = excluded.date, data = excluded.data",
            params![t.id, t.asset_id, t.date.to_rfc3339(), to_json(t)?],
        )?;
        Ok(())
    }

    pub fn delete_transaction(&self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM transactions WHERE id = ?1", [id])?;
        Ok(())
    }

    // ---------- settings & key/value ----------

    pub fn get_kv<T: DeserializeOwned>(&self, key: &str) -> StoreResult<Option<T>> {
        self.one("SELECT value FROM settings WHERE key = ?1", [key])
    }

    pub fn set_kv<T: Serialize>(&self, key: &str, v: &T) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, to_json(v)?],
        )?;
        Ok(())
    }

    pub fn delete_kv(&self, key: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    pub fn settings(&self) -> StoreResult<Settings> {
        if let Some(s) = self.get_kv("settings")? {
            return Ok(s);
        }
        // Never saved: a fresh install gets the first-run setup; a database already in use (it
        // has wallets) keeps what it showed before English became the default and no setup.
        if self.wallets()?.is_empty() {
            Ok(Settings::default())
        } else {
            Ok(Settings {
                language: "pt-BR".into(),
                onboarded: true,
                ..Settings::default()
            })
        }
    }

    pub fn save_settings(&self, s: &Settings) -> StoreResult<()> {
        self.set_kv("settings", s)
    }

    // ---------- quotes ----------

    pub fn quotes(&self) -> StoreResult<HashMap<String, Quote>> {
        let v: Vec<Quote> = self.list("SELECT data FROM price_cache", [])?;
        Ok(v.into_iter().map(|q| (q.coin_id.clone(), q)).collect())
    }

    pub fn save_quotes(&self, quotes: &[Quote]) -> StoreResult<()> {
        for q in quotes {
            self.conn.execute(
                "INSERT INTO price_cache (coin_id, fetched_at, data) VALUES (?1, ?2, ?3)
                 ON CONFLICT(coin_id) DO UPDATE SET fetched_at = excluded.fetched_at, data = excluded.data",
                params![q.coin_id, q.fetched_at.to_rfc3339(), to_json(q)?],
            )?;
        }
        Ok(())
    }

    pub fn fx(&self) -> StoreResult<FxTable> {
        Ok(self.get_kv("fx")?.unwrap_or_default())
    }

    pub fn save_fx(&self, fx: &FxTable) -> StoreResult<()> {
        self.set_kv("fx", fx)
    }

    // ---------- catalog ----------

    pub fn replace_catalog(&mut self, coins: &[CatalogCoin]) -> StoreResult<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM catalog", [])?;
        {
            let mut st = tx.prepare("INSERT OR REPLACE INTO catalog (id, symbol, name, rank, data) VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for c in coins {
                st.execute(params![
                    c.id,
                    c.symbol.to_lowercase(),
                    c.name.to_lowercase(),
                    c.rank,
                    to_json(c)?
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO settings (key, value) VALUES ('catalog_updated_at', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [to_json(&Utc::now())?],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn catalog_updated_at(&self) -> StoreResult<Option<DateTime<Utc>>> {
        self.get_kv("catalog_updated_at")
    }

    pub fn catalog_size(&self) -> StoreResult<u32> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM catalog", [], |r| r.get(0))?)
    }

    /// Exact symbol matches first, then prefix matches, then name contains; by market cap rank.
    pub fn search_catalog(&self, query: &str, limit: u32) -> StoreResult<Vec<CatalogCoin>> {
        let q = query.trim().to_lowercase();
        if q.is_empty() {
            return Ok(vec![]);
        }
        self.list(
            "SELECT data FROM catalog
             WHERE symbol = ?1 OR symbol LIKE ?2 OR name LIKE ?3 OR id = ?1
             ORDER BY (symbol = ?1) DESC, (symbol LIKE ?2) DESC, COALESCE(rank, 1000000), name
             LIMIT ?4",
            params![q, format!("{q}%"), format!("%{q}%"), limit],
        )
    }

    pub fn catalog_by_id(&self, id: &str) -> StoreResult<Option<CatalogCoin>> {
        self.one("SELECT data FROM catalog WHERE id = ?1", [id])
    }

    pub fn catalog_by_symbol(&self, symbol: &str) -> StoreResult<Option<CatalogCoin>> {
        self.one(
            "SELECT data FROM catalog WHERE symbol = ?1 ORDER BY COALESCE(rank, 1000000) LIMIT 1",
            [symbol.to_lowercase()],
        )
    }

    // ---------- rebalance state ----------

    pub fn rebalance_state<T: DeserializeOwned>(&self, wallet_id: &str) -> StoreResult<Option<T>> {
        self.one(
            "SELECT data FROM rebalance_state WHERE wallet_id = ?1",
            [wallet_id],
        )
    }

    pub fn set_rebalance_state<T: Serialize>(
        &self,
        wallet_id: &str,
        v: Option<&T>,
    ) -> StoreResult<()> {
        match v {
            Some(v) => self.conn.execute(
                "INSERT INTO rebalance_state (wallet_id, data) VALUES (?1, ?2) ON CONFLICT(wallet_id) DO UPDATE SET data = excluded.data",
                params![wallet_id, to_json(v)?],
            )?,
            None => self.conn.execute("DELETE FROM rebalance_state WHERE wallet_id = ?1", [wallet_id])?,
        };
        Ok(())
    }

    // ---------- DeFi ----------

    pub fn defi_accounts(&self) -> StoreResult<Vec<DefiAccount>> {
        self.list("SELECT data FROM defi_accounts ORDER BY rowid", [])
    }

    pub fn defi_account(&self, id: &str) -> StoreResult<DefiAccount> {
        self.one("SELECT data FROM defi_accounts WHERE id = ?1", [id])?
            .ok_or_else(|| StoreError::NotFound(format!("defi account {id}")))
    }

    pub fn upsert_defi_account(&self, a: &DefiAccount) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO defi_accounts (id, data) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![a.id, to_json(a)?],
        )?;
        Ok(())
    }

    pub fn delete_defi_account(&self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM defi_accounts WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Moves an event to another account (`e.account_id` is the new owner).
    pub fn move_defi_event(&self, e: &DefiEvent) -> StoreResult<()> {
        self.conn.execute(
            "UPDATE defi_events SET account_id = ?2, data = ?3 WHERE id = ?1",
            params![e.id, e.account_id, to_json(e)?],
        )?;
        Ok(())
    }

    /// Moves a borrow round to another account (`r.account_id` is the new owner).
    pub fn move_borrow_round(&self, r: &BorrowRound) -> StoreResult<()> {
        self.conn.execute(
            "UPDATE borrow_rounds SET account_id = ?2, data = ?3 WHERE id = ?1",
            params![r.id, r.account_id, to_json(r)?],
        )?;
        Ok(())
    }

    /// Forgets everything read for an account (events, rounds, snapshot); the account stays.
    pub fn clear_defi_account_data(&self, account_id: &str) -> StoreResult<()> {
        for sql in [
            "DELETE FROM defi_events WHERE account_id = ?1",
            "DELETE FROM borrow_rounds WHERE account_id = ?1",
            "DELETE FROM defi_snapshots WHERE account_id = ?1",
        ] {
            self.conn.execute(sql, [account_id])?;
        }
        Ok(())
    }

    pub fn defi_events(&self, account_id: &str) -> StoreResult<Vec<DefiEvent>> {
        self.list(
            "SELECT data FROM defi_events WHERE account_id = ?1 ORDER BY date, log_index",
            [account_id],
        )
    }

    pub fn all_defi_events(&self) -> StoreResult<Vec<DefiEvent>> {
        self.list("SELECT data FROM defi_events ORDER BY date, log_index", [])
    }

    pub fn defi_event(&self, id: &str) -> StoreResult<DefiEvent> {
        self.one("SELECT data FROM defi_events WHERE id = ?1", [id])?
            .ok_or_else(|| StoreError::NotFound(format!("defi event {id}")))
    }

    /// Updates an event by id (classification, notes…).
    pub fn upsert_defi_event(&self, e: &DefiEvent) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO defi_events (id, account_id, chain, tx_hash, log_index, type, date, data)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET data = excluded.data, date = excluded.date",
            params![
                e.id,
                e.account_id,
                e.chain,
                e.tx_hash.to_lowercase(),
                e.log_index,
                serde_json::to_value(e.event_type)?
                    .as_str()
                    .unwrap_or_default(),
                e.date.to_rfc3339(),
                to_json(e)?
            ],
        )?;
        Ok(())
    }

    /// Import merge: the file's event wins, also over a local event with another id but the
    /// same natural key (chain, txHash, logIndex, type).
    pub fn import_defi_event(&self, e: &DefiEvent) -> StoreResult<()> {
        self.conn.execute(
            "DELETE FROM defi_events WHERE account_id = ?1 AND chain = ?2 AND tx_hash = ?3 AND log_index = ?4 AND type = ?5 AND id <> ?6",
            params![
                e.account_id,
                e.chain,
                e.tx_hash.to_lowercase(),
                e.log_index,
                serde_json::to_value(e.event_type)?.as_str().unwrap_or_default(),
                e.id
            ],
        )?;
        self.upsert_defi_event(e)
    }

    /// Inserts synced events, matching by (chain, txHash, logIndex, type): existing events
    /// keep their id and classification. Returns the number of new events.
    pub fn merge_synced_events(&mut self, events: &[DefiEvent]) -> StoreResult<u32> {
        let tx = self.conn.transaction()?;
        let mut added = 0;
        {
            let mut st = tx.prepare(
                "INSERT INTO defi_events (id, account_id, chain, tx_hash, log_index, type, date, data)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT DO NOTHING",
            )?;
            for e in events {
                added += st.execute(params![
                    e.id,
                    e.account_id,
                    e.chain,
                    e.tx_hash.to_lowercase(),
                    e.log_index,
                    serde_json::to_value(e.event_type)?
                        .as_str()
                        .unwrap_or_default(),
                    e.date.to_rfc3339(),
                    to_json(e)?
                ])? as u32;
            }
        }
        tx.commit()?;
        Ok(added)
    }

    /// Gives every Aave account and every event read from Aave the id all devices compute the
    /// same way ([`DefiAccount::deterministic_id`], [`DefiEvent::deterministic_id`]), moving the
    /// references along: what belongs to the account, borrow rounds (`eventIds`) and wallet
    /// entries derived from an event (`defiEventId`). Manual adjustments keep their id. Runs at
    /// startup and after an import; does nothing once every id is right. Returns how many
    /// accounts and events changed id.
    pub fn rekey_defi_events(&mut self) -> StoreResult<u32> {
        let moved_accounts = self.rekey_defi_accounts()?;
        Ok(moved_accounts + self.rekey_events_only()?)
    }

    fn rekey_defi_accounts(&mut self) -> StoreResult<u32> {
        let accounts = self.defi_accounts()?;
        self.atomic(|s| {
            let mut moved = 0;
            for acc in accounts {
                let new = acc.deterministic_id();
                if new == acc.id || s.defi_account(&new).is_ok() {
                    continue;
                }
                let old = acc.id.clone();
                s.upsert_defi_account(&DefiAccount { id: new.clone(), ..acc })?;
                for table in ["defi_events", "borrow_rounds", "defi_snapshots"] {
                    s.conn.execute(
                        &format!(
                            "UPDATE {table} SET account_id = ?2, data = json_set(data, '$.accountId', ?2) WHERE account_id = ?1"
                        ),
                        params![old, new],
                    )?;
                }
                s.delete_defi_account(&old)?;
                moved += 1;
            }
            Ok(moved)
        })
    }

    fn rekey_events_only(&mut self) -> StoreResult<u32> {
        let accounts = self.defi_accounts()?;
        self.atomic(|s| {
            let mut renames: HashMap<String, String> = HashMap::new();
            for acc in &accounts {
                for e in s.defi_events(&acc.id)? {
                    let new = e.deterministic_id(&acc.address);
                    if new == e.id {
                        continue;
                    }
                    // Taken only by a duplicate of the same event (same address and key): keep
                    // the old id rather than collide.
                    let taken: Option<i64> = s
                        .conn
                        .query_row("SELECT 1 FROM defi_events WHERE id = ?1", [&new], |r| r.get(0))
                        .optional()?;
                    if taken.is_none() && !renames.values().any(|v| v == &new) {
                        renames.insert(e.id.clone(), new);
                    }
                }
            }
            for (old, new) in &renames {
                s.conn.execute(
                    "UPDATE defi_events SET id = ?2, data = json_set(data, '$.id', ?2) WHERE id = ?1",
                    params![old, new],
                )?;
                s.conn.execute(
                    "UPDATE transactions SET data = json_set(data, '$.defiEventId', ?2)
                     WHERE json_extract(data, '$.defiEventId') = ?1",
                    params![old, new],
                )?;
            }
            if !renames.is_empty() {
                for mut r in s.all_borrow_rounds()? {
                    let mut changed = false;
                    for id in &mut r.event_ids {
                        if let Some(new) = renames.get(id) {
                            *id = new.clone();
                            changed = true;
                        }
                    }
                    if changed {
                        s.upsert_borrow_round(&r)?;
                    }
                }
            }
            Ok(renames.len() as u32)
        })
    }

    pub fn borrow_rounds(&self, account_id: &str) -> StoreResult<Vec<BorrowRound>> {
        self.list(
            "SELECT data FROM borrow_rounds WHERE account_id = ?1 ORDER BY rowid",
            [account_id],
        )
    }

    pub fn all_borrow_rounds(&self) -> StoreResult<Vec<BorrowRound>> {
        self.list("SELECT data FROM borrow_rounds ORDER BY rowid", [])
    }

    pub fn upsert_borrow_round(&self, r: &BorrowRound) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO borrow_rounds (id, account_id, data) VALUES (?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET data = excluded.data",
            params![r.id, r.account_id, to_json(r)?],
        )?;
        Ok(())
    }

    pub fn delete_borrow_round(&self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM borrow_rounds WHERE id = ?1", [id])?;
        Ok(())
    }

    pub fn defi_snapshot(&self, account_id: &str) -> StoreResult<Option<DefiSnapshot>> {
        self.one(
            "SELECT data FROM defi_snapshots WHERE account_id = ?1",
            [account_id],
        )
    }

    pub fn defi_snapshots(&self) -> StoreResult<Vec<DefiSnapshot>> {
        self.list("SELECT data FROM defi_snapshots", [])
    }

    pub fn save_defi_snapshot(&self, s: &DefiSnapshot) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO defi_snapshots (account_id, data) VALUES (?1, ?2) ON CONFLICT(account_id) DO UPDATE SET data = excluded.data",
            params![s.account_id, to_json(s)?],
        )?;
        Ok(())
    }

    // ---------- historical prices ----------

    pub fn price_at(&self, coin_id: &str, day: NaiveDate) -> StoreResult<Option<Decimal>> {
        let v: Option<String> = self
            .conn
            .query_row(
                "SELECT usd FROM price_history WHERE coin_id = ?1 AND day = ?2",
                params![coin_id, day.to_string()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(v.and_then(|s| s.parse().ok()))
    }

    pub fn save_price_at(&self, coin_id: &str, day: NaiveDate, usd: Decimal) -> StoreResult<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO price_history (coin_id, day, usd) VALUES (?1, ?2, ?3)",
            params![coin_id, day.to_string(), usd.to_string()],
        )?;
        Ok(())
    }

    /// PTAX closing quotes (BRL per unit) of a currency between two days, oldest first.
    pub fn ptax_between(
        &self,
        currency: &str,
        from: NaiveDate,
        to: NaiveDate,
    ) -> StoreResult<Vec<(NaiveDate, Decimal, Decimal)>> {
        let mut stmt = self.conn.prepare(
            "SELECT day, buy, sell FROM fx_history WHERE currency = ?1 AND day >= ?2 AND day <= ?3 ORDER BY day",
        )?;
        let rows = stmt.query_map(
            params![currency.to_uppercase(), from.to_string(), to.to_string()],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            },
        )?;
        let mut out = vec![];
        for r in rows {
            let (d, b, s) = r?;
            if let (Ok(d), Ok(b), Ok(s)) = (d.parse(), b.parse(), s.parse()) {
                out.push((d, b, s));
            }
        }
        Ok(out)
    }

    pub fn save_ptax(
        &self,
        currency: &str,
        quotes: &[(NaiveDate, Decimal, Decimal)],
    ) -> StoreResult<()> {
        let mut stmt = self.conn.prepare(
            "INSERT OR REPLACE INTO fx_history (currency, day, buy, sell) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (d, b, s) in quotes {
            stmt.execute(params![
                currency.to_uppercase(),
                d.to_string(),
                b.to_string(),
                s.to_string()
            ])?;
        }
        Ok(())
    }

    // ---------- chart drawings ----------

    /// Drawings of a coin's chart, in the order they were made.
    pub fn drawings(&self, coin_id: &str) -> StoreResult<Vec<ChartDrawing>> {
        let mut st = self
            .conn
            .prepare("SELECT data FROM chart_drawings WHERE coin_id = ?1 ORDER BY rowid")?;
        let rows = st.query_map([coin_id], |r| r.get::<_, String>(0))?;
        rows.map(|r| from_json(&r?)).collect()
    }

    pub fn upsert_drawing(&self, d: &ChartDrawing) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO chart_drawings (id, coin_id, data) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET coin_id = excluded.coin_id, data = excluded.data",
            params![d.id, d.coin_id, to_json(d)?],
        )?;
        Ok(())
    }

    pub fn delete_drawing(&self, id: &str) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM chart_drawings WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Chart indicators the user has set, by name. The same for every coin.
    pub fn chart_indicators(&self) -> StoreResult<BTreeMap<String, serde_json::Value>> {
        let mut st = self
            .conn
            .prepare("SELECT key, value FROM settings WHERE key GLOB ?1 || '*'")?;
        let rows = st.query_map([CHART_INDICATOR], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        rows.map(|r| {
            let (k, v) = r?;
            Ok((k[CHART_INDICATOR.len()..].to_string(), from_json(&v)?))
        })
        .collect()
    }

    pub fn save_chart_indicators(
        &self,
        changes: &BTreeMap<String, serde_json::Value>,
    ) -> StoreResult<()> {
        for (id, v) in changes {
            self.set_kv(&format!("{CHART_INDICATOR}{id}"), v)?;
        }
        Ok(())
    }

    // ---------- bulk (import/export) ----------

    /// Deletes all user data (keeps caches, settings and chart drawings, which no backup file
    /// could bring back).
    pub fn clear_user_data(&self) -> StoreResult<()> {
        self.conn.execute_batch(
            "DELETE FROM transactions; DELETE FROM assets; DELETE FROM wallets; DELETE FROM rebalance_state;
             DELETE FROM borrow_rounds; DELETE FROM defi_events; DELETE FROM defi_snapshots; DELETE FROM defi_accounts;",
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use portfolio_core::defi::{Classification, DefiEventType};
    use portfolio_core::model::{new_id, AssetKind, FundingSource, PriceSource, TxType};
    use rust_decimal_macros::dec;

    #[test]
    fn unsaved_settings_first_run_only_on_an_empty_database() {
        let s = Store::in_memory().unwrap();
        let fresh = s.settings().unwrap();
        assert!(!fresh.onboarded);
        assert_eq!(fresh.language, "en");
        s.upsert_wallet(&Wallet::new("Ledger", "#000")).unwrap();
        let in_use = s.settings().unwrap();
        assert!(in_use.onboarded);
        assert_eq!(in_use.language, "pt-BR");
    }

    fn sample(store: &Store) -> (Wallet, Asset, Transaction) {
        let w = Wallet::new("Ledger", "#F7931A");
        store.upsert_wallet(&w).unwrap();
        let a = Asset {
            id: new_id(),
            wallet_id: w.id.clone(),
            kind: AssetKind::Crypto,
            coin_id: Some("bitcoin".into()),
            symbol: "BTC".into(),
            name: "Bitcoin".into(),
            image: None,
            manual_price: None,
            manual_price_currency: None,
        };
        store.upsert_asset(&a).unwrap();
        let t = Transaction {
            id: new_id(),
            asset_id: a.id.clone(),
            tx_type: TxType::Buy,
            quantity: dec!(0.000000000000000001),
            unit_price: Some(dec!(350000.00)),
            price_source: PriceSource::User,
            price_currency: "BRL".into(),
            fee: dec!(12.50),
            fee_currency: Some("BRL".into()),
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: None,
            defi_event_id: None,
            date: Utc::now(),
            note: Some("Compra mensal".into()),
        };
        store.upsert_transaction(&t).unwrap();
        (w, a, t)
    }

    #[test]
    fn ptax_round_trip() {
        let s = Store::in_memory().unwrap();
        let d = |day| NaiveDate::from_ymd_opt(2025, 12, day).unwrap();
        let one: Decimal = "5.3463".parse().unwrap();
        let two: Decimal = "5.3469".parse().unwrap();
        s.save_ptax("usd", &[(d(1), one, two), (d(5), two, two)])
            .unwrap();
        let got = s.ptax_between("USD", d(1), d(3)).unwrap();
        assert_eq!(got, vec![(d(1), one, two)]);
    }

    #[test]
    fn drawings_belong_to_a_coin_and_keep_their_order() {
        use portfolio_core::api::{DrawingPoint, DrawingTool};
        let s = Store::in_memory().unwrap();
        let draw = |id: &str, coin: &str, price: f64| ChartDrawing {
            id: id.into(),
            coin_id: coin.into(),
            tool: DrawingTool::FibRetracement,
            points: vec![DrawingPoint {
                t: DateTime::from_timestamp(1_764_892_800, 0).unwrap(),
                price,
            }],
            color: "#3861fb".into(),
            text: None,
            style: Default::default(),
        };
        for d in [draw("b", "bitcoin", 1.5), draw("a", "bitcoin", 2.0)] {
            s.upsert_drawing(&d).unwrap();
        }
        s.upsert_drawing(&draw("c", "ethereum", 3.0)).unwrap();
        s.upsert_drawing(&draw("b", "bitcoin", 0.00001234)).unwrap();
        assert_eq!(
            s.drawings("bitcoin").unwrap(),
            vec![draw("b", "bitcoin", 0.00001234), draw("a", "bitcoin", 2.0)]
        );
        // Saved before drawings had a style.
        s.conn
            .execute(
                "UPDATE chart_drawings SET data = json_remove(data, '$.style') WHERE id = 'b'",
                [],
            )
            .unwrap();
        assert_eq!(s.drawings("bitcoin").unwrap()[0].style, Default::default());
        s.clear_user_data().unwrap();
        s.delete_drawing("a").unwrap();
        assert_eq!(s.drawings("bitcoin").unwrap().len(), 1);
        assert_eq!(s.drawings("ethereum").unwrap().len(), 1);
    }

    #[test]
    fn migrates_empty_database_to_latest() {
        let s = Store::in_memory().unwrap();
        assert_eq!(s.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn data_survives_reopen_with_full_precision() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("p.db");
        let (w, _, t) = {
            let s = Store::open(&path).unwrap();
            sample(&s)
        };
        let s = Store::open(&path).unwrap();
        assert_eq!(s.wallets().unwrap(), vec![w]);
        assert_eq!(s.transactions().unwrap(), vec![t.clone()]);
        assert_eq!(
            s.transaction(&t.id).unwrap().quantity.to_string(),
            "0.000000000000000001"
        );
    }

    #[test]
    fn deleting_wallet_cascades() {
        let s = Store::in_memory().unwrap();
        let (w, _, _) = sample(&s);
        s.delete_wallet(&w.id).unwrap();
        assert!(s.assets().unwrap().is_empty());
        assert!(s.transactions().unwrap().is_empty());
    }

    #[test]
    fn atomic_rolls_back_on_error() {
        let mut s = Store::in_memory().unwrap();
        let r: StoreResult<()> = s.atomic(|s| {
            s.upsert_wallet(&Wallet::new("A", "#000"))?;
            Err(StoreError::NotFound("boom".into()))
        });
        assert!(r.is_err());
        assert!(s.wallets().unwrap().is_empty());
    }

    #[test]
    fn catalog_search_ranks_symbol_matches() {
        let mut s = Store::in_memory().unwrap();
        let c = |id: &str, sym: &str, name: &str, rank| CatalogCoin {
            id: id.into(),
            symbol: sym.into(),
            name: name.into(),
            image: None,
            rank: Some(rank),
        };
        s.replace_catalog(&[
            c("bitcoin", "btc", "Bitcoin", 1),
            c("bitcoin-cash", "bch", "Bitcoin Cash", 20),
            c("wrapped-bitcoin", "wbtc", "Wrapped Bitcoin", 15),
        ])
        .unwrap();
        let r = s.search_catalog("btc", 10).unwrap();
        assert_eq!(r[0].id, "bitcoin");
        let r = s.search_catalog("bitcoin", 10).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].id, "bitcoin");
        assert!(s.catalog_updated_at().unwrap().is_some());
    }

    #[test]
    fn resync_keeps_classifications_and_does_not_duplicate() {
        let mut s = Store::in_memory().unwrap();
        let acc = DefiAccount {
            id: "acc".into(),
            protocol: "aave-v3".into(),
            address: "0x0".into(),
            ens: None,
            label: "Aave".into(),
            chains: vec!["ethereum".into()],
            display_units: vec![],
            last_synced_block: Default::default(),
            last_synced_at: None,
            history_start: None,
            target_leverage: None,
            reserve_usd: None,
        };
        s.upsert_defi_account(&acc).unwrap();
        let ev = DefiEvent {
            id: new_id(),
            account_id: "acc".into(),
            chain: "ethereum".into(),
            market: "0xpool".into(),
            tx_hash: "0xABC".into(),
            log_index: 0,
            event_type: DefiEventType::Supply,
            asset: "WBTC".into(),
            asset_address: None,
            amount: dec!(0.3),
            value_usd_at_date: None,
            debt_asset: None,
            debt_amount: None,
            is_debt: false,
            date: Utc::now(),
            classification: Classification::Leverage,
            reviewed: false,
            reason: None,
            note: None,
            borrow_round_id: None,
            destination_wallet_id: None,
            source_wallet_id: None,
            source_amount: None,
            ignored: false,
        };
        assert_eq!(s.merge_synced_events(std::slice::from_ref(&ev)).unwrap(), 1);
        let mut marked = s.defi_events("acc").unwrap()[0].clone();
        marked.classification = Classification::OwnCapital;
        marked.reviewed = true;
        s.upsert_defi_event(&marked).unwrap();
        // Second sync: same natural key, new uuid.
        let mut again = ev.clone();
        again.id = new_id();
        again.tx_hash = "0xabc".into();
        assert_eq!(s.merge_synced_events(&[again]).unwrap(), 0);
        let evs = s.defi_events("acc").unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].classification, Classification::OwnCapital);
    }

    #[test]
    fn rekey_gives_events_their_deterministic_id_and_moves_references() {
        use portfolio_core::defi::{BorrowKind, BorrowRound};
        let mut s = Store::in_memory().unwrap();
        let acc = DefiAccount {
            id: "acc".into(),
            protocol: "aave-v3".into(),
            address: "0xAbC0000000000000000000000000000000000001".into(),
            ens: None,
            label: "Aave".into(),
            chains: vec!["arbitrum".into()],
            display_units: vec![],
            last_synced_block: Default::default(),
            last_synced_at: None,
            history_start: None,
            target_leverage: None,
            reserve_usd: None,
        };
        s.upsert_defi_account(&acc).unwrap();
        let base = DefiEvent {
            id: new_id(),
            account_id: "acc".into(),
            chain: "arbitrum".into(),
            market: "0xpool".into(),
            tx_hash: "0xDEF".into(),
            log_index: 1,
            event_type: DefiEventType::Withdraw,
            asset: "WBTC".into(),
            asset_address: None,
            amount: dec!(0.1),
            value_usd_at_date: None,
            debt_asset: None,
            debt_amount: None,
            is_debt: false,
            date: Utc::now(),
            classification: Classification::Withdrawal,
            reviewed: true,
            reason: None,
            note: Some("pra viagem".into()),
            borrow_round_id: None,
            destination_wallet_id: None,
            source_wallet_id: None,
            source_amount: None,
            ignored: false,
        };
        let manual = DefiEvent {
            id: new_id(),
            tx_hash: format!("{}{}", portfolio_core::defi::ADJUSTMENT_TX_PREFIX, new_id()),
            event_type: DefiEventType::Adjustment,
            ..base.clone()
        };
        s.upsert_defi_event(&base).unwrap();
        s.upsert_defi_event(&manual).unwrap();
        let round = BorrowRound {
            id: "r1".into(),
            account_id: "acc".into(),
            kind: BorrowKind::Leverage,
            reason: "x".into(),
            note: None,
            event_ids: vec![base.id.clone(), manual.id.clone()],
            linked_transaction_ids: vec![],
        };
        s.upsert_borrow_round(&round).unwrap();
        let (w, a, mut t) = sample(&s);
        let _ = w;
        t.defi_event_id = Some(base.id.clone());
        t.asset_id = a.id.clone();
        s.upsert_transaction(&t).unwrap();

        s.save_defi_snapshot(&DefiSnapshot {
            account_id: "acc".into(),
            supplies: vec![],
            borrows: vec![],
            markets: vec![],
            blocks: Default::default(),
            fetched_at: Utc::now(),
            source: "test".into(),
        })
        .unwrap();

        assert_eq!(s.rekey_defi_events().unwrap(), 2);
        let acc_id = acc.deterministic_id();
        assert!(s.defi_account("acc").is_err());
        assert_eq!(s.defi_account(&acc_id).unwrap().label, "Aave");
        assert!(s.defi_snapshot(&acc_id).unwrap().is_some());
        let want = base.deterministic_id(&acc.address);
        let ids: Vec<String> = s
            .defi_events(&acc_id)
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect();
        assert!(ids.contains(&want) && ids.contains(&manual.id) && !ids.contains(&base.id));
        let moved = s.defi_event(&want).unwrap();
        assert_eq!(moved.note.as_deref(), Some("pra viagem"));
        assert_eq!(moved.account_id, acc_id);
        assert_eq!(s.borrow_rounds(&acc_id).unwrap()[0].account_id, acc_id);
        assert_eq!(
            s.borrow_rounds(&acc_id).unwrap()[0].event_ids,
            vec![want.clone(), manual.id.clone()]
        );
        assert_eq!(s.transaction(&t.id).unwrap().defi_event_id, Some(want));
        assert_eq!(s.rekey_defi_events().unwrap(), 0);
    }
}
