//! A sync session on one device: holds the keys, seals what this device changed and opens what
//! the others wrote. Applying the ops (last-writer-wins) is up to the caller, through
//! [`crate::merge::winners`].

use crate::batch::{open_batch, seal_batch, Batch, BATCH_VERSION};
use crate::crypto::{KdfParams, Key, KeyFile, Keys};
use crate::recovery::parse;
use crate::transport::{valid_device_id, Cursor, Envelope, Transport};
use crate::{Op, SyncError, SyncResult, UnknownOp};

pub struct Session<T: Transport> {
    transport: T,
    master: Key,
    keys: Keys,
    device: String,
}

impl<T: Transport> Session<T> {
    /// First device: makes the master key and stores it wrapped by the recovery phrase.
    pub fn create(
        mut transport: T,
        device: &str,
        phrase: &str,
        kdf: KdfParams,
    ) -> SyncResult<Self> {
        check_device(device)?;
        if transport.key_file()?.is_some() {
            return Err(SyncError::Exists);
        }
        let master = Key::random()?;
        let keys = Keys::derive(&master);
        transport.authenticate(&keys.auth_token());
        transport.put_key_file(&KeyFile::wrap(&master, phrase, kdf)?)?;
        Ok(Session {
            transport,
            keys,
            master,
            device: device.into(),
        })
    }

    /// Another device: opens the existing key file with the recovery phrase, as the user typed it.
    pub fn join(mut transport: T, device: &str, phrase: &str) -> SyncResult<Self> {
        check_device(device)?;
        let phrase = &parse(phrase)?;
        let kf = transport.key_file()?.ok_or(SyncError::NotFound)?;
        let master = kf.unwrap_key(phrase)?;
        let keys = Keys::derive(&master);
        transport.authenticate(&keys.auth_token());
        Ok(Session {
            transport,
            keys,
            master,
            device: device.into(),
        })
    }

    /// A device that already joined: the master key it kept, no phrase.
    pub fn resume(mut transport: T, device: &str, master: Key) -> SyncResult<Self> {
        check_device(device)?;
        let keys = Keys::derive(&master);
        transport.authenticate(&keys.auth_token());
        Ok(Session {
            transport,
            keys,
            master,
            device: device.into(),
        })
    }

    /// The master key, for the device to keep (in the OS vault) and [`Session::resume`] later.
    pub fn master(&self) -> &Key {
        &self.master
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    pub fn keys(&self) -> &Keys {
        &self.keys
    }

    /// Sends this device's changes, in as many batches as their size asks for. Returns the last
    /// sequence number. Stopping halfway is safe: sending the same ops again changes nothing.
    pub fn push(&mut self, ops: Vec<Op>) -> SyncResult<Option<u64>> {
        if ops.is_empty() {
            return Ok(None);
        }
        let first = self.transport.next_seq(&self.device)?;
        let mut last = first;
        for (seq, ops) in (first..).zip(split(ops, MAX_BATCH_OPS_BYTES)?) {
            let batch = Batch {
                v: BATCH_VERSION,
                device: self.device.clone(),
                seq,
                ops,
                unknown: vec![],
            };
            let sealed = seal_batch(&self.keys, &self.transport.scope(), &batch)?;
            self.transport.append(&Envelope {
                device: self.device.clone(),
                seq,
                sealed,
            })?;
            last = seq;
        }
        Ok(Some(last))
    }

    /// Ops written by the other devices since `cursor`, which moves past what was read. A batch
    /// that fails to open is an error, never skipped: it means tampering or a wrong key.
    pub fn pull(&self, cursor: &mut Cursor) -> SyncResult<Pulled> {
        let scope = self.transport.scope();
        let mut pulled = Pulled::default();
        let reading = self.transport.read_since(cursor)?;
        pulled.generation = reading.generation;
        for env in reading.batches {
            if env.device != self.device {
                let b = open_batch(&self.keys, &scope, &env.device, env.seq, &env.sealed)?;
                pulled.ops.extend(b.ops);
                pulled.unknown.extend(b.unknown);
            }
            cursor.insert(env.device, env.seq + 1);
        }
        Ok(pulled)
    }
}

/// What the other devices wrote.
#[derive(Debug, Default)]
pub struct Pulled {
    pub ops: Vec<Op>,
    /// Kinds a newer app sends and this one doesn't know.
    pub unknown: Vec<UnknownOp>,
    /// See [`crate::transport::Reading::generation`].
    pub generation: u64,
}

/// Ops per batch, in bytes before encryption: well below the 1 MiB the service takes.
const MAX_BATCH_OPS_BYTES: usize = 512 * 1024;

/// Groups of ops, in order, of up to `max` bytes each; a larger op goes alone.
fn split(ops: Vec<Op>, max: usize) -> SyncResult<Vec<Vec<Op>>> {
    let mut out: Vec<Vec<Op>> = vec![];
    let mut size = 0;
    for op in ops {
        let n = serde_json::to_vec(&op)?.len() + 1;
        match out.last_mut() {
            Some(group) if size + n <= max => {
                group.push(op);
                size += n;
            }
            _ => {
                out.push(vec![op]);
                size = n;
            }
        }
    }
    Ok(out)
}

fn check_device(device: &str) -> SyncResult<()> {
    if valid_device_id(device) {
        Ok(())
    } else {
        Err(SyncError::Invalid(format!("device id {device:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merge::Replica;
    use crate::transport::folder::FolderTransport;
    use crate::{Clock, Entity};
    use serde_json::json;

    const PHRASE: &str = "URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMVJ";
    const WRONG: &str = "URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GNJW";

    struct Device {
        session: Session<FolderTransport>,
        clock: Clock,
        replica: Replica,
        cursor: Cursor,
        outbox: Vec<Op>,
    }

    impl Device {
        fn new(session: Session<FolderTransport>) -> Self {
            let clock = Clock::new(session.device(), None).unwrap();
            Device {
                session,
                clock,
                replica: Replica::default(),
                cursor: Cursor::new(),
                outbox: vec![],
            }
        }

        fn edit(&mut self, now: u64, entity: Entity, id: &str, data: Option<serde_json::Value>) {
            let hlc = self.clock.tick(now);
            let op = match data {
                Some(d) => Op::put(entity, id, hlc, d),
                None => Op::delete(entity, id, hlc),
            };
            self.replica.apply([op.clone()]);
            self.outbox.push(op);
        }

        fn sync(&mut self, now: u64) {
            self.session.push(std::mem::take(&mut self.outbox)).unwrap();
            let ops = self.session.pull(&mut self.cursor).unwrap().ops;
            for op in &ops {
                self.clock.observe(&op.hlc, now).unwrap();
            }
            self.replica.apply(ops);
        }
    }

    #[test]
    fn two_computers_sharing_a_folder_converge() {
        let dir = tempfile::tempdir().unwrap();
        let first = Session::create(
            FolderTransport::new(dir.path()).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let second =
            Session::join(FolderTransport::new(dir.path()).unwrap(), "pc", PHRASE).unwrap();
        let (mut mac, mut pc) = (Device::new(first), Device::new(second));

        mac.edit(1_000, Entity::Wallet, "w1", Some(json!({"name": "Cold"})));
        mac.edit(
            1_001,
            Entity::Transaction,
            "t1",
            Some(json!({"qty": "0.1"})),
        );
        mac.sync(1_002);
        pc.sync(1_003);
        assert_eq!(pc.replica.records, mac.replica.records);

        // Both edit the same wallet; the later edit wins on both. The PC deletes the transaction.
        mac.edit(
            2_000,
            Entity::Wallet,
            "w1",
            Some(json!({"name": "Cold (Mac)"})),
        );
        pc.edit(
            2_500,
            Entity::Wallet,
            "w1",
            Some(json!({"name": "Cold (PC)"})),
        );
        pc.edit(2_501, Entity::Transaction, "t1", None);
        mac.sync(3_000);
        pc.sync(3_001);
        mac.sync(3_002);
        assert_eq!(pc.replica.records, mac.replica.records);
        assert_eq!(
            mac.replica.records[&(Entity::Wallet, "w1".to_string())],
            json!({"name": "Cold (PC)"})
        );
        assert!(!mac
            .replica
            .records
            .contains_key(&(Entity::Transaction, "t1".to_string())));
    }

    #[test]
    fn many_changes_go_in_batches_the_service_takes() {
        let dir = tempfile::tempdir().unwrap();
        let kdf = KdfParams::insecure_for_tests();
        let t = || FolderTransport::new(dir.path()).unwrap();
        let mut mac = Session::create(t(), "mac", PHRASE, kdf).unwrap();
        let mut clock = Clock::new("mac", None).unwrap();
        let big = "x".repeat(200 * 1024);
        let ops: Vec<Op> = (0..7)
            .map(|i| {
                Op::put(
                    Entity::ChartDrawing,
                    i.to_string(),
                    clock.tick(1),
                    json!(big),
                )
            })
            .collect();
        assert_eq!(mac.push(ops.clone()).unwrap(), Some(3));
        let pc = Session::join(t(), "pc", PHRASE).unwrap();
        for env in pc.transport.read_since(&Cursor::new()).unwrap().batches {
            assert!(env.sealed.len() < 1024 * 1024);
        }
        assert_eq!(pc.pull(&mut Cursor::new()).unwrap().ops, ops);
        assert_eq!(split(ops, 10).unwrap().len(), 7);
    }

    #[test]
    fn a_kind_from_a_newer_app_does_not_stop_the_others() {
        let (keys, seq) = (Keys::derive(&Key::random().unwrap()), 0);
        let mut clock = Clock::new("mac", None).unwrap();
        let known = Op::put(Entity::Wallet, "w", clock.tick(1), json!({}));
        let mut newer = serde_json::to_value(&known).unwrap();
        newer["entity"] = json!("hologram");
        let plain = json!({"v": 1, "device": "mac", "seq": seq, "ops": [newer, known]});
        let aad = format!("urutau-sync/batch/v1|s|mac|{seq}");
        let sealed =
            crate::crypto::seal(&keys.data, plain.to_string().as_bytes(), aad.as_bytes()).unwrap();
        let b = open_batch(&keys, "s", "mac", seq, &sealed).unwrap();
        assert_eq!(b.ops, vec![known]);
        assert_eq!(b.unknown[0].entity, "hologram");
    }

    #[test]
    fn wrong_phrase_cannot_join_and_setup_happens_once() {
        let dir = tempfile::tempdir().unwrap();
        Session::create(
            FolderTransport::new(dir.path()).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        assert!(matches!(
            Session::join(FolderTransport::new(dir.path()).unwrap(), "pc", WRONG),
            Err(SyncError::WrongPassphrase)
        ));
        assert!(Session::create(
            FolderTransport::new(dir.path()).unwrap(),
            "pc",
            PHRASE,
            KdfParams::insecure_for_tests()
        )
        .is_err());
        assert!(Session::join(
            FolderTransport::new(dir.path().join("vazia")).unwrap(),
            "pc",
            PHRASE
        )
        .is_err());
    }

    #[test]
    fn a_device_resumes_with_the_kept_key_and_clock() {
        let dir = tempfile::tempdir().unwrap();
        let mac = Session::create(
            FolderTransport::new(dir.path()).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let kept = Key::from_bytes(*mac.master().bytes());
        let mut clock = Clock::new("mac", None).unwrap();
        let first = clock.tick(10);
        drop(mac);

        let mut mac =
            Session::resume(FolderTransport::new(dir.path()).unwrap(), "mac", kept).unwrap();
        let mut clock = Clock::new("mac", clock.last().as_ref()).unwrap();
        let second = clock.tick(5); // the wall clock went back
        assert!(second > first);
        mac.push(vec![Op::put(Entity::Wallet, "w", second, json!(1))])
            .unwrap();
        let pc = Session::join(FolderTransport::new(dir.path()).unwrap(), "pc", PHRASE).unwrap();
        assert_eq!(pc.pull(&mut Cursor::new()).unwrap().ops.len(), 1);
    }

    #[test]
    fn a_tampered_batch_stops_the_pull() {
        let dir = tempfile::tempdir().unwrap();
        let mut mac = Session::create(
            FolderTransport::new(dir.path()).unwrap(),
            "mac",
            PHRASE,
            KdfParams::insecure_for_tests(),
        )
        .unwrap();
        let pc = Session::join(FolderTransport::new(dir.path()).unwrap(), "pc", PHRASE).unwrap();
        let hlc = Clock::new("mac", None).unwrap().tick(1);
        mac.push(vec![Op::put(Entity::Wallet, "w", hlc, json!(1))])
            .unwrap();
        // Someone swaps the batch for one sealed with another key.
        let other = Keys::derive(&Key::random().unwrap());
        let fake = crate::batch::seal_batch(
            &other,
            "folder",
            &Batch {
                v: BATCH_VERSION,
                device: "mac".into(),
                seq: 0,
                ops: vec![],
                unknown: vec![],
            },
        )
        .unwrap();
        use base64::Engine;
        std::fs::write(
            dir.path().join("devices/mac.log"),
            format!(
                "0 {}\n",
                base64::engine::general_purpose::STANDARD.encode(fake)
            ),
        )
        .unwrap();
        let mut cursor = Cursor::new();
        assert!(matches!(pc.pull(&mut cursor), Err(SyncError::Decrypt)));
        assert!(cursor.is_empty());
    }
}
