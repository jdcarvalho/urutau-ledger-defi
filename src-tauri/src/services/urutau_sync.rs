//! Urutau Sync: end-to-end encrypted sync through the Urutau Sync service, by annual subscription.
//!
//! - **Account:** an anonymous 16-digit number plus the recovery key (`URUTAU-` + 28 letters and digits). The key wraps
//!   the master key (key file kept by the service); the service only gets the hash of an auth key
//!   derived from the master key, never the key that encrypts the data.
//! - **On this device:** account number, device id, clock and read position in the database
//!   (outside what syncs); the master key in the OS vault. The recovery key is never stored.
//! - **A sync** runs in three steps so the database isn't locked while the network answers:
//!   [`prepare`] (database) → [`exchange`] (network, blocking) → [`finish`] (database).

use chrono::Utc;
use portfolio_core::api::{
    UrutauSyncLink, UrutauSyncPhone, UrutauSyncPhones, UrutauSyncRun, UrutauSyncStatus,
};
use portfolio_store::Store;
use portfolio_sync::crypto::{KdfParams, Key, Keys, KEY_LEN};
use portfolio_sync::link::{self, NewReader};
use portfolio_sync::transport::http::{new_account_number, valid_account_number, HttpTransport};
use portfolio_sync::transport::{Cursor, Transport};
use portfolio_sync::{recovery, Clock, Hlc, Op, Pulled, Session, SyncError, UnknownOp};

use crate::state::{CmdError, CmdResult};

/// The Urutau Sync service and its payment page. `URUTAU_SYNC_API` overrides the service for
/// development (e.g. `wrangler dev` on http://localhost:8787).
pub const API_BASE: &str = "https://api.urutau.xyz";
pub const PAY_BASE: &str = "https://pay.urutau.xyz";
/// The web app that only reads. Fixed here, never taken from the service: whoever gets the code in
/// this address can read the account.
pub const APP_BASE: &str = "https://app.urutau.xyz";

pub fn api_base() -> String {
    std::env::var("URUTAU_SYNC_API").unwrap_or_else(|_| API_BASE.to_string())
}

const ACCOUNT: &str = "account";
const DEVICE: &str = "device";
const CLOCK: &str = "clock";
const CURSOR: &str = "cursor";
const GENERATION: &str = "generation";
const LAST_SYNC_AT: &str = "lastSyncAt";
const LAST_ERROR: &str = "lastError";

impl From<SyncError> for CmdError {
    fn from(e: SyncError) -> Self {
        let code = match &e {
            SyncError::WrongPassphrase => "sync.wrong_key",
            SyncError::RecoveryKeyLength(_) => "sync.key_length",
            SyncError::RecoveryKeyChar(_) => "sync.key_char",
            SyncError::RecoveryKeyTypo => "sync.key_typo",
            SyncError::RecoveryKeyKind => "sync.key_kind",
            SyncError::Decrypt => "sync.decrypt",
            SyncError::Version(_) => "sync.version",
            SyncError::Clock(_) => "sync.clock",
            SyncError::Exists => "sync.account_exists",
            SyncError::NotFound => "sync.no_account",
            SyncError::Unauthorized => "sync.unauthorized",
            SyncError::Inactive => "sync.inactive",
            SyncError::Network(_) => "sync.network",
            SyncError::Server(..) => "sync.server",
            _ => "sync.error",
        };
        let mut err = CmdError::new(code, e.to_string());
        if let SyncError::RecoveryKeyChar(n) = e {
            err.field = Some(n.to_string());
        }
        err
    }
}

// --- Master key in the OS vault ---------------------------------------------------------------

/// Vault entry of this device's master key. Per device id, so another database on the same
/// computer (moved or switched) never picks up a key that isn't its own.
fn vault_entry(device: &str) -> String {
    format!("urutau-sync:{device}")
}

#[cfg(not(test))]
mod vault {
    pub fn set(name: &str, value: Option<&str>) -> Result<(), String> {
        crate::secrets::set(name, value)
    }
    pub fn get(name: &str) -> Option<String> {
        crate::secrets::get(name)
    }
}

/// Tests keep keys in memory: no OS vault in CI.
#[cfg(test)]
mod vault {
    use std::cell::RefCell;
    use std::collections::HashMap;
    thread_local!(static KEYS: RefCell<HashMap<String, String>> = RefCell::default());
    pub fn set(name: &str, value: Option<&str>) -> Result<(), String> {
        KEYS.with(|k| match value {
            Some(v) => k.borrow_mut().insert(name.into(), v.into()),
            None => k.borrow_mut().remove(name),
        });
        Ok(())
    }
    pub fn get(name: &str) -> Option<String> {
        KEYS.with(|k| k.borrow().get(name).cloned())
    }
}

fn keep_key(device: &str, key: &Key) -> CmdResult<()> {
    let hex: String = key.bytes().iter().map(|b| format!("{b:02x}")).collect();
    vault::set(&vault_entry(device), Some(&hex)).map_err(|e| CmdError::new("sync.vault", e))
}

fn kept_key(device: &str) -> CmdResult<Key> {
    let no_key = || CmdError::new("sync.no_key", "the sync key is not on this device");
    let hex = vault::get(&vault_entry(device)).ok_or_else(no_key)?;
    if hex.len() != KEY_LEN * 2 {
        return Err(no_key());
    }
    let mut bytes = [0u8; KEY_LEN];
    for (i, b) in bytes.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| no_key())?;
    }
    Ok(Key::from_bytes(bytes))
}

/// A device id with nothing personal in it (no computer or user name).
fn new_device_id() -> String {
    format!("d-{}", &uuid::Uuid::new_v4().simple().to_string()[..12])
}

// --- Status, account ----------------------------------------------------------------------------

pub fn status(store: &Store) -> CmdResult<UrutauSyncStatus> {
    Ok(UrutauSyncStatus {
        enabled: store.sync_enabled()?,
        account: store.sync_state(ACCOUNT)?,
        device: store.sync_state(DEVICE)?,
        last_sync_at: store.sync_state(LAST_SYNC_AT)?,
        last_error: store.sync_state::<Option<String>>(LAST_ERROR)?.flatten(),
        pending: store.outbox_len()?,
        waiting: store.pending_len()?,
    })
}

/// A recovery key for a new account, shown to the user; nothing is stored until [`subscribe`].
pub fn new_recovery_key() -> CmdResult<String> {
    Ok(recovery::generate()?)
}

/// Page that pays (or renews) the annual subscription of this device's account.
/// The checkout for this device's account, in the app's language: Portuguese at the root, any
/// other language under /en.
pub fn pay_url(store: &Store, lang: &str) -> CmdResult<String> {
    let account: String = store
        .sync_state(ACCOUNT)?
        .ok_or_else(|| CmdError::new("sync.off", "sync is off"))?;
    let base = if lang.starts_with("pt") { "" } else { "/en" };
    Ok(format!(
        "{PAY_BASE}{base}/checkout/?tipo=anual#conta={account}"
    ))
}

fn turn_on(store: &mut Store, account: &str, device: &str, key: &Key) -> CmdResult<()> {
    keep_key(device, key)?;
    store.clear_sync_state()?;
    store.set_sync_state(ACCOUNT, &account)?;
    store.set_sync_state(DEVICE, &device)?;
    store.enable_sync()?;
    Ok(())
}

/// First device: creates an account on the service, its key wrapped by `words`. Returns the
/// account number. Sync starts once the subscription is paid.
pub fn subscribe(store: &mut Store, words: &str) -> CmdResult<String> {
    subscribe_with(store, &api_base(), words, KdfParams::default())
}

pub(crate) fn subscribe_with(
    store: &mut Store,
    base: &str,
    words: &str,
    kdf: KdfParams,
) -> CmdResult<String> {
    if store.sync_enabled()? {
        return Err(CmdError::new("sync.already_on", "sync is already on"));
    }
    let words = recovery::parse(words)?;
    let device = new_device_id();
    // A random number is taken only by chance: try another.
    for _ in 0..3 {
        let account = new_account_number()?;
        match Session::create(HttpTransport::new(base, &account)?, &device, &words, kdf) {
            Ok(session) => {
                turn_on(store, &account, &device, session.master())?;
                return Ok(account);
            }
            Err(SyncError::Exists) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(SyncError::Exists.into())
}

/// Another device: joins an existing account with its number and recovery key.
pub fn join(store: &mut Store, account: &str, words: &str) -> CmdResult<()> {
    join_with(store, &api_base(), account, words)
}

pub(crate) fn join_with(
    store: &mut Store,
    base: &str,
    account: &str,
    words: &str,
) -> CmdResult<()> {
    if store.sync_enabled()? {
        return Err(CmdError::new("sync.already_on", "sync is already on"));
    }
    let account: String = account.chars().filter(char::is_ascii_digit).collect();
    if !valid_account_number(&account) {
        let mut e = CmdError::new("sync.bad_account", "invalid account number");
        e.field = Some("account".into());
        return Err(e);
    }
    let device = new_device_id();
    let session = Session::join(HttpTransport::new(base, &account)?, &device, words)?;
    turn_on(store, &account, &device, session.master())
}

/// Turns sync off on this device: stops recording, forgets the key and the account here. The
/// account and the other devices are left as they are.
pub fn disable(store: &mut Store) -> CmdResult<()> {
    if let Some(device) = store.sync_state::<String>(DEVICE)? {
        let _ = vault::set(&vault_entry(&device), None);
    }
    store.disable_sync()?;
    store.clear_sync_state()?;
    Ok(())
}

/// A connection to this device's account, able to delete it.
pub fn account_connection(store: &Store, base: &str) -> CmdResult<HttpTransport> {
    let off = || CmdError::new("sync.off", "sync is off");
    let account: String = store.sync_state(ACCOUNT)?.ok_or_else(off)?;
    let device: String = store.sync_state(DEVICE)?.ok_or_else(off)?;
    let mut transport = HttpTransport::new(base, &account)?;
    transport.authenticate(&Keys::derive(&kept_key(&device)?).auth_token());
    Ok(transport)
}

/// Deletes the account from the service, for every device, then turns sync off here. The data in
/// this database stays. If the service doesn't confirm, nothing changes here.
pub fn delete_account(store: &mut Store, base: &str) -> CmdResult<()> {
    account_connection(store, base)?.delete_account()?;
    disable(store)
}

// --- Phones and browsers that only read ----------------------------------------------------------

/// The linked devices, and whether linking can be offered. Blocking.
pub fn phones(conn: &HttpTransport) -> CmdResult<UrutauSyncPhones> {
    Ok(UrutauSyncPhones {
        available: conn.web_app_available()?,
        phones: conn
            .readers()?
            .into_iter()
            .map(|r| UrutauSyncPhone {
                id: r.id,
                platform: r.platform,
                linked_at: r.linked_at,
                last_seen_at: r.last_seen_at,
            })
            .collect(),
    })
}

/// A code to link a device, ready to be registered with [`register_link`].
pub fn new_link(store: &Store, base: &str) -> CmdResult<(HttpTransport, String, NewReader)> {
    let conn = account_connection(store, base)?;
    let device: String = store
        .sync_state(DEVICE)?
        .ok_or_else(|| CmdError::new("sync.off", "sync is off"))?;
    let (code, reader) = link::create(conn.account(), &Keys::derive(&kept_key(&device)?))?;
    Ok((conn, code, reader))
}

/// Blocking.
pub fn register_link(
    conn: &HttpTransport,
    code: String,
    reader: &NewReader,
) -> CmdResult<UrutauSyncLink> {
    let made = conn.create_reader(reader).map_err(|e| match e {
        SyncError::Server(409, m) => CmdError::new("sync.too_many_phones", m),
        e => e.into(),
    })?;
    Ok(UrutauSyncLink {
        id: made.id,
        url: format!("{APP_BASE}/#vincular={code}"),
        code,
        expires_in: made.expires_in,
    })
}

// --- One sync -------------------------------------------------------------------------------

/// What a sync sends, taken from the database.
pub struct Outgoing {
    account: String,
    device: String,
    key: Key,
    ops: Vec<Op>,
    last_seq: i64,
    cursor: Cursor,
    clock: Clock,
}

/// What came back from the service.
pub struct Exchanged {
    sent: u32,
    /// Outbox position to acknowledge: set when the batch reached the service.
    ack: Option<i64>,
    incoming: Vec<Op>,
    unknown: Vec<UnknownOp>,
    generation: u64,
    cursor: Cursor,
    clock: Clock,
    /// An error after the batch was sent (reading failed): reported after acknowledging.
    error: Option<CmdError>,
}

pub fn prepare(store: &mut Store) -> CmdResult<Outgoing> {
    let off = || CmdError::new("sync.off", "sync is off");
    if !store.sync_enabled()? {
        return Err(off());
    }
    let account: String = store.sync_state(ACCOUNT)?.ok_or_else(off)?;
    let device: String = store.sync_state(DEVICE)?.ok_or_else(off)?;
    let key = kept_key(&device)?;
    let last: Option<Hlc> = store.sync_state(CLOCK)?;
    let mut clock = Clock::new(device.as_str(), last.as_ref())?;
    // Local changes are stamped before what arrives moves the clock forward.
    let (ops, last_seq) = store.take_outbox(&mut clock)?;
    store.set_sync_state(CLOCK, &clock.last())?;
    let cursor: Cursor = store.sync_state(CURSOR)?.unwrap_or_default();
    Ok(Outgoing {
        account,
        device,
        key,
        ops,
        last_seq,
        cursor,
        clock,
    })
}

/// Network only: sends the batch, then reads what the other devices sent. Blocking.
pub fn exchange(base: &str, out: Outgoing) -> CmdResult<Exchanged> {
    let Outgoing {
        account,
        device,
        key,
        ops,
        last_seq,
        mut cursor,
        clock,
    } = out;
    let mut session = Session::resume(HttpTransport::new(base, &account)?, &device, key)?;
    let sent = ops.len() as u32;
    session.push(ops)?;
    let (pulled, error) = match session.pull(&mut cursor) {
        Ok(p) => (p, None),
        Err(e) => (Pulled::default(), Some(e.into())),
    };
    Ok(Exchanged {
        sent,
        ack: Some(last_seq),
        incoming: pulled.ops,
        unknown: pulled.unknown,
        generation: pulled.generation,
        cursor,
        clock,
        error,
    })
}

/// Back in the database: acknowledges what was sent and applies what arrived. Returns, with the
/// counts, the Aave accounts whose records changed (history and wallet entries to refresh).
pub fn finish(store: &mut Store, ex: Exchanged) -> CmdResult<(UrutauSyncRun, Vec<String>)> {
    let Exchanged {
        sent,
        ack,
        incoming,
        unknown,
        generation,
        mut cursor,
        mut clock,
        error,
    } = ex;
    if let Some(seq) = ack {
        store.ack_outbox(seq)?;
    }
    if let Some(e) = error {
        return Err(e);
    }
    let now = Utc::now().timestamp_millis().max(0) as u64;
    for op in &incoming {
        // A device with its clock far ahead doesn't drag this one along; its ops still apply.
        let _ = clock.observe(&op.hlc, now);
    }
    store.keep_unknown(&unknown)?;
    let report = store.apply_remote(incoming)?;
    let known: Option<u64> = store.sync_state(GENERATION)?;
    if known.is_some_and(|g| g != generation) {
        // The service erased this account's data after the subscription expired: read from the
        // start and send everything again, on the next sync.
        store.resend_everything()?;
        cursor = Cursor::new();
    }
    store.set_sync_state(GENERATION, &generation)?;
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

/// Keeps the outcome of the last sync for the status.
pub fn record<T>(store: &Store, result: &CmdResult<T>) -> CmdResult<()> {
    match result {
        Ok(_) => {
            store.set_sync_state(LAST_SYNC_AT, &Utc::now())?;
            store.set_sync_state(LAST_ERROR, &Option::<String>::None)?;
        }
        Err(e) => store.set_sync_state(LAST_ERROR, &Some(e.code.clone()))?,
    }
    Ok(())
}

/// The three steps in a row (tests, and callers that may hold the database).
pub fn run_with(store: &mut Store, base: &str) -> CmdResult<(UrutauSyncRun, Vec<String>)> {
    let result = prepare(store)
        .and_then(|out| exchange(base, out))
        .and_then(|ex| finish(store, ex));
    record(store, &result)?;
    result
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
    use portfolio_sync::transport::test_server::TestServer;

    fn fast() -> KdfParams {
        KdfParams::insecure_for_tests()
    }

    #[test]
    fn two_databases_sync_through_the_service() {
        let server = TestServer::start();
        let words = new_recovery_key().unwrap();
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.upsert_wallet(&Wallet::new("Cold", "#000")).unwrap();

        let account = subscribe_with(&mut a, &server.url, &words, fast()).unwrap();
        assert!(valid_account_number(&account));
        assert_eq!(
            pay_url(&a, "pt-BR").unwrap(),
            format!("https://pay.urutau.xyz/checkout/?tipo=anual#conta={account}")
        );
        assert_eq!(
            pay_url(&a, "en").unwrap(),
            format!("https://pay.urutau.xyz/en/checkout/?tipo=anual#conta={account}")
        );
        assert_eq!(
            join_with(&mut b, &server.url, "123", &words)
                .unwrap_err()
                .code,
            "sync.bad_account"
        );
        let typed = format!("{} {}", &account[..8], &account[8..]);
        join_with(
            &mut b,
            &server.url,
            &typed,
            &words.to_lowercase().replace('-', " "),
        )
        .unwrap();

        assert_eq!(run_with(&mut a, &server.url).unwrap().0.sent, 1);
        assert_eq!(run_with(&mut b, &server.url).unwrap().0.applied, 1);
        assert_eq!(b.wallets().unwrap(), a.wallets().unwrap());
        let st = status(&b).unwrap();
        assert_eq!(st.account.as_deref(), Some(account.as_str()));
        assert!(st.enabled && st.last_error.is_none() && st.last_sync_at.is_some());

        // Unpaid: the attempt is recorded and nothing is lost.
        server.set_active(&account, false);
        a.upsert_wallet(&Wallet::new("Hot", "#111")).unwrap();
        assert_eq!(
            run_with(&mut a, &server.url).unwrap_err().code,
            "sync.inactive"
        );
        assert_eq!(
            status(&a).unwrap().last_error.as_deref(),
            Some("sync.inactive")
        );
        assert_eq!(status(&a).unwrap().pending, 1);
        server.set_active(&account, true);
        assert_eq!(run_with(&mut a, &server.url).unwrap().0.sent, 1);
        assert!(status(&a).unwrap().last_error.is_none());

        // More drawings than fit in one batch arrive whole.
        for i in 0..30 {
            let points: Vec<_> = (0..600)
                .map(|p| serde_json::json!({"t": "2026-12-01T00:00:00Z", "price": 80000.5 + p as f64}))
                .collect();
            let d = serde_json::json!({"id": format!("d{i}"), "coinId": "bitcoin", "tool": "brush",
                "color": "#3d8bfd", "text": null, "points": points});
            a.upsert_drawing(&serde_json::from_value(d).unwrap())
                .unwrap();
        }
        assert_eq!(run_with(&mut a, &server.url).unwrap().0.sent, 30);
        run_with(&mut b, &server.url).unwrap();
        let got = b.drawings("bitcoin").unwrap();
        assert_eq!(got.len(), 30);
        assert_eq!(got, a.drawings("bitcoin").unwrap());

        disable(&mut a).unwrap();
        assert_eq!(run_with(&mut a, &server.url).unwrap_err().code, "sync.off");
        assert!(status(&a).unwrap().account.is_none());
    }

    #[test]
    fn a_phone_is_linked_by_a_code_and_gets_only_what_reading_needs() {
        let server = TestServer::start();
        let mut a = Store::in_memory().unwrap();
        assert_eq!(new_link(&a, &server.url).err().unwrap().code, "sync.off");
        let words = new_recovery_key().unwrap();
        let account = subscribe_with(&mut a, &server.url, &words, fast()).unwrap();
        let conn = account_connection(&a, &server.url).unwrap();
        assert!(!phones(&conn).unwrap().available);
        server.open_web_app();

        let (conn, code, reader) = new_link(&a, &server.url).unwrap();
        let made = register_link(&conn, code, &reader).unwrap();
        assert_eq!(
            made.url,
            format!("https://app.urutau.xyz/#vincular={}", made.code)
        );
        let before = phones(&conn).unwrap();
        assert!(before.available && before.phones.is_empty());

        let id = link::link_id(&made.code).unwrap();
        let grant = link::accept(&made.code, &server.claim(&id).unwrap()).unwrap();
        assert!(server.claim(&id).is_none(), "once");
        assert_eq!(grant.account, account);
        let master = kept_key(&a.sync_state::<String>(DEVICE).unwrap().unwrap()).unwrap();
        assert_eq!(
            grant.data_key.bytes(),
            Keys::derive(&master).data.bytes(),
            "opens the batches"
        );
        assert!(!server.dump().contains(&made.code));

        let linked = phones(&conn).unwrap().phones;
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].id, made.id);
        conn.delete_reader(&made.id).unwrap();
        assert!(phones(&conn).unwrap().phones.is_empty());
    }

    #[test]
    fn after_the_service_erases_expired_data_every_device_sends_it_again() {
        let server = TestServer::start();
        let words = new_recovery_key().unwrap();
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        let mut cold = Wallet::new("Cold", "#000");
        a.upsert_wallet(&cold).unwrap();
        let account = subscribe_with(&mut a, &server.url, &words, fast()).unwrap();
        run_with(&mut a, &server.url).unwrap();
        join_with(&mut b, &server.url, &account, &words).unwrap();
        run_with(&mut b, &server.url).unwrap();
        run_with(&mut a, &server.url).unwrap();

        // Expired: each computer keeps working on its own, then the subscription is renewed.
        server.set_active(&account, false);
        server.erase_batches(&account);
        b.upsert_wallet(&Wallet::new("Só no B", "#222")).unwrap();
        server.set_active(&account, true);

        run_with(&mut a, &server.url).unwrap();
        assert!(status(&a).unwrap().pending > 0);
        // Edited before the resend goes out: the edit wins over the version being resent.
        cold.name = "Cold (novo)".into();
        a.upsert_wallet(&cold).unwrap();
        for _ in 0..2 {
            run_with(&mut a, &server.url).unwrap();
            run_with(&mut b, &server.url).unwrap();
        }
        run_with(&mut a, &server.url).unwrap();
        let names = |s: &Store| {
            let mut n: Vec<_> = s.wallets().unwrap().into_iter().map(|w| w.name).collect();
            n.sort();
            n
        };
        assert_eq!(names(&a), ["Cold (novo)", "Só no B"]);
        assert_eq!(names(&b), names(&a));

        // The service is whole again: a third computer gets everything, and nobody resends.
        let mut c = Store::in_memory().unwrap();
        join_with(&mut c, &server.url, &account, &words).unwrap();
        run_with(&mut c, &server.url).unwrap();
        assert_eq!(names(&c), names(&a));
        run_with(&mut a, &server.url).unwrap();
        assert_eq!(status(&a).unwrap().pending, 0);
    }

    #[test]
    fn a_waiting_change_is_not_replaced_by_what_is_resent() {
        let server = TestServer::start();
        let words = new_recovery_key().unwrap();
        let mut a = Store::in_memory().unwrap();
        let mut w = Wallet::new("Antes", "#000");
        a.upsert_wallet(&w).unwrap();
        subscribe_with(&mut a, &server.url, &words, fast()).unwrap();
        run_with(&mut a, &server.url).unwrap();
        w.name = "Depois".into();
        a.upsert_wallet(&w).unwrap();
        a.resend_everything().unwrap();
        // One entry for the wallet: the edit, stamped as new.
        assert_eq!(status(&a).unwrap().pending, 1);
    }

    #[test]
    fn deleting_the_account_erases_the_service_and_keeps_this_database() {
        let server = TestServer::start();
        let words = new_recovery_key().unwrap();
        let (mut a, mut b) = (Store::in_memory().unwrap(), Store::in_memory().unwrap());
        a.upsert_wallet(&Wallet::new("Cold", "#000")).unwrap();
        let account = subscribe_with(&mut a, &server.url, &words, fast()).unwrap();
        run_with(&mut a, &server.url).unwrap();
        join_with(&mut b, &server.url, &account, &words).unwrap();

        // Offline: still on, nothing lost.
        assert_eq!(
            delete_account(&mut a, "http://127.0.0.1:9")
                .unwrap_err()
                .code,
            "sync.network"
        );
        assert!(status(&a).unwrap().enabled);

        delete_account(&mut a, &server.url).unwrap();
        assert!(!status(&a).unwrap().enabled);
        assert_eq!(a.wallets().unwrap().len(), 1);
        assert!(server.dump().is_empty());
        // The other computer finds out on its next sync.
        assert_eq!(
            run_with(&mut b, &server.url).unwrap_err().code,
            "sync.unauthorized"
        );
    }

    #[test]
    fn joining_checks_the_phrase_and_the_account() {
        let server = TestServer::start();
        let words = new_recovery_key().unwrap();
        let mut a = Store::in_memory().unwrap();
        let account = subscribe_with(&mut a, &server.url, &words, fast()).unwrap();

        let mut b = Store::in_memory().unwrap();
        let other = new_recovery_key().unwrap();
        assert_eq!(
            join_with(&mut b, &server.url, &account, &other)
                .unwrap_err()
                .code,
            "sync.wrong_key"
        );
        assert_eq!(
            join_with(&mut b, &server.url, "9999999999999999", &words)
                .unwrap_err()
                .code,
            "sync.no_account"
        );
        assert_eq!(
            join_with(&mut b, &server.url, &account, "URUTAU-ABCD")
                .unwrap_err()
                .code,
            "sync.key_length"
        );
        let mut typo = words.clone().into_bytes();
        typo[7] = if typo[7] == b'A' { b'B' } else { b'A' };
        assert_eq!(
            join_with(
                &mut b,
                &server.url,
                &account,
                std::str::from_utf8(&typo).unwrap()
            )
            .unwrap_err()
            .code,
            "sync.key_typo"
        );
        assert_eq!(
            join_with(&mut b, "http://127.0.0.1:9", &account, &words)
                .unwrap_err()
                .code,
            "sync.network"
        );
        assert!(!b.sync_enabled().unwrap());
        assert_eq!(
            subscribe_with(&mut a, &server.url, &words, fast())
                .unwrap_err()
                .code,
            "sync.already_on"
        );
    }
}
