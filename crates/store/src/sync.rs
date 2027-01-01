//! Urutau Sync on top of the store.
//!
//! - **Recording.** SQLite triggers copy every change of a synced table into `sync_outbox`,
//!   cascaded deletes included, with the wall time of the change. They run only while sync is
//!   enabled and never while remote changes are being applied, so nothing echoes back.
//! - **Sending.** [`Store::take_outbox`] stamps the pending changes with the device's hybrid
//!   clock, in the order they happened, and records each stamp as the record's version.
//! - **Receiving.** [`Store::apply_remote`] keeps, per record, only an op newer than the version
//!   it has (last writer wins, deletions included) and writes it through the normal upserts.
//!
//! Synced: wallets, assets, transactions, rebalance state, Aave accounts, borrow rounds, manual
//! adjustments, what the user decided about each Aave event (classification, notes, wallets),
//! chart drawings and chart indicators (the only settings that travel), and the events read from
//! Aave. Their ids are the same everywhere, so devices that read the same history agree on it and
//! the classification finds its event. Transactions derived from an event (`defiEventId`) are sent
//! for devices that only read, and ignored here: each app derives its own again
//! ([`ApplyReport::defi_accounts`]).

use std::collections::BTreeSet;

use portfolio_core::api::ChartDrawing;
use portfolio_core::defi::{BorrowRound, DefiAccount, DefiEvent};
use portfolio_core::model::{Asset, Transaction, Wallet};
use portfolio_sync::merge::{winners, VersionIndex};
use portfolio_sync::{Clock, Entity, Hlc, Op, UnknownOp};
use rusqlite::{params, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

use crate::{Store, StoreError, StoreResult, CHART_INDICATOR};

pub(crate) const MIGRATION: &str = r#"
CREATE TABLE sync_control (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    enabled INTEGER NOT NULL DEFAULT 0,
    applying INTEGER NOT NULL DEFAULT 0
);
INSERT INTO sync_control (id) VALUES (1);
CREATE TABLE sync_outbox (seq INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT NOT NULL, id TEXT NOT NULL, ms INTEGER NOT NULL, data TEXT);
CREATE TABLE sync_versions (entity TEXT NOT NULL, id TEXT NOT NULL, hlc TEXT NOT NULL, PRIMARY KEY (entity, id));
CREATE TABLE sync_pending (entity TEXT NOT NULL, id TEXT NOT NULL, hlc TEXT NOT NULL, data TEXT, PRIMARY KEY (entity, id));
CREATE TABLE sync_state (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TRIGGER sync_wallets_ins AFTER INSERT ON wallets
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('wallet', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_wallets_upd AFTER UPDATE ON wallets
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('wallet', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_wallets_del AFTER DELETE ON wallets
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('wallet', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;

CREATE TRIGGER sync_assets_ins AFTER INSERT ON assets
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('asset', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_assets_upd AFTER UPDATE ON assets
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('asset', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_assets_del AFTER DELETE ON assets
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('asset', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;

CREATE TRIGGER sync_transactions_ins AFTER INSERT ON transactions
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_extract(NEW.data, '$.defiEventId') IS NULL
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('transaction', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_transactions_upd AFTER UPDATE ON transactions
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_extract(NEW.data, '$.defiEventId') IS NULL AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('transaction', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_transactions_del AFTER DELETE ON transactions
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_extract(OLD.data, '$.defiEventId') IS NULL
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('transaction', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;

CREATE TRIGGER sync_rebalance_ins AFTER INSERT ON rebalance_state
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('rebalance_state', NEW.wallet_id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_rebalance_upd AFTER UPDATE ON rebalance_state
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('rebalance_state', NEW.wallet_id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_rebalance_del AFTER DELETE ON rebalance_state
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('rebalance_state', OLD.wallet_id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;
"#;

/// v5: the Aave records. Accounts leave out what each device reads for itself (last block and
/// time read); events read from Aave send only what the user decided, and only once the user
/// touched it, so a device that reads the history later never overwrites a classification.
pub(crate) const MIGRATION_DEFI: &str = r#"
CREATE TRIGGER sync_defi_accounts_ins AFTER INSERT ON defi_accounts
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_account', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_accounts_upd AFTER UPDATE ON defi_accounts
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_remove(OLD.data, '$.lastSyncedBlock', '$.lastSyncedAt') IS NOT json_remove(NEW.data, '$.lastSyncedBlock', '$.lastSyncedAt')
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_account', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_accounts_del AFTER DELETE ON defi_accounts
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_account', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;

CREATE TRIGGER sync_borrow_rounds_ins AFTER INSERT ON borrow_rounds
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('borrow_round', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_borrow_rounds_upd AFTER UPDATE ON borrow_rounds
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('borrow_round', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_borrow_rounds_del AFTER DELETE ON borrow_rounds
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('borrow_round', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;

CREATE TRIGGER sync_defi_manual_ins AFTER INSERT ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash LIKE 'adjustment:%'
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_event', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_manual_upd AFTER UPDATE ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash LIKE 'adjustment:%' AND (OLD.data IS NOT NEW.data OR OLD.id IS NOT NEW.id)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_event', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_manual_del AFTER DELETE ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND OLD.tx_hash LIKE 'adjustment:%'
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_event', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;

CREATE TRIGGER sync_defi_classification_ins AFTER INSERT ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NOT NEW.tx_hash LIKE 'adjustment:%' AND (json_extract(NEW.data, '$.reviewed') = 1 OR json_extract(NEW.data, '$.ignored') = 1 OR json_extract(NEW.data, '$.reason') IS NOT NULL OR json_extract(NEW.data, '$.note') IS NOT NULL OR json_extract(NEW.data, '$.borrowRoundId') IS NOT NULL OR json_extract(NEW.data, '$.destinationWalletId') IS NOT NULL OR json_extract(NEW.data, '$.sourceWalletId') IS NOT NULL)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_classification', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_classification_upd AFTER UPDATE ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NOT NEW.tx_hash LIKE 'adjustment:%' AND (json_extract(OLD.data, '$.classification') IS NOT json_extract(NEW.data, '$.classification') OR json_extract(OLD.data, '$.reviewed') IS NOT json_extract(NEW.data, '$.reviewed') OR json_extract(OLD.data, '$.reason') IS NOT json_extract(NEW.data, '$.reason') OR json_extract(OLD.data, '$.note') IS NOT json_extract(NEW.data, '$.note') OR json_extract(OLD.data, '$.borrowRoundId') IS NOT json_extract(NEW.data, '$.borrowRoundId') OR json_extract(OLD.data, '$.destinationWalletId') IS NOT json_extract(NEW.data, '$.destinationWalletId') OR json_extract(OLD.data, '$.sourceWalletId') IS NOT json_extract(NEW.data, '$.sourceWalletId') OR json_extract(OLD.data, '$.ignored') IS NOT json_extract(NEW.data, '$.ignored'))
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_classification', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
"#;

/// v6: resending keeps each record's real version. While sync is off nothing is recorded, so a
/// change made then marks the record's version as unknown ([`STALE`]); turning sync on again
/// sends a record with the version it already had when it was not touched since, and with a new
/// stamp only when it was. Deletions travel too, so a record deleted elsewhere does not come back.
pub(crate) const MIGRATION_RESEND: &str = r#"
ALTER TABLE sync_outbox ADD COLUMN hlc TEXT;
CREATE TRIGGER sync_off_wallets_ins AFTER INSERT ON wallets
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'wallet' AND id = NEW.id; END;
CREATE TRIGGER sync_off_wallets_upd AFTER UPDATE ON wallets
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'wallet' AND id = NEW.id; END;
CREATE TRIGGER sync_off_wallets_del AFTER DELETE ON wallets
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'wallet' AND id = OLD.id; END;
CREATE TRIGGER sync_off_assets_ins AFTER INSERT ON assets
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'asset' AND id = NEW.id; END;
CREATE TRIGGER sync_off_assets_upd AFTER UPDATE ON assets
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'asset' AND id = NEW.id; END;
CREATE TRIGGER sync_off_assets_del AFTER DELETE ON assets
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'asset' AND id = OLD.id; END;
CREATE TRIGGER sync_off_transactions_ins AFTER INSERT ON transactions
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'transaction' AND id = NEW.id; END;
CREATE TRIGGER sync_off_transactions_upd AFTER UPDATE ON transactions
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'transaction' AND id = NEW.id; END;
CREATE TRIGGER sync_off_transactions_del AFTER DELETE ON transactions
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'transaction' AND id = OLD.id; END;
CREATE TRIGGER sync_off_rebalance_ins AFTER INSERT ON rebalance_state
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'rebalance_state' AND id = NEW.wallet_id; END;
CREATE TRIGGER sync_off_rebalance_upd AFTER UPDATE ON rebalance_state
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'rebalance_state' AND id = NEW.wallet_id; END;
CREATE TRIGGER sync_off_rebalance_del AFTER DELETE ON rebalance_state
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'rebalance_state' AND id = OLD.wallet_id; END;
CREATE TRIGGER sync_off_defi_accounts_ins AFTER INSERT ON defi_accounts
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_account' AND id = NEW.id; END;
CREATE TRIGGER sync_off_defi_accounts_upd AFTER UPDATE ON defi_accounts
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND json_remove(OLD.data, '$.lastSyncedBlock', '$.lastSyncedAt') IS NOT json_remove(NEW.data, '$.lastSyncedBlock', '$.lastSyncedAt')
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_account' AND id = NEW.id; END;
CREATE TRIGGER sync_off_defi_accounts_del AFTER DELETE ON defi_accounts
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_account' AND id = OLD.id; END;
CREATE TRIGGER sync_off_borrow_rounds_ins AFTER INSERT ON borrow_rounds
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'borrow_round' AND id = NEW.id; END;
CREATE TRIGGER sync_off_borrow_rounds_upd AFTER UPDATE ON borrow_rounds
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'borrow_round' AND id = NEW.id; END;
CREATE TRIGGER sync_off_borrow_rounds_del AFTER DELETE ON borrow_rounds
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'borrow_round' AND id = OLD.id; END;
CREATE TRIGGER sync_off_defi_manual_ins AFTER INSERT ON defi_events
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash LIKE 'adjustment:%'
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_event' AND id = NEW.id; END;
CREATE TRIGGER sync_off_defi_manual_upd AFTER UPDATE ON defi_events
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash LIKE 'adjustment:%' AND (OLD.data IS NOT NEW.data OR OLD.id IS NOT NEW.id)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_event' AND id = NEW.id; END;
CREATE TRIGGER sync_off_defi_manual_del AFTER DELETE ON defi_events
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.tx_hash LIKE 'adjustment:%'
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_event' AND id = OLD.id; END;
CREATE TRIGGER sync_off_defi_classification_upd AFTER UPDATE ON defi_events
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NOT NEW.tx_hash LIKE 'adjustment:%' AND (json_extract(OLD.data, '$.classification') IS NOT json_extract(NEW.data, '$.classification') OR json_extract(OLD.data, '$.reviewed') IS NOT json_extract(NEW.data, '$.reviewed') OR json_extract(OLD.data, '$.reason') IS NOT json_extract(NEW.data, '$.reason') OR json_extract(OLD.data, '$.note') IS NOT json_extract(NEW.data, '$.note') OR json_extract(OLD.data, '$.borrowRoundId') IS NOT json_extract(NEW.data, '$.borrowRoundId') OR json_extract(OLD.data, '$.destinationWalletId') IS NOT json_extract(NEW.data, '$.destinationWalletId') OR json_extract(OLD.data, '$.sourceWalletId') IS NOT json_extract(NEW.data, '$.sourceWalletId') OR json_extract(OLD.data, '$.ignored') IS NOT json_extract(NEW.data, '$.ignored'))
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_classification' AND id = NEW.id; END;
"#;

/// A version made unknown by a change while sync was off: older than any real one.
const STALE: &str = "0000000000000000-000000-~";

/// v7: what left the source wallet for a supply (`sourceAmount`, the rest a fee) travels with the
/// rest of the user's decisions on an event read from Aave.
pub(crate) const MIGRATION_SOURCE_AMOUNT: &str = r#"
DROP TRIGGER sync_defi_classification_ins;
DROP TRIGGER sync_defi_classification_upd;
DROP TRIGGER sync_off_defi_classification_upd;
CREATE TRIGGER sync_defi_classification_ins AFTER INSERT ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NOT NEW.tx_hash LIKE 'adjustment:%' AND (json_extract(NEW.data, '$.reviewed') = 1 OR json_extract(NEW.data, '$.ignored') = 1 OR json_extract(NEW.data, '$.reason') IS NOT NULL OR json_extract(NEW.data, '$.note') IS NOT NULL OR json_extract(NEW.data, '$.borrowRoundId') IS NOT NULL OR json_extract(NEW.data, '$.destinationWalletId') IS NOT NULL OR json_extract(NEW.data, '$.sourceWalletId') IS NOT NULL OR json_extract(NEW.data, '$.sourceAmount') IS NOT NULL)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_classification', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_classification_upd AFTER UPDATE ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NOT NEW.tx_hash LIKE 'adjustment:%' AND (json_extract(OLD.data, '$.classification') IS NOT json_extract(NEW.data, '$.classification') OR json_extract(OLD.data, '$.reviewed') IS NOT json_extract(NEW.data, '$.reviewed') OR json_extract(OLD.data, '$.reason') IS NOT json_extract(NEW.data, '$.reason') OR json_extract(OLD.data, '$.note') IS NOT json_extract(NEW.data, '$.note') OR json_extract(OLD.data, '$.borrowRoundId') IS NOT json_extract(NEW.data, '$.borrowRoundId') OR json_extract(OLD.data, '$.destinationWalletId') IS NOT json_extract(NEW.data, '$.destinationWalletId') OR json_extract(OLD.data, '$.sourceWalletId') IS NOT json_extract(NEW.data, '$.sourceWalletId') OR json_extract(OLD.data, '$.ignored') IS NOT json_extract(NEW.data, '$.ignored') OR json_extract(OLD.data, '$.sourceAmount') IS NOT json_extract(NEW.data, '$.sourceAmount'))
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_classification', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_off_defi_classification_upd AFTER UPDATE ON defi_events
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NOT NEW.tx_hash LIKE 'adjustment:%' AND (json_extract(OLD.data, '$.classification') IS NOT json_extract(NEW.data, '$.classification') OR json_extract(OLD.data, '$.reviewed') IS NOT json_extract(NEW.data, '$.reviewed') OR json_extract(OLD.data, '$.reason') IS NOT json_extract(NEW.data, '$.reason') OR json_extract(OLD.data, '$.note') IS NOT json_extract(NEW.data, '$.note') OR json_extract(OLD.data, '$.borrowRoundId') IS NOT json_extract(NEW.data, '$.borrowRoundId') OR json_extract(OLD.data, '$.destinationWalletId') IS NOT json_extract(NEW.data, '$.destinationWalletId') OR json_extract(OLD.data, '$.sourceWalletId') IS NOT json_extract(NEW.data, '$.sourceWalletId') OR json_extract(OLD.data, '$.ignored') IS NOT json_extract(NEW.data, '$.ignored') OR json_extract(OLD.data, '$.sourceAmount') IS NOT json_extract(NEW.data, '$.sourceAmount'))
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_classification' AND id = NEW.id; END;
"#;

/// v9: the charts. Drawings travel one by one; of the settings, only the chart indicators, one
/// record each. Drawings made before this version are queued where sync is already on.
pub(crate) const MIGRATION_CHARTS: &str = r#"
CREATE TRIGGER sync_chart_drawings_ins AFTER INSERT ON chart_drawings
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('chart_drawing', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_chart_drawings_upd AFTER UPDATE ON chart_drawings
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('chart_drawing', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_chart_drawings_del AFTER DELETE ON chart_drawings
WHEN (SELECT enabled AND NOT applying FROM sync_control)
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('chart_drawing', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;
CREATE TRIGGER sync_off_chart_drawings_ins AFTER INSERT ON chart_drawings
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'chart_drawing' AND id = NEW.id; END;
CREATE TRIGGER sync_off_chart_drawings_upd AFTER UPDATE ON chart_drawings
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'chart_drawing' AND id = NEW.id; END;
CREATE TRIGGER sync_off_chart_drawings_del AFTER DELETE ON chart_drawings
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control)
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'chart_drawing' AND id = OLD.id; END;
CREATE TRIGGER sync_chart_settings_ins AFTER INSERT ON settings
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NEW.key GLOB 'chart.indicator.*'
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('setting', NEW.key, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.value); END;
CREATE TRIGGER sync_chart_settings_upd AFTER UPDATE ON settings
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NEW.key GLOB 'chart.indicator.*' AND OLD.value IS NOT NEW.value
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('setting', NEW.key, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.value); END;
CREATE TRIGGER sync_off_chart_settings_ins AFTER INSERT ON settings
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NEW.key GLOB 'chart.indicator.*'
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'setting' AND id = NEW.key; END;
CREATE TRIGGER sync_off_chart_settings_upd AFTER UPDATE ON settings
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NEW.key GLOB 'chart.indicator.*' AND OLD.value IS NOT NEW.value
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'setting' AND id = NEW.key; END;
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'chart_drawing', id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), data FROM chart_drawings
    WHERE (SELECT enabled FROM sync_control) ORDER BY rowid;
"#;

/// v10: the history read from Aave and the wallet entries derived from it travel, for devices
/// that only read. An event goes without the user's decisions, which keep their own record, so
/// neither overwrites the other. Existing ones are queued where sync is already on. Events have
/// no deletion: they go with their account.
pub(crate) const MIGRATION_HISTORY: &str = r#"
CREATE TRIGGER sync_defi_history_ins AFTER INSERT ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash NOT LIKE 'adjustment:%'
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_history', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_history_upd AFTER UPDATE ON defi_events
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash NOT LIKE 'adjustment:%' AND (OLD.id IS NOT NEW.id OR json_remove(OLD.data, '$.classification', '$.reviewed', '$.reason', '$.note', '$.borrowRoundId', '$.destinationWalletId', '$.sourceWalletId', '$.sourceAmount', '$.ignored') IS NOT json_remove(NEW.data, '$.classification', '$.reviewed', '$.reason', '$.note', '$.borrowRoundId', '$.destinationWalletId', '$.sourceWalletId', '$.sourceAmount', '$.ignored'))
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_history', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_off_defi_history_upd AFTER UPDATE ON defi_events
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND NEW.tx_hash NOT LIKE 'adjustment:%' AND (OLD.id IS NOT NEW.id OR json_remove(OLD.data, '$.classification', '$.reviewed', '$.reason', '$.note', '$.borrowRoundId', '$.destinationWalletId', '$.sourceWalletId', '$.sourceAmount', '$.ignored') IS NOT json_remove(NEW.data, '$.classification', '$.reviewed', '$.reason', '$.note', '$.borrowRoundId', '$.destinationWalletId', '$.sourceWalletId', '$.sourceAmount', '$.ignored'))
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_history' AND id = NEW.id; END;
CREATE TRIGGER sync_defi_entry_ins AFTER INSERT ON transactions
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_extract(NEW.data, '$.defiEventId') IS NOT NULL
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_entry', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_entry_upd AFTER UPDATE ON transactions
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_extract(NEW.data, '$.defiEventId') IS NOT NULL AND OLD.data IS NOT NEW.data
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_entry', NEW.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NEW.data); END;
CREATE TRIGGER sync_defi_entry_del AFTER DELETE ON transactions
WHEN (SELECT enabled AND NOT applying FROM sync_control) AND json_extract(OLD.data, '$.defiEventId') IS NOT NULL
BEGIN INSERT INTO sync_outbox (entity, id, ms, data) VALUES ('defi_entry', OLD.id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), NULL); END;
CREATE TRIGGER sync_off_defi_entry_ins AFTER INSERT ON transactions
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND json_extract(NEW.data, '$.defiEventId') IS NOT NULL
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_entry' AND id = NEW.id; END;
CREATE TRIGGER sync_off_defi_entry_upd AFTER UPDATE ON transactions
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND json_extract(NEW.data, '$.defiEventId') IS NOT NULL AND OLD.data IS NOT NEW.data
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_entry' AND id = NEW.id; END;
CREATE TRIGGER sync_off_defi_entry_del AFTER DELETE ON transactions
WHEN (SELECT NOT enabled AND NOT applying FROM sync_control) AND json_extract(OLD.data, '$.defiEventId') IS NOT NULL
BEGIN UPDATE sync_versions SET hlc = '0000000000000000-000000-~' WHERE entity = 'defi_entry' AND id = OLD.id; END;
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'defi_history', id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), data FROM defi_events
    WHERE tx_hash NOT LIKE 'adjustment:%' AND (SELECT enabled FROM sync_control) ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'defi_entry', id, CAST(ROUND((julianday('now') - 2440587.5) * 86400000) AS INTEGER), data FROM transactions
    WHERE json_extract(data, '$.defiEventId') IS NOT NULL AND (SELECT enabled FROM sync_control) ORDER BY date, rowid;
"#;

/// Seeds the outbox with every synced row that exists when sync is turned on.
const SEED: &str = r#"
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'wallet', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'wallet' AND v.id = wallets.id) FROM wallets ORDER BY ord, rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'asset', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'asset' AND v.id = assets.id) FROM assets ORDER BY rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'transaction', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'transaction' AND v.id = transactions.id) FROM transactions
    WHERE json_extract(data, '$.defiEventId') IS NULL ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'rebalance_state', wallet_id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'rebalance_state' AND v.id = rebalance_state.wallet_id) FROM rebalance_state;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'defi_account', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'defi_account' AND v.id = defi_accounts.id) FROM defi_accounts ORDER BY rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'borrow_round', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'borrow_round' AND v.id = borrow_rounds.id) FROM borrow_rounds ORDER BY rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'defi_event', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'defi_event' AND v.id = defi_events.id) FROM defi_events
    WHERE tx_hash LIKE 'adjustment:%' ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'defi_classification', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'defi_classification' AND v.id = defi_events.id) FROM defi_events
    WHERE tx_hash NOT LIKE 'adjustment:%' AND (json_extract(data, '$.reviewed') = 1 OR json_extract(data, '$.ignored') = 1 OR json_extract(data, '$.reason') IS NOT NULL OR json_extract(data, '$.note') IS NOT NULL OR json_extract(data, '$.borrowRoundId') IS NOT NULL OR json_extract(data, '$.destinationWalletId') IS NOT NULL OR json_extract(data, '$.sourceWalletId') IS NOT NULL OR json_extract(data, '$.sourceAmount') IS NOT NULL) ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'wallet' AND NOT EXISTS (SELECT 1 FROM wallets r WHERE r.id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'asset' AND NOT EXISTS (SELECT 1 FROM assets r WHERE r.id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'transaction' AND NOT EXISTS (SELECT 1 FROM transactions r WHERE r.id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'rebalance_state' AND NOT EXISTS (SELECT 1 FROM rebalance_state r WHERE r.wallet_id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'defi_account' AND NOT EXISTS (SELECT 1 FROM defi_accounts r WHERE r.id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'borrow_round' AND NOT EXISTS (SELECT 1 FROM borrow_rounds r WHERE r.id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'defi_event' AND NOT EXISTS (SELECT 1 FROM defi_events r WHERE r.id = v.id AND r.tx_hash LIKE 'adjustment:%');
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'chart_drawing', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'chart_drawing' AND v.id = chart_drawings.id) FROM chart_drawings ORDER BY rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'setting', key, ?1, value, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'setting' AND v.id = settings.key) FROM settings WHERE key GLOB 'chart.indicator.*';
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'chart_drawing' AND NOT EXISTS (SELECT 1 FROM chart_drawings r WHERE r.id = v.id);
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'defi_history', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'defi_history' AND v.id = defi_events.id) FROM defi_events
    WHERE tx_hash NOT LIKE 'adjustment:%' ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT 'defi_entry', id, ?1, data, (SELECT NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v WHERE v.entity = 'defi_entry' AND v.id = transactions.id) FROM transactions
    WHERE json_extract(data, '$.defiEventId') IS NOT NULL ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data, hlc) SELECT v.entity, v.id, ?1, NULL, NULLIF(v.hlc, '0000000000000000-000000-~') FROM sync_versions v
    WHERE v.entity = 'defi_entry' AND NOT EXISTS (SELECT 1 FROM transactions r WHERE r.id = v.id);
"#;

/// What travels of an event read from Aave: the user's decisions, plus the account to tell a
/// classification whose account was deleted from one whose event was not read yet.
const CLASSIFICATION_FIELDS: &[&str] = &[
    "accountId",
    "classification",
    "reviewed",
    "reason",
    "note",
    "borrowRoundId",
    "destinationWalletId",
    "sourceWalletId",
    "sourceAmount",
    "ignored",
];

/// What each device reads for itself and keeps out of an account op.
const ACCOUNT_LOCAL_FIELDS: &[&str] = &["lastSyncedBlock", "lastSyncedAt"];

/// The part of a stored record that travels.
fn outgoing(entity: Entity, data: serde_json::Value) -> serde_json::Value {
    match (entity, data) {
        (Entity::DefiClassification, serde_json::Value::Object(m)) => serde_json::Value::Object(
            CLASSIFICATION_FIELDS
                .iter()
                .map(|k| (k.to_string(), m.get(*k).cloned().unwrap_or_default()))
                .collect(),
        ),
        (Entity::DefiHistory, serde_json::Value::Object(mut m)) => {
            for k in CLASSIFICATION_FIELDS.iter().filter(|k| **k != "accountId") {
                m.remove(*k);
            }
            serde_json::Value::Object(m)
        }
        (Entity::DefiAccount, serde_json::Value::Object(mut m)) => {
            for k in ACCOUNT_LOCAL_FIELDS {
                m.remove(*k);
            }
            serde_json::Value::Object(m)
        }
        (_, d) => d,
    }
}

enum Outcome {
    Applied,
    Skipped,
    Parked,
    Dropped,
}

/// What [`Store::apply_remote`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    /// Written or deleted.
    pub applied: u32,
    /// Waiting for a parent that has not arrived yet (retried on the next apply).
    pub parked: u32,
    /// Children of a record that was deleted meanwhile: the deletion wins.
    pub dropped: u32,
    /// Kinds this version of the app does not sync yet, or records it can't read.
    pub skipped: u32,
    /// Aave accounts whose records changed: the app reads their history (a new account) and
    /// derives their wallet entries again.
    pub defi_accounts: Vec<String>,
}

fn entity_name(e: Entity) -> StoreResult<&'static str> {
    Ok(match e {
        Entity::Wallet => "wallet",
        Entity::Asset => "asset",
        Entity::Transaction => "transaction",
        Entity::RebalanceState => "rebalance_state",
        Entity::DefiAccount => "defi_account",
        Entity::BorrowRound => "borrow_round",
        Entity::DefiEvent => "defi_event",
        Entity::DefiClassification => "defi_classification",
        Entity::DefiHistory => "defi_history",
        Entity::DefiEntry => "defi_entry",
        Entity::Setting => "setting",
        Entity::ChartDrawing => "chart_drawing",
    })
}

fn parse_entity(s: &str) -> StoreResult<Entity> {
    serde_json::from_value(serde_json::Value::String(s.into())).map_err(StoreError::Json)
}

fn parse_hlc(s: &str) -> StoreResult<Hlc> {
    s.parse().map_err(|e| StoreError::Sync(format!("{e}")))
}

fn now_ms() -> u64 {
    chrono::Utc::now().timestamp_millis().max(0) as u64
}

impl VersionIndex for Store {
    fn version(&self, entity: Entity, id: &str) -> Option<Hlc> {
        let name = entity_name(entity).ok()?;
        self.conn
            .query_row(
                "SELECT hlc FROM sync_versions WHERE entity = ?1 AND id = ?2",
                params![name, id],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .and_then(|s| s.parse().ok())
    }
}

impl Store {
    pub fn sync_enabled(&self) -> StoreResult<bool> {
        Ok(self
            .conn
            .query_row("SELECT enabled FROM sync_control", [], |r| r.get(0))?)
    }

    /// Starts recording changes. Everything already in the database is queued once, so the other
    /// devices receive it too.
    pub fn enable_sync(&mut self) -> StoreResult<()> {
        if self.sync_enabled()? {
            return Ok(());
        }
        self.atomic(|s| {
            s.conn.execute("UPDATE sync_control SET enabled = 1", [])?;
            s.queue_everything()
        })
    }

    fn queue_everything(&self) -> StoreResult<()> {
        let ms = now_ms() as i64;
        for sql in SEED.split(';').map(str::trim).filter(|q| !q.is_empty()) {
            self.conn.execute(sql, [ms])?;
        }
        Ok(())
    }

    /// Queues everything again, for a service that no longer has it. A change still waiting to be
    /// sent stays as it is: it is newer than the version its record had.
    pub fn resend_everything(&mut self) -> StoreResult<()> {
        self.atomic(|s| {
            let last: i64 =
                s.conn
                    .query_row("SELECT COALESCE(MAX(seq), 0) FROM sync_outbox", [], |r| {
                        r.get(0)
                    })?;
            s.queue_everything()?;
            s.conn.execute(
                "DELETE FROM sync_outbox WHERE seq > ?1 AND EXISTS (SELECT 1 FROM sync_outbox w
                 WHERE w.seq <= ?1 AND w.entity = sync_outbox.entity AND w.id = sync_outbox.id)",
                [last],
            )?;
            Ok(())
        })
    }

    /// Stops recording and forgets what was waiting to be sent. Versions stay, so turning sync
    /// on again later does not let old remote changes overwrite newer local ones.
    pub fn disable_sync(&mut self) -> StoreResult<()> {
        self.atomic(|s| {
            s.conn
                .execute_batch("UPDATE sync_control SET enabled = 0; DELETE FROM sync_outbox; DELETE FROM sync_pending;")?;
            Ok(())
        })
    }

    /// Small device-local values: device id, last clock stamp, read cursor.
    pub fn sync_state<T: DeserializeOwned>(&self, key: &str) -> StoreResult<Option<T>> {
        self.one("SELECT value FROM sync_state WHERE key = ?1", [key])
    }

    pub fn set_sync_state<T: Serialize>(&self, key: &str, v: &T) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO sync_state (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, serde_json::to_string(v)?],
        )?;
        Ok(())
    }

    /// Pending local changes as ops, stamped in the order they happened, plus the last outbox
    /// position to acknowledge with [`Store::ack_outbox`] once they were sent. Several changes to
    /// the same record collapse into the last one.
    pub fn take_outbox(&mut self, clock: &mut Clock) -> StoreResult<(Vec<Op>, i64)> {
        self.atomic(|s| {
            let mut st = s
                .conn
                .prepare("SELECT seq, entity, id, ms, data, hlc FROM sync_outbox ORDER BY seq")?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(st);
            let mut last_seq = 0;
            let mut latest: std::collections::HashMap<(Entity, String), Op> = Default::default();
            for (seq, entity, id, ms, data, known) in rows {
                last_seq = seq;
                let entity = parse_entity(&entity)?;
                // A resend keeps the version the record already had; anything else is new now.
                let known = known.as_deref().filter(|h| *h != STALE);
                let hlc = match known.map(parse_hlc).transpose()? {
                    Some(h) => {
                        let _ = clock.observe(&h, ms.max(0) as u64);
                        h
                    }
                    None => clock.tick(ms.max(0) as u64),
                };
                let data = data
                    .map(|d| serde_json::from_str(&d))
                    .transpose()?
                    .map(|d| outgoing(entity, d));
                latest.insert(
                    (entity, id.clone()),
                    Op {
                        entity,
                        id,
                        hlc,
                        data,
                    },
                );
            }
            // An event queued and then given another id (an import) leaves only the last one.
            let mut ops: Vec<Op> = vec![];
            for op in latest.into_values() {
                if op.entity != Entity::DefiHistory || s.exists("defi_events", &op.id)? {
                    ops.push(op);
                }
            }
            ops.sort_by(|a, b| a.hlc.cmp(&b.hlc));
            for op in &ops {
                s.set_version(op.entity, &op.id, &op.hlc)?;
            }
            Ok((ops, last_seq))
        })
    }

    /// Forgets the changes up to `last_seq`: they were sent.
    pub fn ack_outbox(&self, last_seq: i64) -> StoreResult<()> {
        self.conn
            .execute("DELETE FROM sync_outbox WHERE seq <= ?1", [last_seq])?;
        Ok(())
    }

    /// Ops waiting for a parent (e.g. a classification whose event this device hasn't read).
    pub fn pending_len(&self) -> StoreResult<u32> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM sync_pending", [], |r| r.get(0))?)
    }

    /// Forgets the device-local values (device id, clock, cursor, folder).
    pub fn clear_sync_state(&self) -> StoreResult<()> {
        self.conn.execute("DELETE FROM sync_state", [])?;
        Ok(())
    }

    pub fn outbox_len(&self) -> StoreResult<u32> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM sync_outbox", [], |r| r.get(0))?)
    }

    fn set_version(&self, entity: Entity, id: &str, hlc: &Hlc) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO sync_versions (entity, id, hlc) VALUES (?1, ?2, ?3)
             ON CONFLICT(entity, id) DO UPDATE SET hlc = excluded.hlc",
            params![entity_name(entity)?, id, hlc.to_string()],
        )?;
        Ok(())
    }

    fn exists(&self, table: &str, id: &str) -> StoreResult<bool> {
        let sql = format!("SELECT 1 FROM {table} WHERE id = ?1");
        Ok(self
            .conn
            .query_row(&sql, [id], |_| Ok(()))
            .optional()?
            .is_some())
    }

    /// What a record needs before it can be written, nearest first: `(entity, table, id)`. The
    /// first must exist; if it doesn't and any of them is known to be deleted, the deletion wins.
    fn parents_of(op: &Op) -> Vec<(Entity, &'static str, String)> {
        let Some(data) = op.data.as_ref() else {
            return vec![];
        };
        let field = |k: &str| data.get(k).and_then(|v| v.as_str()).map(str::to_string);
        let account = || field("accountId").map(|id| (Entity::DefiAccount, "defi_accounts", id));
        match op.entity {
            Entity::Asset => field("walletId")
                .map(|id| (Entity::Wallet, "wallets", id))
                .into_iter()
                .collect(),
            Entity::Transaction => field("assetId")
                .map(|id| (Entity::Asset, "assets", id))
                .into_iter()
                .collect(),
            Entity::BorrowRound | Entity::DefiEvent | Entity::DefiHistory => {
                account().into_iter().collect()
            }
            // The event comes in its own record, or this device reads it: it may not be there yet.
            Entity::DefiClassification => {
                std::iter::once((Entity::DefiEvent, "defi_events", op.id.clone()))
                    .chain(account())
                    .collect()
            }
            _ => vec![],
        }
    }

    /// The Aave account an op touches, if any.
    fn account_of(&self, op: &Op) -> StoreResult<Option<String>> {
        let from_data = || {
            op.data
                .as_ref()
                .and_then(|d| d.get("accountId"))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        Ok(match (op.entity, &op.data) {
            (Entity::DefiAccount, Some(_)) => Some(op.id.clone()),
            (Entity::DefiClassification | Entity::BorrowRound | Entity::DefiEvent, Some(_)) => {
                from_data()
            }
            // An event this device already has changes nothing derived from it.
            (Entity::DefiHistory, Some(_)) if !self.exists("defi_events", &op.id)? => from_data(),
            (Entity::BorrowRound, None) => self
                .conn
                .query_row(
                    "SELECT account_id FROM borrow_rounds WHERE id = ?1",
                    [&op.id],
                    |r| r.get(0),
                )
                .optional()?,
            (Entity::DefiEvent, None) => self
                .conn
                .query_row(
                    "SELECT account_id FROM defi_events WHERE id = ?1",
                    [&op.id],
                    |r| r.get(0),
                )
                .optional()?,
            _ => None,
        })
    }

    /// Wallet entries derived from events: each device derives them, so they go with the events.
    fn delete_derived(&self, events_where: &str, id: &str) -> StoreResult<()> {
        self.conn.execute(
            &format!(
                "DELETE FROM transactions WHERE json_extract(data, '$.defiEventId') IN (SELECT id FROM defi_events WHERE {events_where} = ?1)"
            ),
            [id],
        )?;
        Ok(())
    }

    fn write(&self, op: &Op) -> StoreResult<()> {
        let id = op.id.as_str();
        match (&op.entity, &op.data) {
            (Entity::Wallet, Some(d)) => self.upsert_wallet(&from_value::<Wallet>(d)?),
            (Entity::Wallet, None) => self.delete_wallet(id),
            (Entity::Asset, Some(d)) => self.upsert_asset(&from_value::<Asset>(d)?),
            (Entity::Asset, None) => self.delete_asset(id),
            (Entity::Transaction, Some(d)) => {
                self.upsert_transaction(&from_value::<Transaction>(d)?)
            }
            (Entity::Transaction, None) => self.delete_transaction(id),
            (Entity::RebalanceState, d) => self.set_rebalance_state(id, d.as_ref()),
            (Entity::DefiAccount, Some(d)) => {
                let mut incoming = d.clone();
                // Keep what this device read; a new account starts reading from scratch.
                if let (Ok(local), Some(m)) = (self.defi_account(id), incoming.as_object_mut()) {
                    let local = serde_json::to_value(local)?;
                    for k in ACCOUNT_LOCAL_FIELDS {
                        if let Some(v) = local.get(*k) {
                            m.insert(k.to_string(), v.clone());
                        }
                    }
                }
                self.upsert_defi_account(&from_value::<DefiAccount>(&incoming)?)
            }
            (Entity::DefiAccount, None) => {
                self.delete_derived("account_id", id)?;
                self.delete_defi_account(id)
            }
            (Entity::BorrowRound, Some(d)) => {
                self.upsert_borrow_round(&from_value::<BorrowRound>(d)?)
            }
            (Entity::BorrowRound, None) => self.delete_borrow_round(id),
            (Entity::DefiEvent, Some(d)) => self.upsert_defi_event(&from_value::<DefiEvent>(d)?),
            (Entity::DefiEvent, None) => {
                self.delete_derived("id", id)?;
                self.conn
                    .execute("DELETE FROM defi_events WHERE id = ?1", [id])?;
                Ok(())
            }
            (Entity::DefiHistory, Some(d)) => match self.defi_event(id) {
                // What this device read stays; only a price it lacks is taken.
                Ok(mut local) => {
                    let incoming = DefiEvent::from_history(d)?;
                    if local.value_usd_at_date.is_none() && incoming.value_usd_at_date.is_some() {
                        local.value_usd_at_date = incoming.value_usd_at_date;
                        self.upsert_defi_event(&local)?;
                    }
                    Ok(())
                }
                Err(StoreError::NotFound(_)) => {
                    self.import_defi_event(&DefiEvent::from_history(d)?)
                }
                Err(e) => Err(e),
            },
            (Entity::DefiHistory, None) => Err(StoreError::Sync(
                "an event read from Aave can't be deleted".into(),
            )),
            // Filtered out on arrival: this app derives its own.
            (Entity::DefiEntry, _) => Ok(()),
            (Entity::DefiClassification, Some(d)) => {
                let mut event = serde_json::to_value(self.defi_event(id)?)?;
                if let (Some(m), Some(src)) = (event.as_object_mut(), d.as_object()) {
                    for k in CLASSIFICATION_FIELDS.iter().filter(|k| **k != "accountId") {
                        m.insert(k.to_string(), src.get(*k).cloned().unwrap_or_default());
                    }
                }
                self.upsert_defi_event(&from_value::<DefiEvent>(&event)?)
            }
            // A classification is only ever changed, never deleted.
            (Entity::DefiClassification, None) => {
                Err(StoreError::Sync("a classification can't be deleted".into()))
            }
            (Entity::ChartDrawing, Some(d)) => self.upsert_drawing(&from_value::<ChartDrawing>(d)?),
            (Entity::ChartDrawing, None) => self.delete_drawing(id),
            (Entity::Setting, Some(d)) => self.set_kv(id, d),
            (Entity::Setting, None) => {
                self.conn
                    .execute("DELETE FROM settings WHERE key = ?1", [id])?;
                Ok(())
            }
        }
    }

    /// Applies ops from other devices. Ops whose parent has not arrived wait in `sync_pending`
    /// and are retried within the call (the parent may come later in the same batch) and on
    /// every later call (a classification waits for this device to read its event).
    pub fn apply_remote(&mut self, ops: Vec<Op>) -> StoreResult<ApplyReport> {
        self.atomic(|s| {
            s.conn.execute("UPDATE sync_control SET applying = 1", [])?;
            let result = s.apply_inner(ops);
            s.conn.execute("UPDATE sync_control SET applying = 0", [])?;
            result
        })
    }

    fn apply_inner(&self, ops: Vec<Op>) -> StoreResult<ApplyReport> {
        let mut report = ApplyReport::default();
        let mut accounts = BTreeSet::new();
        let mut all = self.take_pending()?;
        for op in ops {
            if op.entity == Entity::DefiEntry {
                continue;
            }
            // Any other setting belongs to its device.
            if op.entity != Entity::Setting || op.id.starts_with(CHART_INDICATOR) {
                all.push(op);
            } else {
                report.skipped += 1;
            }
        }
        let mut queue = winners(all, self);
        loop {
            let mut waiting = vec![];
            let mut progress = false;
            for op in queue {
                let account = self.account_of(&op)?;
                match self.apply_one(&op)? {
                    Outcome::Applied => {
                        progress = true;
                        report.applied += 1;
                        accounts.extend(account);
                    }
                    Outcome::Dropped => report.dropped += 1,
                    Outcome::Skipped => report.skipped += 1,
                    Outcome::Parked => waiting.push(op),
                }
            }
            if !progress || waiting.is_empty() {
                for op in &waiting {
                    self.park(op)?;
                }
                report.parked = waiting.len() as u32;
                break;
            }
            queue = waiting;
        }
        // A deleted account has nothing left to derive.
        report.defi_accounts = accounts
            .into_iter()
            .filter(|a| self.defi_account(a).is_ok())
            .collect();
        Ok(report)
    }

    fn apply_one(&self, op: &Op) -> StoreResult<Outcome> {
        let parents = Self::parents_of(op);
        if let Some((_, table, id)) = parents.first() {
            if !self.exists(table, id)? {
                for (entity, table, id) in &parents {
                    if !self.exists(table, id)? && self.version(*entity, id).is_some() {
                        // A parent was deleted: the deletion wins over this child.
                        self.set_version(op.entity, &op.id, &op.hlc)?;
                        return Ok(Outcome::Dropped);
                    }
                }
                return Ok(Outcome::Parked);
            }
        }
        match self.write(op) {
            Ok(()) => {}
            // A record this version can't read (e.g. from a newer app): skip it rather than
            // stop every later change from applying.
            Err(StoreError::Json(_)) => {
                self.set_version(op.entity, &op.id, &op.hlc)?;
                return Ok(Outcome::Skipped);
            }
            Err(e) => return Err(e),
        }
        self.set_version(op.entity, &op.id, &op.hlc)?;
        Ok(Outcome::Applied)
    }

    /// Keeps ops of kinds this version doesn't know: the reading position moves past them, and
    /// after an update that knows them they apply like any other that was waiting.
    pub fn keep_unknown(&self, ops: &[UnknownOp]) -> StoreResult<()> {
        for op in ops {
            self.park_as(&op.entity, &op.id, &op.hlc, op.data.as_ref())?;
        }
        Ok(())
    }

    fn park(&self, op: &Op) -> StoreResult<()> {
        self.park_as(entity_name(op.entity)?, &op.id, &op.hlc, op.data.as_ref())
    }

    fn park_as(
        &self,
        entity: &str,
        id: &str,
        hlc: &Hlc,
        data: Option<&serde_json::Value>,
    ) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO sync_pending (entity, id, hlc, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(entity, id) DO UPDATE SET hlc = excluded.hlc, data = excluded.data
             WHERE excluded.hlc > sync_pending.hlc",
            params![
                entity,
                id,
                hlc.to_string(),
                data.map(serde_json::to_string).transpose()?
            ],
        )?;
        Ok(())
    }

    fn take_pending(&self) -> StoreResult<Vec<Op>> {
        let mut st = self
            .conn
            .prepare("SELECT entity, id, hlc, data FROM sync_pending")?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(st);
        // Kinds this version doesn't know stay there until an update does.
        let mut known = vec![];
        for row in rows {
            if parse_entity(&row.0).is_ok() {
                self.conn.execute(
                    "DELETE FROM sync_pending WHERE entity = ?1 AND id = ?2",
                    [&row.0, &row.1],
                )?;
                known.push(row);
            }
        }
        known
            .into_iter()
            .map(|(e, id, hlc, data)| {
                Ok(Op {
                    entity: parse_entity(&e)?,
                    id,
                    hlc: parse_hlc(&hlc)?,
                    data: data.map(|d| serde_json::from_str(&d)).transpose()?,
                })
            })
            .collect()
    }
}

fn from_value<T: DeserializeOwned>(v: &serde_json::Value) -> StoreResult<T> {
    Ok(serde_json::from_value(v.clone())?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use portfolio_core::model::{new_id, AssetKind, FundingSource, PriceSource, TxType};
    use rust_decimal_macros::dec;

    fn asset(wallet_id: &str) -> Asset {
        Asset {
            id: new_id(),
            wallet_id: wallet_id.into(),
            kind: AssetKind::Crypto,
            coin_id: Some("bitcoin".into()),
            symbol: "BTC".into(),
            name: "Bitcoin".into(),
            image: None,
            manual_price: None,
            manual_price_currency: None,
        }
    }

    fn tx(asset_id: &str, qty: rust_decimal::Decimal) -> Transaction {
        Transaction {
            id: new_id(),
            asset_id: asset_id.into(),
            tx_type: TxType::Buy,
            quantity: qty,
            unit_price: Some(dec!(500000)),
            price_source: PriceSource::User,
            price_currency: "BRL".into(),
            fee: dec!(0),
            fee_currency: None,
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: None,
            defi_event_id: None,
            date: chrono::Utc::now(),
            note: None,
        }
    }

    fn outbox(s: &Store) -> Vec<(String, String, bool)> {
        let mut st = s
            .conn
            .prepare("SELECT entity, id, data IS NULL FROM sync_outbox ORDER BY seq")
            .unwrap();
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    }

    #[test]
    fn records_only_while_enabled_including_cascaded_deletes() {
        let mut s = Store::in_memory().unwrap();
        let w = Wallet::new("Antes", "#000");
        s.upsert_wallet(&w).unwrap();
        assert!(outbox(&s).is_empty());

        s.enable_sync().unwrap();
        assert_eq!(outbox(&s), vec![("wallet".into(), w.id.clone(), false)]);

        let a = asset(&w.id);
        s.upsert_asset(&a).unwrap();
        let t = tx(&a.id, dec!(1));
        s.upsert_transaction(&t).unwrap();
        s.upsert_transaction(&t).unwrap(); // same data: no new entry
        let mut derived = tx(&a.id, dec!(2));
        derived.defi_event_id = Some("evento".into());
        s.upsert_transaction(&derived).unwrap();
        s.delete_wallet(&w.id).unwrap();

        let got = outbox(&s);
        assert_eq!(got.len(), 8, "{got:?}");
        let deletes: Vec<_> = got.iter().filter(|r| r.2).map(|r| r.0.as_str()).collect();
        assert_eq!(deletes.len(), 4);
        assert!(
            deletes.contains(&"wallet")
                && deletes.contains(&"asset")
                && deletes.contains(&"transaction")
        );
        assert!(got
            .iter()
            .filter(|r| r.1 == derived.id)
            .all(|r| r.0 == "defi_entry"));
    }

    #[test]
    fn take_outbox_stamps_in_order_collapses_and_versions() {
        let mut s = Store::in_memory().unwrap();
        s.enable_sync().unwrap();
        let mut w = Wallet::new("A", "#000");
        s.upsert_wallet(&w).unwrap();
        w.name = "B".into();
        s.upsert_wallet(&w).unwrap();
        let a = asset(&w.id);
        s.upsert_asset(&a).unwrap();

        let mut clock = Clock::new("mac", None).unwrap();
        let (ops, last) = s.take_outbox(&mut clock).unwrap();
        assert_eq!(ops.len(), 2);
        assert_eq!(ops[0].entity, Entity::Wallet);
        assert_eq!(ops[0].data.as_ref().unwrap()["name"], "B");
        assert!(ops[0].hlc < ops[1].hlc);
        assert_eq!(s.version(Entity::Asset, &a.id), Some(ops[1].hlc.clone()));
        s.ack_outbox(last).unwrap();
        assert_eq!(s.outbox_len().unwrap(), 0);
    }

    /// Sends everything pending from `from` to `to`.
    fn send(from: &mut Store, clock: &mut Clock, to: &mut Store) -> ApplyReport {
        let (ops, last) = from.take_outbox(clock).unwrap();
        from.ack_outbox(last).unwrap();
        to.apply_remote(ops).unwrap()
    }

    fn wallet_name(s: &Store, id: &str) -> Option<String> {
        s.wallets()
            .unwrap()
            .into_iter()
            .find(|w| w.id == id)
            .map(|w| w.name)
    }

    /// A and B in sync with one wallet; returns the wallet and both clocks.
    fn synced_pair(a: &mut Store, b: &mut Store) -> (Wallet, Clock, Clock) {
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let (mut ca, mut cb) = (
            Clock::new("a", None).unwrap(),
            Clock::new("b", None).unwrap(),
        );
        let w = Wallet::new("Cold", "#000");
        a.upsert_wallet(&w).unwrap();
        send(a, &mut ca, b);
        send(b, &mut cb, a);
        (w, ca, cb)
    }

    #[test]
    fn resending_keeps_real_versions_so_a_stale_copy_does_not_win() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let (mut w, mut ca, mut cb) = synced_pair(&mut a, &mut b);

        // A leaves; B renames the wallet afterwards. A never hears of it.
        a.disable_sync().unwrap();
        w.name = "Nova".into();
        b.upsert_wallet(&w).unwrap();
        send(&mut b, &mut cb, &mut Store::in_memory().unwrap());

        // Both send everything again (e.g. a new account), B first, A last.
        b.disable_sync().unwrap();
        b.enable_sync().unwrap();
        a.enable_sync().unwrap();
        let (ops_b, last_b) = b.take_outbox(&mut cb).unwrap();
        let (ops_a, last_a) = a.take_outbox(&mut ca).unwrap();
        b.ack_outbox(last_b).unwrap();
        a.ack_outbox(last_a).unwrap();
        b.apply_remote(ops_a).unwrap();
        a.apply_remote(ops_b).unwrap();

        // The later edit wins on both, not the copy that was sent last.
        assert_eq!(wallet_name(&a, &w.id).as_deref(), Some("Nova"));
        assert_eq!(wallet_name(&b, &w.id).as_deref(), Some("Nova"));
    }

    #[test]
    fn a_change_while_off_is_sent_as_new_when_sync_comes_back() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let (mut w, mut ca, _) = synced_pair(&mut a, &mut b);
        let before = a.version(Entity::Wallet, &w.id).unwrap();

        a.disable_sync().unwrap();
        w.name = "Offline".into();
        a.upsert_wallet(&w).unwrap();
        assert_eq!(a.version(Entity::Wallet, &w.id).unwrap().to_string(), STALE);

        a.enable_sync().unwrap();
        let (ops, _) = a.take_outbox(&mut ca).unwrap();
        let op = ops.iter().find(|o| o.id == w.id).unwrap();
        assert!(op.hlc > before);
        b.apply_remote(ops).unwrap();
        assert_eq!(wallet_name(&b, &w.id).as_deref(), Some("Offline"));
    }

    #[test]
    fn a_deletion_travels_on_resend() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let (w, mut ca, _) = synced_pair(&mut a, &mut b);

        // Deleted while synced, then sync turned off and on: the deletion is sent again.
        a.delete_wallet(&w.id).unwrap();
        let (ops, last) = a.take_outbox(&mut ca).unwrap();
        a.ack_outbox(last).unwrap();
        let deleted_at = ops[0].hlc.clone();
        a.disable_sync().unwrap();
        a.enable_sync().unwrap();
        let (ops, _) = a.take_outbox(&mut ca).unwrap();
        assert_eq!(ops.len(), 1);
        assert!(ops[0].data.is_none());
        assert_eq!(ops[0].hlc, deleted_at);
        b.apply_remote(ops).unwrap();
        assert_eq!(wallet_name(&b, &w.id), None);
    }

    #[test]
    fn a_deletion_while_off_travels_as_new() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let (w, mut ca, _) = synced_pair(&mut a, &mut b);
        let before = a.version(Entity::Wallet, &w.id).unwrap();

        a.disable_sync().unwrap();
        a.delete_wallet(&w.id).unwrap();
        a.enable_sync().unwrap();
        let (ops, _) = a.take_outbox(&mut ca).unwrap();
        let op = ops.iter().find(|o| o.id == w.id).unwrap();
        assert!(op.data.is_none() && op.hlc > before);
        b.apply_remote(ops).unwrap();
        assert_eq!(wallet_name(&b, &w.id), None);
    }

    #[test]
    fn two_stores_converge_and_applying_does_not_echo() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let (mut ca, mut cb) = (
            Clock::new("a", None).unwrap(),
            Clock::new("b", None).unwrap(),
        );

        let w = Wallet::new("Cold", "#000");
        a.upsert_wallet(&w).unwrap();
        let x = asset(&w.id);
        a.upsert_asset(&x).unwrap();
        let t = tx(&x.id, dec!(0.5));
        a.upsert_transaction(&t).unwrap();
        a.set_rebalance_state(&w.id, Some(&serde_json::json!({"snoozed": true})))
            .unwrap();

        let r = send(&mut a, &mut ca, &mut b);
        assert_eq!(r.applied, 4);
        assert_eq!(b.transactions().unwrap(), a.transactions().unwrap());
        assert_eq!(b.wallets().unwrap(), a.wallets().unwrap());
        assert_eq!(
            b.outbox_len().unwrap(),
            0,
            "remote changes must not be re-sent"
        );

        // B deletes the transaction; A receives the deletion.
        b.delete_transaction(&t.id).unwrap();
        send(&mut b, &mut cb, &mut a);
        assert!(a.transactions().unwrap().is_empty());
    }

    #[test]
    fn a_child_waits_for_its_parent_and_a_deleted_parent_wins() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let mut ca = Clock::new("a", None).unwrap();

        let w = Wallet::new("W", "#000");
        a.upsert_wallet(&w).unwrap();
        let x = asset(&w.id);
        a.upsert_asset(&x).unwrap();
        let (ops, last) = a.take_outbox(&mut ca).unwrap();
        a.ack_outbox(last).unwrap();

        // The asset arrives before its wallet: it waits.
        let (wallet_op, asset_op): (Vec<Op>, Vec<Op>) =
            ops.into_iter().partition(|o| o.entity == Entity::Wallet);
        assert_eq!(b.apply_remote(asset_op).unwrap().parked, 1);
        assert!(b.assets().unwrap().is_empty());
        assert_eq!(b.apply_remote(wallet_op).unwrap().applied, 2);
        assert_eq!(b.assets().unwrap(), vec![x.clone()]);

        // B deletes the wallet while A adds a transaction to it: the deletion wins on both.
        let mut cb = Clock::new("b", None).unwrap();
        b.delete_wallet(&w.id).unwrap();
        let t = tx(&x.id, dec!(1));
        a.upsert_transaction(&t).unwrap();
        let r = send(&mut a, &mut ca, &mut b);
        assert_eq!(r.dropped, 1);
        send(&mut b, &mut cb, &mut a);
        assert!(a.wallets().unwrap().is_empty() && a.transactions().unwrap().is_empty());
        assert!(b.transactions().unwrap().is_empty());
    }

    #[test]
    fn two_databases_sync_through_an_encrypted_folder() {
        use portfolio_sync::crypto::KdfParams;
        use portfolio_sync::transport::{folder::FolderTransport, Cursor};
        use portfolio_sync::{recovery, Session};

        let dir = tempfile::tempdir().unwrap();
        let words = recovery::generate().unwrap();
        let mut mac = Session::create(
            FolderTransport::new(dir.path()).unwrap(),
            "mac",
            &words,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let pc = Session::join(
            FolderTransport::new(dir.path()).unwrap(),
            "pc",
            &words.to_uppercase(),
        )
        .unwrap();

        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let w = Wallet::new("Ledger", "#F7931A");
        a.upsert_wallet(&w).unwrap(); // existed before sync was turned on
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let x = asset(&w.id);
        a.upsert_asset(&x).unwrap();
        a.upsert_transaction(&tx(&x.id, dec!(0.25))).unwrap();

        let mut clock = Clock::new("mac", None).unwrap();
        let (ops, last) = a.take_outbox(&mut clock).unwrap();
        mac.push(ops).unwrap();
        a.ack_outbox(last).unwrap();

        // Nothing readable in the folder.
        let raw = std::fs::read_to_string(dir.path().join("devices/mac.log")).unwrap();
        assert!(!raw.contains("Ledger") && !raw.contains("bitcoin"));

        let mut cursor = Cursor::new();
        let r = b.apply_remote(pc.pull(&mut cursor).unwrap().ops).unwrap();
        assert_eq!(r.applied, 3);
        assert_eq!(b.wallets().unwrap(), a.wallets().unwrap());
        assert_eq!(b.transactions().unwrap(), a.transactions().unwrap());
        assert!(pc.pull(&mut cursor).unwrap().ops.is_empty());
    }

    mod defi {
        use super::*;
        use chrono::Utc;
        use portfolio_core::defi::{
            BorrowKind, Classification, DefiEventType, ADJUSTMENT_TX_PREFIX,
        };

        pub fn account() -> DefiAccount {
            let mut a = DefiAccount {
                id: String::new(),
                protocol: "aave-v3".into(),
                address: "0xAbC0000000000000000000000000000000000001".into(),
                ens: None,
                label: "Aave Base".into(),
                chains: vec!["base".into()],
                display_units: vec![],
                last_synced_block: [("base".to_string(), 100u64)].into(),
                last_synced_at: Some(Utc::now()),
                history_start: None,
                target_leverage: None,
                reserve_usd: None,
            };
            a.id = a.deterministic_id();
            a
        }

        /// An event as this device reads it from Aave (not classified yet).
        pub fn read(acc: &DefiAccount, tx: &str) -> DefiEvent {
            let mut e = DefiEvent {
                id: String::new(),
                account_id: acc.id.clone(),
                chain: "base".into(),
                market: "0xpool".into(),
                tx_hash: tx.into(),
                log_index: 0,
                event_type: DefiEventType::Withdraw,
                asset: "cbBTC".into(),
                asset_address: None,
                amount: dec!(0.1),
                value_usd_at_date: None,
                debt_asset: None,
                debt_amount: None,
                is_debt: false,
                date: "2026-03-01T12:00:00Z".parse().unwrap(),
                classification: Classification::Ignored,
                reviewed: false,
                reason: None,
                note: None,
                borrow_round_id: None,
                destination_wallet_id: None,
                source_wallet_id: None,
                source_amount: None,
                ignored: false,
            };
            e.id = e.deterministic_id(&acc.address);
            e
        }

        pub fn adjustment(acc: &DefiAccount) -> DefiEvent {
            DefiEvent {
                id: new_id(),
                tx_hash: format!("{ADJUSTMENT_TX_PREFIX}{}", new_id()),
                event_type: DefiEventType::Adjustment,
                ..read(acc, "x")
            }
        }

        pub fn round(acc: &DefiAccount, events: Vec<String>) -> BorrowRound {
            BorrowRound {
                id: new_id(),
                account_id: acc.id.clone(),
                kind: BorrowKind::Leverage,
                reason: "recompra_colateral".into(),
                note: None,
                event_ids: events,
                linked_transaction_ids: vec![],
            }
        }
    }

    #[test]
    fn defi_records_and_the_history_reach_the_other_device() {
        use portfolio_core::defi::Classification;
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let acc = defi::account();
        a.upsert_defi_account(&acc).unwrap();
        let mut ev = defi::read(&acc, "0xaaa");
        a.merge_synced_events(std::slice::from_ref(&ev)).unwrap();
        ev.classification = Classification::Withdrawal;
        ev.reviewed = true;
        ev.note = Some("viagem".into());
        a.upsert_defi_event(&ev).unwrap();
        let untouched = defi::read(&acc, "0xbbb");
        a.merge_synced_events(std::slice::from_ref(&untouched))
            .unwrap();
        let adj = defi::adjustment(&acc);
        a.upsert_defi_event(&adj).unwrap();
        let r = defi::round(&acc, vec![ev.id.clone()]);
        a.upsert_borrow_round(&r).unwrap();

        // Turned on with everything already there; B starts empty.
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let mut ca = Clock::new("a", None).unwrap();
        let (ops, last) = a.take_outbox(&mut ca).unwrap();
        a.ack_outbox(last).unwrap();
        let kinds: Vec<Entity> = ops.iter().map(|o| o.entity).collect();
        assert_eq!(
            kinds,
            vec![
                Entity::DefiAccount,
                Entity::BorrowRound,
                Entity::DefiEvent,
                Entity::DefiClassification,
                Entity::DefiHistory,
                Entity::DefiHistory
            ]
        );
        assert!(
            ops[4].data.as_ref().unwrap().get("note").is_none(),
            "the history goes without the user's decisions"
        );
        let acc_op = &ops[0];
        assert!(acc_op
            .data
            .as_ref()
            .unwrap()
            .get("lastSyncedBlock")
            .is_none());

        // The classification comes before its event in the batch and waits for it.
        let rep = b.apply_remote(ops).unwrap();
        assert_eq!((rep.applied, rep.parked), (6, 0));
        assert_eq!(rep.defi_accounts, vec![acc.id.clone()]);
        let got = b.defi_account(&acc.id).unwrap();
        assert!(
            got.last_synced_block.is_empty(),
            "B reads the history from scratch"
        );
        assert_eq!(got.label, "Aave Base");
        assert_eq!(b.borrow_rounds(&acc.id).unwrap(), vec![r]);
        assert_eq!(b.defi_event(&adj.id).unwrap(), adj);

        assert_eq!(b.defi_event(&ev.id).unwrap(), ev);
        assert_eq!(
            b.defi_event(&untouched.id).unwrap().classification,
            Classification::Withdrawal,
            "not reviewed: the default of its type"
        );

        // B reads the same history later: nothing is new, nothing is sent.
        let again = [defi::read(&acc, "0xaaa"), defi::read(&acc, "0xbbb")];
        assert_eq!(b.merge_synced_events(&again).unwrap(), 0);
        assert_eq!(b.defi_event(&ev.id).unwrap(), ev);
        assert_eq!(b.outbox_len().unwrap(), 0);

        // The reading position stays on the device; a new event travels.
        let mut later = acc.clone();
        later.last_synced_block.insert("base".into(), 200);
        a.upsert_defi_account(&later).unwrap();
        assert_eq!(a.outbox_len().unwrap(), 0);
        a.merge_synced_events(&[defi::read(&acc, "0xccc")]).unwrap();
        assert_eq!(a.outbox_len().unwrap(), 1);
    }

    #[test]
    fn a_classification_still_waits_for_an_event_that_did_not_come() {
        use portfolio_core::defi::Classification;
        // From an app before the history travelled: only the classification arrives.
        let mut b = Store::in_memory().unwrap();
        b.enable_sync().unwrap();
        let acc = defi::account();
        b.upsert_defi_account(&acc).unwrap();
        let mut ev = defi::read(&acc, "0xaaa");
        ev.classification = Classification::Withdrawal;
        ev.reviewed = true;
        let mut clock = Clock::new("old", None).unwrap();
        let data = outgoing(
            Entity::DefiClassification,
            serde_json::to_value(&ev).unwrap(),
        );
        let op = Op::put(
            Entity::DefiClassification,
            ev.id.clone(),
            clock.tick(1),
            data,
        );
        assert_eq!(b.apply_remote(vec![op]).unwrap().parked, 1);
        b.merge_synced_events(&[defi::read(&acc, "0xaaa")]).unwrap();
        assert_eq!(b.apply_remote(vec![]).unwrap().applied, 1);
        assert_eq!(b.defi_event(&ev.id).unwrap(), ev);
    }

    #[test]
    fn the_history_never_overwrites_what_a_device_has_and_fills_a_missing_price() {
        use portfolio_core::defi::Classification;
        use rust_decimal_macros::dec;
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let acc = defi::account();
        let ev = defi::read(&acc, "0xaaa");
        for s in [&mut a, &mut b] {
            s.upsert_defi_account(&acc).unwrap();
            s.merge_synced_events(std::slice::from_ref(&ev)).unwrap();
            s.enable_sync().unwrap();
            let (_, last) = s.take_outbox(&mut Clock::new("x", None).unwrap()).unwrap();
            s.ack_outbox(last).unwrap();
        }
        // B classified it; A only found its price.
        let mut decided = ev.clone();
        decided.classification = Classification::Withdrawal;
        decided.reviewed = true;
        b.upsert_defi_event(&decided).unwrap();
        let mut priced = ev.clone();
        priced.value_usd_at_date = Some(dec!(6500));
        a.upsert_defi_event(&priced).unwrap();
        let (ops, _) = a.take_outbox(&mut Clock::new("a", None).unwrap()).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].entity, Entity::DefiHistory);
        b.apply_remote(ops).unwrap();
        decided.value_usd_at_date = Some(dec!(6500));
        assert_eq!(b.defi_event(&ev.id).unwrap(), decided);
    }

    #[test]
    fn derived_entries_are_sent_and_ignored_by_an_app_that_derives_its_own() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let w = Wallet::new("HOLD", "#000");
        a.upsert_wallet(&w).unwrap();
        let x = asset(&w.id);
        a.upsert_asset(&x).unwrap();
        let mut derived = tx(&x.id, dec!(0.1));
        derived.defi_event_id = Some("ev".into());
        a.upsert_transaction(&derived).unwrap();
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let mut ca = Clock::new("a", None).unwrap();
        let (ops, last) = a.take_outbox(&mut ca).unwrap();
        a.ack_outbox(last).unwrap();
        assert!(ops
            .iter()
            .any(|o| o.entity == Entity::DefiEntry && o.id == derived.id));
        let rep = b.apply_remote(ops).unwrap();
        assert_eq!((rep.applied, rep.parked, rep.skipped), (2, 0, 0));
        assert!(b.transaction(&derived.id).is_err());

        // The same value again sends nothing; a removal does.
        a.upsert_transaction(&derived).unwrap();
        assert_eq!(a.outbox_len().unwrap(), 0);
        a.delete_transaction(&derived.id).unwrap();
        let (ops, _) = a.take_outbox(&mut ca).unwrap();
        assert!(ops.len() == 1 && ops[0].is_delete() && ops[0].entity == Entity::DefiEntry);
    }

    #[test]
    fn an_event_that_changed_id_before_being_sent_goes_once() {
        let mut a = Store::in_memory().unwrap();
        a.enable_sync().unwrap();
        let acc = defi::account();
        a.upsert_defi_account(&acc).unwrap();
        let mut ev = defi::read(&acc, "0xaaa");
        let right = ev.id.clone();
        ev.id = "imported".into();
        a.import_defi_event(&ev).unwrap();
        a.rekey_defi_events().unwrap();
        let (ops, _) = a.take_outbox(&mut Clock::new("a", None).unwrap()).unwrap();
        let sent: Vec<&str> = ops
            .iter()
            .filter(|o| o.entity == Entity::DefiHistory)
            .map(|o| o.id.as_str())
            .collect();
        assert_eq!(sent, vec![right.as_str()]);
    }

    #[test]
    fn the_supply_fee_travels_with_the_classification() {
        use rust_decimal_macros::dec;
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let acc = defi::account();
        let ev = defi::read(&acc, "0xaaa");
        for s in [&mut a, &mut b] {
            s.upsert_defi_account(&acc).unwrap();
            s.merge_synced_events(std::slice::from_ref(&ev)).unwrap();
            s.enable_sync().unwrap();
            let (_, last) = s.take_outbox(&mut Clock::new("x", None).unwrap()).unwrap();
            s.ack_outbox(last).unwrap();
        }

        // Only what left the source wallet changes: that alone is sent and applied.
        let mut marked = ev.clone();
        marked.source_amount = Some(dec!(0.0045));
        a.upsert_defi_event(&marked).unwrap();
        let mut ca = Clock::new("a", None).unwrap();
        let rep = send(&mut a, &mut ca, &mut b);
        assert_eq!(rep.applied, 1);
        assert_eq!(
            b.defi_event(&ev.id).unwrap().source_amount,
            Some(dec!(0.0045))
        );
    }

    #[test]
    fn deleting_an_aave_account_reaches_the_other_device() {
        use portfolio_core::defi::Classification;
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        let (mut ca, mut cb) = (
            Clock::new("a", None).unwrap(),
            Clock::new("b", None).unwrap(),
        );
        let acc = defi::account();
        a.upsert_defi_account(&acc).unwrap();
        a.upsert_borrow_round(&defi::round(&acc, vec![])).unwrap();
        send(&mut a, &mut ca, &mut b);
        b.merge_synced_events(&[defi::read(&acc, "0xaaa")]).unwrap();
        // A wallet entry B derived from the event.
        let w = Wallet::new("HOLD", "#000");
        b.upsert_wallet(&w).unwrap();
        let x = asset(&w.id);
        b.upsert_asset(&x).unwrap();
        let mut derived = tx(&x.id, dec!(0.1));
        derived.defi_event_id = Some(defi::read(&acc, "0xaaa").id);
        b.upsert_transaction(&derived).unwrap();

        // A deletes the account while B classifies one of its events: the deletion wins.
        a.delete_defi_account(&acc.id).unwrap();
        let mut ev = b.defi_events(&acc.id).unwrap()[0].clone();
        ev.classification = Classification::Withdrawal;
        ev.reviewed = true;
        b.upsert_defi_event(&ev).unwrap();
        send(&mut a, &mut ca, &mut b);
        assert!(b.defi_account(&acc.id).is_err());
        assert!(b.borrow_rounds(&acc.id).unwrap().is_empty());
        assert!(
            b.transaction(&derived.id).is_err(),
            "derived entries go with the account"
        );
        let rep = send(&mut b, &mut cb, &mut a);
        assert_eq!(rep.dropped, 1);
        assert!(rep.defi_accounts.is_empty());
    }

    fn drawing(id: &str, price: f64) -> ChartDrawing {
        serde_json::from_value(serde_json::json!({
            "id": id, "coinId": "bitcoin", "tool": "fib_retracement", "color": "#3d8bfd", "text": null,
            "points": [{"t": "2026-12-01T00:00:00Z", "price": price}, {"t": "2026-12-05T00:00:00Z", "price": 1.5}],
        }))
        .unwrap()
    }

    #[test]
    fn drawings_and_indicators_reach_the_other_device() {
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let (mut ca, mut cb) = (
            Clock::new("a", None).unwrap(),
            Clock::new("b", None).unwrap(),
        );
        let on = |on: bool| serde_json::json!({"on": on, "params": [14, 70, 30]});
        // Made before sync was on; other settings stay on their device.
        a.upsert_drawing(&drawing("d1", 80000.123)).unwrap();
        a.save_chart_indicators(&[("RSI".to_string(), on(true))].into())
            .unwrap();
        a.set_kv("fx", &serde_json::json!({"BRL": 5})).unwrap();
        a.enable_sync().unwrap();
        b.enable_sync().unwrap();
        send(&mut a, &mut ca, &mut b);
        assert_eq!(
            b.drawings("bitcoin").unwrap(),
            vec![drawing("d1", 80000.123)]
        );
        assert_eq!(b.chart_indicators().unwrap()["RSI"], on(true));
        assert!(b.get_kv::<serde_json::Value>("fx").unwrap().is_none());
        assert_eq!(b.outbox_len().unwrap(), 0);

        // Each indicator is its own record: a change on each side keeps both.
        b.save_chart_indicators(&[("MACD".to_string(), on(true))].into())
            .unwrap();
        a.save_chart_indicators(&[("RSI".to_string(), on(false))].into())
            .unwrap();
        b.upsert_drawing(&drawing("d2", 1.0)).unwrap();
        a.delete_drawing("d1").unwrap();
        send(&mut a, &mut ca, &mut b);
        send(&mut b, &mut cb, &mut a);
        for s in [&a, &b] {
            assert_eq!(s.drawings("bitcoin").unwrap(), vec![drawing("d2", 1.0)]);
            let i = s.chart_indicators().unwrap();
            assert_eq!((&i["RSI"], &i["MACD"]), (&on(false), &on(true)));
        }
    }

    #[test]
    fn a_kind_from_a_newer_app_waits_for_the_update() {
        let mut s = Store::in_memory().unwrap();
        let mut clock = Clock::new("z", None).unwrap();
        let op = |entity: &str, clock: &mut Clock| UnknownOp {
            entity: entity.into(),
            id: "d1".into(),
            hlc: clock.tick(1),
            data: Some(serde_json::to_value(drawing("d1", 2.0)).unwrap()),
        };
        // As if drawings had been unknown when it arrived, and holograms still are.
        s.keep_unknown(&[op("chart_drawing", &mut clock), op("hologram", &mut clock)])
            .unwrap();
        assert_eq!(s.apply_remote(vec![]).unwrap().applied, 1);
        assert_eq!(s.drawings("bitcoin").unwrap().len(), 1);
        assert_eq!(s.pending_len().unwrap(), 1);
    }

    #[test]
    fn unknown_kinds_and_unreadable_records_are_skipped() {
        let mut s = Store::in_memory().unwrap();
        let mut clock = Clock::new("z", None).unwrap();
        let r = s
            .apply_remote(vec![
                Op::put(
                    Entity::Setting,
                    "theme",
                    clock.tick(1),
                    serde_json::json!("dark"),
                ),
                Op::put(
                    Entity::Wallet,
                    "w",
                    clock.tick(2),
                    serde_json::json!({"nome": "?"}),
                ),
            ])
            .unwrap();
        assert_eq!((r.skipped, r.applied), (2, 0));
        assert!(s.wallets().unwrap().is_empty());
    }
}
