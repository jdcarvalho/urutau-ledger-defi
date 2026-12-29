//! Encryption of the local database: turning it on and off, the password, and restoring backups.
//!
//! One secret, the recovery key (`URUTAU-DB-…`), gives the key of the file. It is kept:
//! - inside the encrypted database itself, so the app can show it again;
//! - without a password, in the OS vault, so the app opens with nothing to type;
//! - with a password, **not** in the vault: `portfolio.db.key`, beside the database, holds the
//!   file's key wrapped by the password (Argon2id).
//!
//! It never goes to the JSON export, Urutau Sync or the logs.

use std::fs;
use std::path::Path;

use portfolio_store::{sibling, Store, StoreError};
use portfolio_sync::crypto::{KdfParams, Key, KeyFile, MIN_PASSWORD};
use portfolio_sync::{db_key, SyncError};

use crate::db_location::key_file;
use crate::state::{CmdError, CmdResult};

/// Where the recovery key is kept inside the encrypted database.
const RECOVERY: &str = "db.recovery_key";

/// The OS vault (in memory in the tests).
pub trait Vault {
    fn read(&self) -> Result<Option<String>, String>;
    fn write(&self, secret: Option<&str>) -> Result<(), String>;
}

/// This installation's entry in the OS vault. Another data folder (tests, portable installs) has
/// its own, so it never touches the main one.
pub struct OsVault {
    entry: String,
}

impl OsVault {
    pub fn new(data_dir: &Path, overridden: bool) -> Self {
        let entry = if overridden {
            let id = uuid::Uuid::new_v5(
                &uuid::Uuid::NAMESPACE_OID,
                data_dir.to_string_lossy().as_bytes(),
            );
            format!("database:{id}")
        } else {
            "database".into()
        };
        OsVault { entry }
    }
}

impl Vault for OsVault {
    fn read(&self) -> Result<Option<String>, String> {
        crate::secrets::read(&self.entry)
    }
    fn write(&self, secret: Option<&str>) -> Result<(), String> {
        crate::secrets::set(&self.entry, secret)
    }
}

/// Errors of a database key: the same as the sync key's, with texts of their own.
fn key_error(e: SyncError) -> CmdError {
    let mut err = CmdError::from(e);
    if let Some(rest) = err.code.strip_prefix("sync.key_") {
        err.code = format!("db.key_{rest}");
    }
    err
}

fn vault_error(e: String) -> CmdError {
    CmdError::new("db.vault", e)
}

fn convert_error(e: StoreError) -> CmdError {
    match e {
        // Handled by the caller, which restarts the app.
        StoreError::Reopen(_) => CmdError::new("db.reopen", e.to_string()),
        e => CmdError::new("db.convert_failed", e.to_string()),
    }
}

pub fn new_recovery_key() -> CmdResult<String> {
    db_key::generate().map_err(key_error)
}

pub fn check_password(password: &str) -> CmdResult<()> {
    if password.chars().count() < MIN_PASSWORD {
        return Err(CmdError::new("db.short_password", "password too short"));
    }
    Ok(())
}

// --- Keeping the key -----------------------------------------------------------------------------

/// Keeps the secret in the vault and reads it back: a vault that says yes and forgets would lock
/// the user out at the next start.
fn keep_in_vault(vault: &dyn Vault, recovery_key: &str) -> CmdResult<()> {
    vault.write(Some(recovery_key)).map_err(vault_error)?;
    match vault.read().map_err(vault_error)? {
        Some(k) if k == recovery_key => Ok(()),
        _ => Err(vault_error("the key did not come back".into())),
    }
}

/// Writes the key file, replacing the previous one at once, and reads it back.
fn keep_with_password(db: &Path, key: &Key, password: &str, kdf: KdfParams) -> CmdResult<()> {
    check_password(password)?;
    let failed = |e: String| CmdError::new("db.key_file", e);
    let wrapped = KeyFile::wrap_password(key, password, kdf).map_err(key_error)?;
    let json = serde_json::to_vec_pretty(&wrapped).map_err(|e| failed(e.to_string()))?;
    let (file, tmp) = (key_file(db), sibling(db, ".key.tmp"));
    let written = fs::write(&tmp, json)
        .and_then(|()| fs::OpenOptions::new().write(true).open(&tmp)?.sync_all())
        .map_err(|e| failed(e.to_string()))
        .and_then(|()| {
            let back = read_key_file(&tmp)?
                .unwrap_password(password)
                .map_err(key_error)?;
            if back.bytes() != key.bytes() {
                return Err(failed("the key did not come back".into()));
            }
            fs::rename(&tmp, &file).map_err(|e| failed(e.to_string()))
        });
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
}

fn read_key_file(path: &Path) -> CmdResult<KeyFile> {
    let failed = |e: String| CmdError::new("db.key_file", e);
    let bytes = fs::read(path).map_err(|e| failed(e.to_string()))?;
    serde_json::from_slice(&bytes).map_err(|e| failed(e.to_string()))
}

fn remove_key_file(db: &Path) -> CmdResult<()> {
    match fs::remove_file(key_file(db)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(CmdError::new("db.key_file", e.to_string()))
        }
        _ => Ok(()),
    }
}

/// The recovery key of the open database.
pub fn recovery_key(store: &Store) -> CmdResult<String> {
    let off = || CmdError::new("db.not_encrypted", "the database is not encrypted");
    if !store.is_encrypted() {
        return Err(off());
    }
    store.get_kv(RECOVERY)?.ok_or_else(off)
}

// --- On, off, password ---------------------------------------------------------------------------

/// Encrypts the database at `path`. The key is kept, and read back, before the files are switched;
/// when anything fails the plain database stays in use.
pub fn encrypt(
    store: &mut Store,
    path: &Path,
    vault: &dyn Vault,
    recovery: &str,
    password: Option<&str>,
    kdf: KdfParams,
) -> CmdResult<()> {
    if store.is_encrypted() {
        return Err(CmdError::new("db.already_encrypted", "already encrypted"));
    }
    let recovery = db_key::parse(recovery).map_err(key_error)?;
    let key = db_key::derive(&recovery).map_err(key_error)?;
    if let Some(p) = password {
        check_password(p)?;
    }
    let new = prepare(store, path, Some(&key), |s| s.set_kv(RECOVERY, &recovery))?;
    let kept = match password {
        Some(p) => keep_with_password(path, &key, p, kdf),
        // A key file left behind would make the next start ask for a password.
        None => remove_key_file(path).and_then(|()| keep_in_vault(vault, &recovery)),
    };
    let done = kept.and_then(|()| {
        store
            .replace_with(path, &new, Some(&key))
            .map_err(convert_error)
    });
    if let Err(e) = done {
        let _ = fs::remove_file(&new);
        let _ = remove_key_file(path);
        if password.is_none() {
            let _ = vault.write(None);
        }
        return Err(e);
    }
    if password.is_some() {
        let _ = vault.write(None);
    }
    Ok(())
}

/// Back to a plain file. The key is forgotten only after the switch.
pub fn decrypt(store: &mut Store, path: &Path, vault: &dyn Vault) -> CmdResult<()> {
    if !store.is_encrypted() {
        return Err(CmdError::new("db.not_encrypted", "not encrypted"));
    }
    // Encrypted backups still open with the recovery key: it must not stay readable in the file.
    let new = prepare(store, path, None, |s| s.erase_kv(RECOVERY))?;
    if let Err(e) = store.replace_with(path, &new, None) {
        let _ = fs::remove_file(&new);
        return Err(convert_error(e));
    }
    let _ = remove_key_file(path);
    let _ = vault.write(None);
    Ok(())
}

/// Writes the converted copy beside the database and applies `change` to it.
fn prepare(
    store: &Store,
    path: &Path,
    key: Option<&Key>,
    change: impl FnOnce(&Store) -> Result<(), StoreError>,
) -> CmdResult<std::path::PathBuf> {
    let new = sibling(path, ".new");
    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(sibling(&new, suffix));
    }
    store.export_to(&new, key).map_err(convert_error)?;
    // Closing it folds the WAL back into the file.
    let changed = Store::open_with_key(&new, key).and_then(|s| change(&s));
    if let Err(e) = changed {
        let _ = fs::remove_file(&new);
        return Err(convert_error(e));
    }
    Ok(new)
}

/// Sets or changes the password (`Some`), taking the key out of the vault, or goes back to the
/// vault (`None`). The new way to open is in place before the previous one is removed.
pub fn set_password(
    store: &Store,
    path: &Path,
    vault: &dyn Vault,
    password: Option<&str>,
    kdf: KdfParams,
) -> CmdResult<()> {
    let recovery = recovery_key(store)?;
    match password {
        Some(p) => {
            let key = db_key::derive(&recovery).map_err(key_error)?;
            keep_with_password(path, &key, p, kdf)?;
            // The point of a password is that the vault can't open the database.
            vault.write(None).map_err(vault_error)
        }
        None => {
            keep_in_vault(vault, &recovery)?;
            remove_key_file(path)
        }
    }
}

// --- Opening -------------------------------------------------------------------------------------

/// What the user gave to open the database.
#[derive(Default)]
pub struct Given {
    pub password: Option<String>,
    pub recovery_key: Option<String>,
}

/// Opens the encrypted database at `path`: with what the user typed or, with nothing typed, with
/// the key in the vault. Never creates a database.
pub fn open(path: &Path, vault: &dyn Vault, given: &Given) -> CmdResult<Store> {
    let with_password = key_file(path).exists();
    if let Some(typed) = &given.recovery_key {
        let recovery = db_key::parse(typed).map_err(key_error)?;
        let key = db_key::derive(&recovery).map_err(key_error)?;
        let store = Store::open_with_key(path, Some(&key))?;
        if !with_password {
            // Not fatal: without it the key is asked again next time.
            let _ = keep_in_vault(vault, &recovery);
        }
        return Ok(store);
    }
    if let Some(p) = &given.password {
        let key = read_key_file(&key_file(path))?
            .unwrap_password(p)
            .map_err(|e| match e {
                SyncError::WrongPassphrase => CmdError::new("db.wrong_password", e.to_string()),
                e => key_error(e),
            })?;
        let store = Store::open_with_key(path, Some(&key))?;
        // Left by this computer from before a password was set on another one.
        let _ = vault.write(None);
        return Ok(store);
    }
    if with_password {
        return Err(CmdError::new("db.password_needed", "password needed"));
    }
    let kept = vault
        .read()
        .map_err(|e| CmdError::new("db.vault_denied", e))?
        .ok_or_else(|| CmdError::new("db.no_key", "no key in the vault"))?;
    let key = db_key::derive(&kept).map_err(|e| CmdError::new("db.no_key", e.to_string()))?;
    Store::open_with_key(path, Some(&key)).map_err(|e| match e {
        // The vault has the key of some other database.
        StoreError::WrongKey => CmdError::new("db.no_key", e.to_string()),
        e => e.into(),
    })
}

// --- Restoring -----------------------------------------------------------------------------------

/// Puts an encrypted backup in the place of the database at `path`. The result follows the current
/// database (its key, or plain), whatever key the backup had: `typed` is only needed for a backup
/// made with another one. Urutau Sync is off in the restored database, or what is on the service
/// would undo the restore.
pub fn restore(
    store: &mut Store,
    path: &Path,
    backup: &Path,
    typed: Option<&str>,
) -> CmdResult<()> {
    let typed_key = typed.map(db_key::derive).transpose().map_err(key_error)?;
    // Opening may write (migrations): work on a copy, the backup stays as it is.
    let copy = sibling(path, ".restore");
    let clean = |p: &Path| {
        for suffix in ["", "-wal", "-shm"] {
            let _ = fs::remove_file(sibling(p, suffix));
        }
    };
    clean(&copy);
    let result = (|| {
        fs::copy(backup, &copy).map_err(|e| CmdError::new("db.restore_failed", e.to_string()))?;
        let mut opened = None;
        for key in [typed_key.as_ref(), store.key()].into_iter().flatten() {
            match Store::open_with_key(&copy, Some(key)) {
                Ok(s) => {
                    opened = Some(s);
                    break;
                }
                Err(StoreError::WrongKey) => {}
                Err(e) => return Err(e.into()),
            }
        }
        let source = opened.ok_or_else(|| {
            let code = if typed.is_some() {
                "db.wrong_key"
            } else {
                "db.backup_key_needed"
            };
            CmdError::new(code, "the backup was made with another key")
        })?;
        if source.is_newer()? {
            return Err(CmdError::new("db.newer", "made by a newer version"));
        }
        let recovery = match store.is_encrypted() {
            true => Some(recovery_key(store)?),
            false => None,
        };
        let new = prepare(&source, path, store.key(), |s| match &recovery {
            Some(k) => s.set_kv(RECOVERY, k),
            None => s.erase_kv(RECOVERY),
        })?;
        drop(source);
        let key = store.key().cloned();
        if let Err(e) = store.replace_with(path, &new, key.as_ref()) {
            let _ = fs::remove_file(&new);
            return Err(convert_error(e));
        }
        crate::services::urutau_sync::disable(store)
    })();
    clean(&copy);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;

    use portfolio_core::model::Wallet;
    use portfolio_store::{file_state, FileState};

    #[derive(Default)]
    struct TestVault {
        kept: RefCell<Option<String>>,
        /// Refuses to be read (access denied) or to be written (no vault).
        deny_read: Cell<bool>,
        deny_write: Cell<bool>,
        /// Says yes and keeps nothing.
        forgets: Cell<bool>,
    }

    impl Vault for TestVault {
        fn read(&self) -> Result<Option<String>, String> {
            if self.deny_read.get() {
                return Err("denied".into());
            }
            Ok(self.kept.borrow().clone())
        }
        fn write(&self, secret: Option<&str>) -> Result<(), String> {
            if self.deny_write.get() {
                return Err("no vault".into());
            }
            if !self.forgets.get() {
                *self.kept.borrow_mut() = secret.map(Into::into);
            }
            Ok(())
        }
    }

    const PASSWORD: &str = "uma Senha boa";

    fn kdf() -> KdfParams {
        KdfParams::insecure_for_tests()
    }

    struct Setup {
        _dir: tempfile::TempDir,
        path: PathBuf,
        store: Store,
        vault: TestVault,
        key: String,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        let store = Store::open(&path).unwrap();
        store
            .upsert_wallet(&Wallet::new("Principal", "#fff"))
            .unwrap();
        Setup {
            _dir: dir,
            path,
            store,
            vault: TestVault::default(),
            key: new_recovery_key().unwrap(),
        }
    }

    impl Setup {
        fn encrypt(&mut self, password: Option<&str>) -> CmdResult<()> {
            encrypt(
                &mut self.store,
                &self.path,
                &self.vault,
                &self.key,
                password,
                kdf(),
            )
        }
        /// Closes the database, as quitting does.
        fn close(&mut self) {
            self.store = Store::in_memory().unwrap();
        }
        fn open(&self, password: Option<&str>, recovery_key: Option<&str>) -> CmdResult<Store> {
            open(
                &self.path,
                &self.vault,
                &Given {
                    password: password.map(Into::into),
                    recovery_key: recovery_key.map(Into::into),
                },
            )
        }
        fn files(&self) -> Vec<String> {
            let mut v: Vec<String> = fs::read_dir(self.path.parent().unwrap())
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into())
                .filter(|n: &String| !n.ends_with("-wal") && !n.ends_with("-shm"))
                .collect();
            v.sort();
            v
        }
    }

    fn code<T>(r: CmdResult<T>) -> String {
        r.err().expect("an error").code
    }

    fn wallets(s: &Store) -> usize {
        s.wallets().unwrap().len()
    }

    #[test]
    fn without_a_password_the_vault_opens_it() {
        let mut t = setup();
        t.encrypt(None).unwrap();
        assert_eq!(t.vault.kept.borrow().as_deref(), Some(t.key.as_str()));
        assert_eq!(recovery_key(&t.store).unwrap(), t.key);
        assert_eq!(t.files(), ["portfolio.db"]);
        assert_eq!(code(t.encrypt(None)), "db.already_encrypted");
        t.close();
        assert_eq!(wallets(&t.open(None, None).unwrap()), 1);

        t.store = t.open(None, None).unwrap();
        decrypt(&mut t.store, &t.path, &t.vault).unwrap();
        assert_eq!(wallets(&t.store), 1);
        assert_eq!(t.vault.kept.borrow().as_deref(), None);
        t.close();
        assert_eq!(file_state(&t.path).unwrap(), FileState::Plain);
        // The recovery key, which still opens the encrypted backups, left no trace in the file.
        let bytes = fs::read(&t.path).unwrap();
        assert!(!bytes.windows(t.key.len()).any(|w| w == t.key.as_bytes()));
    }

    #[test]
    fn with_a_password_the_vault_has_nothing() {
        let mut t = setup();
        assert_eq!(code(t.encrypt(Some("curta"))), "db.short_password");
        assert!(!t.store.is_encrypted());
        t.encrypt(Some(PASSWORD)).unwrap();
        assert_eq!(t.vault.kept.borrow().as_deref(), None);
        assert_eq!(t.files(), ["portfolio.db", "portfolio.db.key"]);
        t.close();
        assert_eq!(code(t.open(None, None)), "db.password_needed");
        assert_eq!(code(t.open(Some("outra senha"), None)), "db.wrong_password");
        assert_eq!(wallets(&t.open(Some(PASSWORD), None).unwrap()), 1);
        // Forgotten password: the recovery key opens, and nothing goes to the vault.
        t.store = t.open(None, Some(&t.key)).unwrap();
        assert_eq!(t.vault.kept.borrow().as_deref(), None);
        set_password(&t.store, &t.path, &t.vault, Some("senha nova"), kdf()).unwrap();
        assert_eq!(code(t.open(Some(PASSWORD), None)), "db.wrong_password");
        t.open(Some("senha nova"), None).unwrap();

        // Back to the vault, and to a password again.
        set_password(&t.store, &t.path, &t.vault, None, kdf()).unwrap();
        assert_eq!(t.files(), ["portfolio.db"]);
        t.open(None, None).unwrap();
        set_password(&t.store, &t.path, &t.vault, Some(PASSWORD), kdf()).unwrap();
        assert_eq!(t.vault.kept.borrow().as_deref(), None);
    }

    #[test]
    fn a_lost_or_damaged_key_file_still_leaves_the_recovery_key() {
        let mut t = setup();
        t.encrypt(Some(PASSWORD)).unwrap();
        t.close();
        fs::write(key_file(&t.path), b"garbage").unwrap();
        assert_eq!(code(t.open(Some(PASSWORD), None)), "db.key_file");
        t.open(None, Some(&t.key)).unwrap();
        fs::remove_file(key_file(&t.path)).unwrap();
        assert_eq!(code(t.open(None, None)), "db.no_key");
        t.open(None, Some(&t.key)).unwrap();
    }

    #[test]
    fn no_vault_no_encryption_and_nothing_changes() {
        for (deny_write, deny_read, forgets) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let mut t = setup();
            t.vault.deny_write.set(deny_write);
            t.vault.deny_read.set(deny_read);
            t.vault.forgets.set(forgets);
            assert_eq!(code(t.encrypt(None)), "db.vault");
            assert!(!t.store.is_encrypted());
            assert_eq!(wallets(&t.store), 1);
            assert_eq!(t.files(), ["portfolio.db"]);
            // A password needs no vault.
            t.encrypt(Some(PASSWORD)).unwrap();
            t.close();
            t.open(Some(PASSWORD), None).unwrap();
        }
    }

    #[test]
    fn a_failed_switch_forgets_the_new_key() {
        let mut t = setup();
        // Something is in the way of the switch.
        fs::write(sibling(&t.path, ".old"), b"x").unwrap();
        assert_eq!(code(t.encrypt(None)), "db.convert_failed");
        assert_eq!(t.vault.kept.borrow().as_deref(), None);
        assert_eq!(code(t.encrypt(Some(PASSWORD))), "db.convert_failed");
        assert_eq!(t.files(), ["portfolio.db", "portfolio.db.old"]);
        assert_eq!(wallets(&t.store), 1);
        assert!(!t.store.is_encrypted());
    }

    #[test]
    fn without_the_right_key_nothing_is_opened_nor_created() {
        let mut t = setup();
        t.encrypt(None).unwrap();
        t.close();
        let before = fs::read(&t.path).unwrap();

        // Another computer, or a vault that was cleared.
        let kept = t.vault.kept.take();
        assert_eq!(code(t.open(None, None)), "db.no_key");
        // The key of some other database.
        *t.vault.kept.borrow_mut() = Some(new_recovery_key().unwrap());
        assert_eq!(code(t.open(None, None)), "db.no_key");
        t.vault.deny_read.set(true);
        assert_eq!(code(t.open(None, None)), "db.vault_denied");
        t.vault.deny_read.set(false);
        let other = new_recovery_key().unwrap();
        assert_eq!(code(t.open(None, Some(&other))), "db.wrong_key");
        assert_eq!(code(t.open(None, Some("URUTAU-DB-12"))), "db.key_length");
        let sync = crate::services::urutau_sync::new_recovery_key().unwrap();
        assert_eq!(code(t.open(None, Some(&sync))), "db.key_kind");
        assert_eq!(fs::read(&t.path).unwrap(), before);
        assert_eq!(t.files(), ["portfolio.db"]);

        // Typed once, kept in this computer's vault.
        t.open(None, Some(&t.key)).unwrap();
        assert_eq!(*t.vault.kept.borrow(), kept);
        t.open(None, None).unwrap();
    }

    /// The real vault of this computer, in an entry of its own that is removed at the end.
    /// `cargo test -p portfolio-crypto real_vault -- --ignored`
    #[test]
    #[ignore = "writes to the OS vault"]
    fn real_vault_keeps_the_key() {
        let mut t = setup();
        let vault = OsVault::new(t.path.parent().unwrap(), true);
        assert_ne!(vault.entry, "database");
        assert_eq!(vault.read(), Ok(None));
        encrypt(&mut t.store, &t.path, &vault, &t.key, None, kdf()).unwrap();
        t.close();
        let opened = open(&t.path, &vault, &Given::default()).map(|s| wallets(&s));
        vault.write(None).unwrap();
        assert_eq!(opened.unwrap(), 1);
        assert_eq!(vault.read(), Ok(None));
    }

    #[test]
    fn restores_an_encrypted_backup() {
        let mut t = setup();
        t.encrypt(None).unwrap();
        let dir = t.path.parent().unwrap().join("backups");
        let backup = portfolio_io::backup(&t.store, &dir, "1").unwrap();
        assert!(backup.to_string_lossy().ends_with(".db"));
        let made = fs::read(&backup).unwrap();
        t.store
            .upsert_wallet(&Wallet::new("Depois", "#000"))
            .unwrap();
        t.store.enable_sync().unwrap();

        restore(&mut t.store, &t.path, &backup, None).unwrap();
        assert_eq!(wallets(&t.store), 1);
        assert!(!t.store.sync_enabled().unwrap());
        assert_eq!(fs::read(&backup).unwrap(), made, "the backup is untouched");
        t.close();
        t.store = t.open(None, None).unwrap();

        // Off and on again gives another key: the old backup asks for its own.
        decrypt(&mut t.store, &t.path, &t.vault).unwrap();
        assert_eq!(
            code(restore(&mut t.store, &t.path, &backup, None)),
            "db.backup_key_needed"
        );
        let old_key = std::mem::replace(&mut t.key, new_recovery_key().unwrap());
        restore(&mut t.store, &t.path, &backup, Some(&old_key)).unwrap();
        assert!(!t.store.is_encrypted(), "follows the current database");
        t.encrypt(None).unwrap();
        assert_eq!(
            code(restore(&mut t.store, &t.path, &backup, Some(&t.key))),
            "db.wrong_key"
        );
        restore(&mut t.store, &t.path, &backup, Some(&old_key)).unwrap();
        assert_eq!(recovery_key(&t.store).unwrap(), t.key);
        t.close();
        assert_eq!(wallets(&t.open(None, None).unwrap()), 1);
        assert_eq!(t.files(), ["backups", "portfolio.db"]);
    }

    #[test]
    fn the_recovery_key_never_leaves_in_an_export_nor_in_sync() {
        let mut t = setup();
        t.store.enable_sync().unwrap();
        t.encrypt(None).unwrap();
        let file = portfolio_io::export(&t.store, "1", None).unwrap();
        assert!(!serde_json::to_string(&file).unwrap().contains(&t.key));
        let mut clock = portfolio_sync::Clock::new("d-test", None).unwrap();
        t.store.resend_everything().unwrap();
        let (ops, _) = t.store.take_outbox(&mut clock).unwrap();
        assert!(!ops.is_empty());
        assert!(!serde_json::to_string(&ops).unwrap().contains(&t.key));
    }
}
