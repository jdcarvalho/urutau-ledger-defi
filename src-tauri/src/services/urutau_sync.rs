//! Urutau Sync through a folder the user picks (iCloud Drive, Dropbox, Syncthing…). Every
//! device writes its own encrypted log there and reads the others'.
//!
//! What stays on this device: its id, clock, read position and folder (in the database, outside
//! what syncs) and the master key (in the OS vault, never in the database or the folder). The
//! recovery phrase is never stored: it opens the key file in the folder when a device joins.

use chrono::Utc;
use portfolio_core::api::{UrutauSyncRun, UrutauSyncStatus};
use portfolio_store::Store;
use portfolio_sync::crypto::{KdfParams, Key, KEY_LEN};
use portfolio_sync::transport::{folder::FolderTransport, Cursor, Transport};
use portfolio_sync::{phrase, Clock, Hlc, Session, SyncError};

use crate::secrets;
use crate::state::{CmdError, CmdResult};

const FOLDER: &str = "folder";
const DEVICE: &str = "device";
const CLOCK: &str = "clock";
const CURSOR: &str = "cursor";
const LAST_SYNC_AT: &str = "lastSyncAt";
const LAST_ERROR: &str = "lastError";

impl From<SyncError> for CmdError {
    fn from(e: SyncError) -> Self {
        let code = match &e {
            SyncError::WrongPassphrase => "sync.wrong_phrase",
            SyncError::PhraseLength(_) => "sync.phrase_length",
            SyncError::PhraseWord(_) => "sync.phrase_word",
            SyncError::Decrypt => "sync.decrypt",
            SyncError::Version(_) => "sync.version",
            SyncError::Io(_) => "sync.folder",
            SyncError::Clock(_) => "sync.clock",
            _ => "sync.error",
        };
        let mut err = CmdError::new(code, e.to_string());
        if let SyncError::PhraseWord(n) = e {
            err.field = Some(n.to_string());
        }
        err
    }
}

/// Vault entry of this device's master key. Per device id, so another database on the same
/// computer (moved or switched) never picks up a key that isn't its own.
fn vault_entry(device: &str) -> String {
    format!("urutau-sync:{device}")
}

fn keep_key(device: &str, key: &Key) -> CmdResult<()> {
    let hex: String = key.bytes().iter().map(|b| format!("{b:02x}")).collect();
    secrets::set(&vault_entry(device), Some(&hex)).map_err(|e| CmdError::new("sync.vault", e))
}

fn kept_key(device: &str) -> CmdResult<Key> {
    let hex = secrets::get(&vault_entry(device))
        .ok_or_else(|| CmdError::new("sync.no_key", "the sync key is not on this device"))?;
    let mut bytes = [0u8; KEY_LEN];
    if hex.len() != KEY_LEN * 2 {
        return Err(CmdError::new("sync.no_key", "malformed sync key"));
    }
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)
            .map_err(|_| CmdError::new("sync.no_key", "malformed sync key"))?;
    }
    Ok(Key::from_bytes(bytes))
}

/// A device id with nothing personal in it (no computer or user name).
fn new_device_id() -> String {
    format!("d-{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

pub fn status(store: &Store) -> CmdResult<UrutauSyncStatus> {
    Ok(UrutauSyncStatus {
        enabled: store.sync_enabled()?,
        folder: store.sync_state(FOLDER)?,
        device: store.sync_state(DEVICE)?,
        last_sync_at: store.sync_state(LAST_SYNC_AT)?,
        last_error: store.sync_state::<Option<String>>(LAST_ERROR)?.flatten(),
        pending: store.outbox_len()?,
        waiting: store.pending_len()?,
    })
}

/// Twelve words for a new sync, shown to the user; nothing is stored until [`setup`].
pub fn new_phrase() -> CmdResult<String> {
    Ok(phrase::generate()?)
}

/// Turns sync on with `folder`: `create` starts it there (the first device), otherwise this
/// device joins the sync already in the folder. What this database has is sent once.
pub fn setup(store: &mut Store, folder: &str, words: &str, create: bool) -> CmdResult<()> {
    setup_with(store, folder, words, create, KdfParams::default())
}

pub(crate) fn setup_with(
    store: &mut Store,
    folder: &str,
    words: &str,
    create: bool,
    kdf: KdfParams,
) -> CmdResult<()> {
    if store.sync_enabled()? {
        return Err(CmdError::new("sync.already_on", "sync is already on"));
    }
    let folder = folder.trim();
    if folder.is_empty() || !std::path::Path::new(folder).is_dir() {
        let mut e = CmdError::new("sync.folder", "folder not found");
        e.field = Some("folder".into());
        return Err(e);
    }
    let transport = FolderTransport::new(folder)?;
    let set_up = transport.key_file()?.is_some();
    if create && set_up {
        return Err(CmdError::new(
            "sync.already_set_up",
            "this folder already has a sync: join it",
        ));
    }
    if !create && !set_up {
        return Err(CmdError::new(
            "sync.not_set_up",
            "this folder has no sync yet",
        ));
    }
    let device = new_device_id();
    let session = if create {
        Session::create(transport, &device, &phrase::parse(words)?, kdf)?
    } else {
        Session::join(transport, &device, words)?
    };
    keep_key(&device, session.master())?;
    store.clear_sync_state()?;
    store.set_sync_state(FOLDER, &folder)?;
    store.set_sync_state(DEVICE, &device)?;
    store.enable_sync()?;
    Ok(())
}

/// Turns sync off on this device: stops recording, forgets the key and the folder. The folder
/// and the other devices are left as they are.
pub fn disable(store: &mut Store) -> CmdResult<()> {
    if let Some(device) = store.sync_state::<String>(DEVICE)? {
        let _ = secrets::set(&vault_entry(&device), None);
    }
    store.disable_sync()?;
    store.clear_sync_state()?;
    Ok(())
}

/// Sends what changed here and applies what the other devices sent. Returns, with the counts,
/// the Aave accounts whose records changed (their history and wallet entries need a refresh).
pub fn run(store: &mut Store) -> CmdResult<(UrutauSyncRun, Vec<String>)> {
    let result = run_inner(store);
    match &result {
        Ok(_) => {
            store.set_sync_state(LAST_SYNC_AT, &Utc::now())?;
            store.set_sync_state(LAST_ERROR, &Option::<String>::None)?;
        }
        Err(e) => store.set_sync_state(LAST_ERROR, &Some(e.code.clone()))?,
    }
    result
}

fn run_inner(store: &mut Store) -> CmdResult<(UrutauSyncRun, Vec<String>)> {
    let not_on = || CmdError::new("sync.off", "sync is off");
    if !store.sync_enabled()? {
        return Err(not_on());
    }
    let folder: String = store.sync_state(FOLDER)?.ok_or_else(not_on)?;
    let device: String = store.sync_state(DEVICE)?.ok_or_else(not_on)?;
    if !std::path::Path::new(&folder).is_dir() {
        return Err(CmdError::new("sync.folder", "folder not found"));
    }
    let mut session = Session::resume(FolderTransport::new(&folder)?, &device, kept_key(&device)?)?;
    let last: Option<Hlc> = store.sync_state(CLOCK)?;
    let mut clock = Clock::new(device.as_str(), last.as_ref())?;

    // Send first: local changes are stamped before what arrives moves the clock forward.
    let (ops, last_seq) = store.take_outbox(&mut clock)?;
    let sent = ops.len() as u32;
    session.push(ops)?;
    store.ack_outbox(last_seq)?;
    store.set_sync_state(CLOCK, &clock.last())?;

    let mut cursor: Cursor = store.sync_state(CURSOR)?.unwrap_or_default();
    let incoming = session.pull(&mut cursor)?;
    let now = Utc::now().timestamp_millis().max(0) as u64;
    for op in &incoming {
        // A device with its clock far ahead doesn't drag this one along; its ops still apply.
        let _ = clock.observe(&op.hlc, now);
    }
    let report = store.apply_remote(incoming)?;
    store.set_sync_state(CURSOR, &cursor)?;
    store.set_sync_state(CLOCK, &clock.last())?;
    Ok((
        UrutauSyncRun {
            sent,
            applied: report.applied,
            skipped: report.skipped,
            waiting: report.parked,
        },
        report.defi_accounts,
    ))
}

/// After the app read Aave history: classifications that waited for those events apply now.
pub fn apply_waiting(store: &mut Store) -> CmdResult<Vec<String>> {
    if !store.sync_enabled()? || store.pending_len()? == 0 {
        return Ok(vec![]);
    }
    Ok(store.apply_remote(vec![])?.defi_accounts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use portfolio_core::model::Wallet;

    fn setup(store: &mut Store, dir: &std::path::Path, words: &str, create: bool) -> CmdResult<()> {
        setup_with(
            store,
            dir.to_str().unwrap(),
            words,
            create,
            KdfParams::insecure_for_tests(),
        )
    }

    /// Needs the OS vault (Keychain); run with `cargo test -- --ignored` on a desktop.
    #[test]
    #[ignore]
    fn two_databases_sync_through_the_service() {
        let dir = tempfile::tempdir().unwrap();
        let words = new_phrase().unwrap();
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.upsert_wallet(&Wallet::new("Cold", "#000")).unwrap();
        setup(&mut a, dir.path(), &words, true).unwrap();
        assert_eq!(
            setup(&mut b, dir.path(), &words, true).unwrap_err().code,
            "sync.already_set_up"
        );
        assert_eq!(
            setup(&mut b, dir.path(), "abacate", false)
                .unwrap_err()
                .code,
            "sync.phrase_length"
        );
        setup(&mut b, dir.path(), &words.to_uppercase(), false).unwrap();

        assert_eq!(run(&mut a).unwrap().0.sent, 1);
        assert_eq!(run(&mut b).unwrap().0.applied, 1);
        assert_eq!(b.wallets().unwrap(), a.wallets().unwrap());
        let st = status(&b).unwrap();
        assert!(st.enabled && st.last_error.is_none() && st.last_sync_at.is_some());

        disable(&mut a).unwrap();
        disable(&mut b).unwrap();
        assert_eq!(run(&mut a).unwrap_err().code, "sync.off");
    }

    #[test]
    fn setup_checks_the_folder_and_the_phrase_before_anything() {
        let mut s = Store::in_memory().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nada");
        assert_eq!(
            setup(&mut s, &missing, "x", true).unwrap_err().code,
            "sync.folder"
        );
        assert_eq!(
            setup(&mut s, dir.path(), "x", false).unwrap_err().code,
            "sync.not_set_up"
        );
        assert_eq!(
            setup(&mut s, dir.path(), "abacate abaixo", true)
                .unwrap_err()
                .code,
            "sync.phrase_length"
        );
        assert!(!s.sync_enabled().unwrap());
        assert_eq!(new_phrase().unwrap().split(' ').count(), 12);
    }
}
