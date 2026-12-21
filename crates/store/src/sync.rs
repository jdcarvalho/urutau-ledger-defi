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
//! Synced now: wallets, assets, transactions and rebalance state. Transactions derived from an
//! Aave event (`defiEventId`) stay out: each device derives them itself. The DeFi records wait
//! for Aave event ids that are the same on every device.

use portfolio_core::model::{Asset, Transaction, Wallet};
use portfolio_sync::merge::{winners, VersionIndex};
use portfolio_sync::{Clock, Entity, Hlc, Op};
use rusqlite::{params, OptionalExtension};
use serde::{de::DeserializeOwned, Serialize};

use crate::{Store, StoreError, StoreResult};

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

/// Seeds the outbox with every synced row that exists when sync is turned on.
const SEED: &str = r#"
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'wallet', id, ?1, data FROM wallets ORDER BY ord, rowid;
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'asset', id, ?1, data FROM assets ORDER BY rowid;
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'transaction', id, ?1, data FROM transactions
    WHERE json_extract(data, '$.defiEventId') IS NULL ORDER BY date, rowid;
INSERT INTO sync_outbox (entity, id, ms, data) SELECT 'rebalance_state', wallet_id, ?1, data FROM rebalance_state;
"#;

/// What [`Store::apply_remote`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    /// Written or deleted.
    pub applied: u32,
    /// Waiting for a parent that has not arrived yet (retried on the next apply).
    pub parked: u32,
    /// Children of a record that was deleted meanwhile: the deletion wins.
    pub dropped: u32,
    /// Kinds this version of the app does not sync yet.
    pub skipped: u32,
}

fn entity_name(e: Entity) -> StoreResult<&'static str> {
    Ok(match e {
        Entity::Wallet => "wallet",
        Entity::Asset => "asset",
        Entity::Transaction => "transaction",
        Entity::RebalanceState => "rebalance_state",
        other => return Err(StoreError::Sync(format!("{other:?} is not synced yet"))),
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
            let ms = now_ms() as i64;
            for sql in SEED.split(';').map(str::trim).filter(|q| !q.is_empty()) {
                s.conn.execute(sql, [ms])?;
            }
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
                .prepare("SELECT seq, entity, id, ms, data FROM sync_outbox ORDER BY seq")?;
            let rows = st
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            drop(st);
            let mut last_seq = 0;
            let mut latest: std::collections::HashMap<(Entity, String), Op> = Default::default();
            for (seq, entity, id, ms, data) in rows {
                last_seq = seq;
                let entity = parse_entity(&entity)?;
                let hlc = clock.tick(ms.max(0) as u64);
                let data = data.map(|d| serde_json::from_str(&d)).transpose()?;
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
            let mut ops: Vec<Op> = latest.into_values().collect();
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

    /// The parent a record needs before it can be written: `(entity, table, id)`.
    fn parent_of(op: &Op) -> Option<(Entity, &'static str, String)> {
        let data = op.data.as_ref()?;
        let field = |k: &str| data.get(k).and_then(|v| v.as_str()).map(str::to_string);
        match op.entity {
            Entity::Asset => field("walletId").map(|id| (Entity::Wallet, "wallets", id)),
            Entity::Transaction => field("assetId").map(|id| (Entity::Asset, "assets", id)),
            _ => None,
        }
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
            (other, _) => Err(StoreError::Sync(format!("{other:?} is not synced yet"))),
        }
    }

    /// Applies ops from other devices. Ops whose parent has not arrived wait in `sync_pending`
    /// and are retried on every call.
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
        let mut all = self.take_pending()?;
        for op in ops {
            if entity_name(op.entity).is_ok() {
                all.push(op);
            } else {
                report.skipped += 1;
            }
        }
        for op in winners(all, self) {
            if let Some((parent, table, parent_id)) = Self::parent_of(&op) {
                if !self.exists(table, &parent_id)? {
                    if self.version(parent, &parent_id).is_some() {
                        // The parent was deleted: the deletion wins over this child.
                        self.set_version(op.entity, &op.id, &op.hlc)?;
                        report.dropped += 1;
                    } else {
                        self.park(&op)?;
                        report.parked += 1;
                    }
                    continue;
                }
            }
            self.write(&op)?;
            self.set_version(op.entity, &op.id, &op.hlc)?;
            report.applied += 1;
        }
        Ok(report)
    }

    fn park(&self, op: &Op) -> StoreResult<()> {
        self.conn.execute(
            "INSERT INTO sync_pending (entity, id, hlc, data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(entity, id) DO UPDATE SET hlc = excluded.hlc, data = excluded.data
             WHERE excluded.hlc > sync_pending.hlc",
            params![
                entity_name(op.entity)?,
                op.id,
                op.hlc.to_string(),
                op.data.as_ref().map(serde_json::to_string).transpose()?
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
        self.conn.execute("DELETE FROM sync_pending", [])?;
        rows.into_iter()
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
        assert_eq!(got.len(), 6, "{got:?}");
        let deletes: Vec<_> = got.iter().filter(|r| r.2).map(|r| r.0.as_str()).collect();
        assert_eq!(deletes.len(), 3);
        assert!(
            deletes.contains(&"wallet")
                && deletes.contains(&"asset")
                && deletes.contains(&"transaction")
        );
        assert!(!got.iter().any(|r| r.1 == derived.id));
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
        use portfolio_sync::{phrase, Session};

        let dir = tempfile::tempdir().unwrap();
        let words = phrase::generate().unwrap();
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
        let r = b.apply_remote(pc.pull(&mut cursor).unwrap()).unwrap();
        assert_eq!(r.applied, 3);
        assert_eq!(b.wallets().unwrap(), a.wallets().unwrap());
        assert_eq!(b.transactions().unwrap(), a.transactions().unwrap());
        assert!(pc.pull(&mut cursor).unwrap().is_empty());
    }

    #[test]
    fn unknown_kinds_are_skipped() {
        let mut s = Store::in_memory().unwrap();
        let hlc = Clock::new("z", None).unwrap().tick(1);
        let r = s
            .apply_remote(vec![Op::put(
                Entity::DefiAccount,
                "d",
                hlc,
                serde_json::json!({}),
            )])
            .unwrap();
        assert_eq!(r.skipped, 1);
    }
}
