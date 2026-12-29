//! Encryption of the database file (SQLCipher) and the safe replacement of one file by another.
//!
//! Turning encryption on or off, and restoring a backup, all work the same way: a new file is
//! written beside the database ([`Store::export_to`]), checked against the original, and only then
//! takes its place ([`Store::replace_with`]). The steps leave files behind that say, after a crash
//! or a power cut, which one is good:
//!
//! | On disk | Meaning | [`recover`] |
//! |---|---|---|
//! | `db` + `db.new` | stopped before the switch | drops `db.new` |
//! | `db.old`, no `db` | stopped in the middle of the switch | `db.old` is the database again |
//! | `db` + `db.old` | switched, not cleaned up | `db.old` goes once `db` opened |

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use portfolio_sync::crypto::Key;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use zeroize::Zeroizing;

use crate::{Store, StoreError, StoreResult};

const PLAIN_HEADER: &[u8] = b"SQLite format 3\0";
/// Present in a file that took another's place, until the replaced one is deleted. Without it a
/// `.old` file is never deleted: whatever sits at the database's path isn't its replacement.
const REPLACED: &str = "db.replaced";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileState {
    /// No file, or an empty one: opening it creates a database.
    Missing,
    Plain,
    /// Not a plain SQLite file, so encrypted (or damaged; only a key can tell).
    Encrypted,
}

/// What is at `path`, from its first bytes.
pub fn file_state(path: &Path) -> std::io::Result<FileState> {
    use std::io::Read;
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(FileState::Missing),
        Err(e) => return Err(e),
    };
    let mut head = Vec::new();
    file.take(PLAIN_HEADER.len() as u64)
        .read_to_end(&mut head)?;
    Ok(match head.as_slice() {
        [] => FileState::Missing,
        PLAIN_HEADER => FileState::Plain,
        _ => FileState::Encrypted,
    })
}

/// `portfolio.db` + `suffix`, in the same folder.
pub fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut p: OsString = path.as_os_str().to_owned();
    p.push(suffix);
    p.into()
}

fn remove_if_there(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

fn remove_with_wal(path: &Path) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        remove_if_there(&sibling(path, suffix))?;
    }
    Ok(())
}

/// Moves a closed database. Its `-wal`, normally gone by then, goes along: it may hold the last
/// writes, and must never be left beside another database.
fn rename_with_wal(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::rename(from, to)?;
    let wal = sibling(from, "-wal");
    if wal.exists() {
        fs::rename(&wal, sibling(to, "-wal"))?;
    }
    remove_if_there(&sibling(from, "-shm"))
}

/// Asks the disk to really have the file and the folder's entries before going on.
fn flush(path: &Path) -> std::io::Result<()> {
    fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        let _ = fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

/// Finishes or undoes a replacement that was interrupted. Runs before looking for the database.
pub fn recover(path: &Path) -> std::io::Result<()> {
    let (new, old) = (sibling(path, ".new"), sibling(path, ".old"));
    if !path.exists() && old.exists() {
        fs::rename(&old, path)?;
        let (old_wal, wal) = (sibling(&old, "-wal"), sibling(path, "-wal"));
        if old_wal.exists() && !wal.exists() {
            fs::rename(old_wal, wal)?;
        }
    }
    if path.exists() {
        remove_with_wal(&new)?;
    }
    Ok(())
}

/// Deletes the replaced file left by a replacement that stopped right before cleaning up.
/// `store` is the database at `path`, already open.
pub fn discard_replaced(store: &Store, path: &Path) -> StoreResult<()> {
    if store.get_kv::<bool>(REPLACED)?.is_some() {
        remove_with_wal(&sibling(path, ".old"))?;
        store.delete_kv(REPLACED)?;
    }
    Ok(())
}

/// SQLCipher's raw key syntax: the 32 bytes are used as they are, with no password stretching.
fn raw_key(key: Option<&Key>) -> Zeroizing<String> {
    let mut s = Zeroizing::new(String::with_capacity(67));
    if let Some(k) = key {
        s.push_str("x'");
        for b in k.bytes() {
            s.push(char::from_digit(u32::from(b >> 4), 16).expect("hex digit"));
            s.push(char::from_digit(u32::from(b & 15), 16).expect("hex digit"));
        }
        s.push('\'');
    }
    s
}

fn wrong_key(e: rusqlite::Error) -> StoreError {
    match e.sqlite_error_code() {
        Some(ErrorCode::NotADatabase) => StoreError::WrongKey,
        _ => e.into(),
    }
}

/// An existing database file. Never creates one.
fn connect(path: &Path, key: Option<&Key>) -> StoreResult<Connection> {
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    if key.is_some() {
        conn.pragma_update(None, "key", raw_key(key).as_str())?;
        conn.execute_batch("PRAGMA temp_store = MEMORY;")?;
    }
    // The key is only checked when something is read.
    conn.query_row("SELECT COUNT(*) FROM sqlite_master", [], |_| Ok(()))
        .map_err(wrong_key)?;
    Ok(conn)
}

/// Everything in the schema (tables, indexes, triggers), sorted.
fn schema(conn: &Connection) -> StoreResult<Vec<(String, String, Option<String>)>> {
    let mut st = conn.prepare("SELECT type, name, sql FROM sqlite_master ORDER BY type, name")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Compares a table value by value, in the order both files keep it.
fn same_rows(a: &Connection, b: &Connection, table: &str) -> StoreResult<bool> {
    let sql = format!("SELECT * FROM \"{}\"", table.replace('"', "\"\""));
    let (mut a, mut b) = (a.prepare(&sql)?, b.prepare(&sql)?);
    let columns = a.column_count();
    if columns != b.column_count() {
        return Ok(false);
    }
    let (mut a, mut b) = (a.query([])?, b.query([])?);
    loop {
        match (a.next()?, b.next()?) {
            (None, None) => return Ok(true),
            (Some(x), Some(y)) => {
                for i in 0..columns {
                    if x.get_ref(i)? != y.get_ref(i)? {
                        return Ok(false);
                    }
                }
            }
            _ => return Ok(false),
        }
    }
}

/// Whether `copy` has the same schema and exactly the same content as `original`, and is sound.
fn verify(original: &Connection, copy: &Connection, encrypted: bool) -> StoreResult<()> {
    let objects = schema(original)?;
    if objects != schema(copy)? {
        return Err(StoreError::Mismatch("schema".into()));
    }
    let version = |c: &Connection| c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0));
    if version(original)? != version(copy)? {
        return Err(StoreError::Mismatch("version".into()));
    }
    for (_, table, _) in objects.iter().filter(|(kind, ..)| kind == "table") {
        if !same_rows(original, copy, table)? {
            return Err(StoreError::Mismatch(format!("rows of {table}")));
        }
    }
    let sound: String = copy.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if sound != "ok" {
        return Err(StoreError::Mismatch(sound));
    }
    // One row per damaged page; none when all is well.
    if encrypted && copy.prepare("PRAGMA cipher_integrity_check")?.exists([])? {
        return Err(StoreError::Mismatch("encrypted pages".into()));
    }
    Ok(())
}

impl Store {
    /// Opens an existing database with its key, or a plain one with `None`. A missing file is an
    /// error, never a new empty database.
    pub fn open_with_key(path: &Path, key: Option<&Key>) -> StoreResult<Self> {
        Self::init(connect(path, key)?, key.cloned())
    }

    pub fn is_encrypted(&self) -> bool {
        self.key.is_some()
    }

    /// Whether the file was written by a newer version of the app, with a schema this one lacks.
    pub fn is_newer(&self) -> StoreResult<bool> {
        Ok(self.schema_version()? > crate::SCHEMA_VERSION)
    }

    /// Removes a value leaving no trace of it in the file's free space.
    pub fn erase_kv(&self, key: &str) -> StoreResult<()> {
        self.conn
            .query_row("PRAGMA secure_delete = ON", [], |_| Ok(()))?;
        self.delete_kv(key)
    }

    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }

    /// Writes the whole database to `dest`, encrypted with `key` (or plain with `None`), and checks
    /// the result against this one. Nothing is left at `dest` when it fails.
    pub fn export_to(&self, dest: &Path, key: Option<&Key>) -> StoreResult<()> {
        // Refuses a file that is already there. SQLite fills the empty one: an encrypted database is
        // opened without permission to create files, which would also apply to ATTACH.
        fs::File::create_new(dest)?;
        let result = self.export_and_verify(dest, key);
        if result.is_err() {
            let _ = remove_with_wal(dest);
        }
        result
    }

    fn export_and_verify(&self, dest: &Path, key: Option<&Key>) -> StoreResult<()> {
        self.conn.execute(
            "ATTACH DATABASE ?1 AS converted KEY ?2",
            [dest.to_string_lossy().as_ref(), raw_key(key).as_str()],
        )?;
        let copied = self
            .conn
            .query_row("SELECT sqlcipher_export('converted')", [], |_| Ok(()))
            .and_then(|()| {
                // Not part of what sqlcipher_export copies.
                let v: u32 = self
                    .conn
                    .query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
                self.conn
                    .execute_batch(&format!("PRAGMA converted.user_version = {v}"))
            });
        let detached = self.conn.execute_batch("DETACH DATABASE converted");
        copied?;
        detached?;
        verify(&self.conn, &connect(dest, key)?, key.is_some())?;
        flush(dest)?;
        Ok(())
    }

    /// Puts the database at `new` (opened by `key`) in the place of this one, at `path`. When a
    /// step fails the current file goes back to its place and stays open.
    pub fn replace_with(&mut self, path: &Path, new: &Path, key: Option<&Key>) -> StoreResult<()> {
        let old = sibling(path, ".old");
        // A leftover that was never confirmed as replaced isn't ours to overwrite.
        if old.exists() {
            return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists).into());
        }
        {
            let n = Store::open_with_key(new, key)?;
            n.set_kv(REPLACED, &true)?;
        }
        flush(new)?;

        let _ = self
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        // Files can't be renamed while open on Windows.
        let old_key = self.key.clone();
        *self = Store::in_memory()?;

        let switched = rename_with_wal(path, &old)
            .and_then(|()| fs::rename(new, path))
            .map_err(StoreError::from)
            .and_then(|()| flush(path).map_err(Into::into))
            .and_then(|()| Store::open_with_key(path, key));
        match switched {
            Ok(store) => {
                *self = store;
                // Left for the next start when it fails.
                let _ = discard_replaced(self, path);
                Ok(())
            }
            Err(e) => {
                let undone = if old.exists() {
                    remove_with_wal(path).and_then(|()| rename_with_wal(&old, path))
                } else {
                    Ok(())
                };
                *self = undone
                    .map_err(StoreError::from)
                    .and_then(|()| Store::open_with_key(path, old_key.as_ref()))
                    .map_err(|undo| StoreError::Reopen(format!("{e}; {undo}")))?;
                Err(e)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use portfolio_core::model::Wallet;

    const SECRET: &str = "Carteira muito secreta";

    fn filled(path: &Path) -> Store {
        let s = Store::open(path).unwrap();
        fill(&s);
        s
    }

    fn fill(s: &Store) {
        for i in 0..50 {
            s.upsert_wallet(&Wallet::new(format!("{SECRET} {i}"), "BRL"))
                .unwrap();
        }
    }

    fn names(s: &Store) -> Vec<String> {
        s.wallets().unwrap().into_iter().map(|w| w.name).collect()
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into())
            .collect();
        v.sort();
        v
    }

    fn holds(path: &Path, text: &str) -> bool {
        fs::read(path)
            .map(|b| b.windows(text.len()).any(|w| w == text.as_bytes()))
            .unwrap_or(false)
    }

    /// Encrypts the database at `path`, the way the app does.
    fn convert(s: &mut Store, path: &Path, key: Option<&Key>) -> StoreResult<()> {
        let new = sibling(path, ".new");
        s.export_to(&new, key)?;
        s.replace_with(path, &new, key)
    }

    #[test]
    fn encrypts_and_decrypts_without_losing_anything() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        let mut s = filled(&path);
        s.enable_sync().unwrap();
        let (before, queued) = (names(&s), s.outbox_len().unwrap());
        assert!(queued > 0);
        let objects = schema(&s.conn).unwrap();
        assert_eq!(file_state(&path).unwrap(), FileState::Plain);

        let key = Key::random().unwrap();
        convert(&mut s, &path, Some(&key)).unwrap();
        assert!(s.is_encrypted());
        assert_eq!(names(&s), before);
        assert_eq!(schema(&s.conn).unwrap(), objects);
        assert_eq!(s.outbox_len().unwrap(), queued, "nothing new to sync");
        // Triggers still work.
        s.upsert_wallet(&Wallet::new(SECRET, "BRL")).unwrap();
        assert_eq!(s.outbox_len().unwrap(), queued + 1);

        // Nothing readable, in the file nor in the WAL being written.
        assert!(path.with_file_name("portfolio.db-wal").exists());
        for f in files(dir.path()) {
            assert!(!holds(&dir.path().join(&f), SECRET), "{f}");
        }
        let copy = dir.path().join("copy.db");
        s.copy_to(&copy).unwrap();
        assert!(!holds(&copy, SECRET));
        assert_eq!(
            names(&Store::open_with_key(&copy, Some(&key)).unwrap()).len(),
            before.len() + 1
        );
        drop(s);
        fs::remove_file(&copy).unwrap();
        assert_eq!(files(dir.path()), ["portfolio.db"]);
        assert_eq!(file_state(&path).unwrap(), FileState::Encrypted);

        // Only its key opens it, and trying doesn't change the file.
        let bytes = fs::read(&path).unwrap();
        let other = Key::random().unwrap();
        for k in [None, Some(&other)] {
            assert!(matches!(
                Store::open_with_key(&path, k),
                Err(StoreError::WrongKey)
            ));
        }
        assert!(Store::open(&path).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);

        let mut s = Store::open_with_key(&path, Some(&key)).unwrap();
        convert(&mut s, &path, None).unwrap();
        assert_eq!(names(&s).len(), before.len() + 1);
        drop(s);
        assert_eq!(file_state(&path).unwrap(), FileState::Plain);
        assert_eq!(files(dir.path()), ["portfolio.db"]);
        assert_eq!(names(&Store::open(&path).unwrap()).len(), before.len() + 1);
    }

    /// Tables with what the user typed or classified, present since v2.
    const USER_TABLES: [&str; 6] = [
        "wallets",
        "assets",
        "transactions",
        "defi_accounts",
        "defi_events",
        "borrow_rounds",
    ];

    /// Every row of the user's tables that `conn` has, as text.
    fn user_rows(conn: &Connection) -> Vec<String> {
        let mut all = vec![];
        for table in USER_TABLES {
            let Ok(mut st) = conn.prepare(&format!("SELECT * FROM {table}")) else {
                continue;
            };
            let n = st.column_count();
            let mut rows = st.query([]).unwrap();
            while let Some(r) = rows.next().unwrap() {
                let values: Vec<_> = (0..n).map(|i| r.get_ref(i).unwrap()).collect();
                all.push(format!("{table} {values:?}"));
            }
        }
        all
    }

    /// What updating the app does to an existing database: opens as it is, then can be encrypted
    /// and decrypted, always with the same data. Returns how many rows it had.
    fn updates_smoothly(path: &Path) -> usize {
        let before = {
            let conn = Connection::open(path).unwrap();
            user_rows(&conn)
        };
        let mut s = Store::open(path).unwrap();
        assert_eq!(s.schema_version().unwrap(), crate::SCHEMA_VERSION);
        assert!(user_rows(&s.conn) == before, "changed when opened");
        assert_eq!(file_state(path).unwrap(), FileState::Plain, "still plain");
        let key = Key::random().unwrap();
        convert(&mut s, path, Some(&key)).unwrap();
        assert!(user_rows(&s.conn) == before, "changed when encrypted");
        drop(s);
        let mut s = Store::open_with_key(path, Some(&key)).unwrap();
        // The records still read as what they are.
        s.wallets().unwrap();
        s.transactions().unwrap();
        s.settings().unwrap();
        for a in s.defi_accounts().unwrap() {
            s.defi_events(&a.id).unwrap();
        }
        convert(&mut s, path, None).unwrap();
        assert!(user_rows(&s.conn) == before, "changed when decrypted");
        before.len()
    }

    #[test]
    fn databases_of_every_past_version_update_without_losing_anything() {
        for version in 1..=crate::MIGRATIONS.len() {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("portfolio.db");
            {
                let conn = Connection::open(&path).unwrap();
                conn.execute_batch("PRAGMA journal_mode = WAL;").unwrap();
                for sql in &crate::MIGRATIONS[..version] {
                    conn.execute_batch(sql).unwrap();
                }
                conn.pragma_update(None, "user_version", version as u32)
                    .unwrap();
                for i in 0..30 {
                    let w = Wallet::new(format!("Carteira {i} ção ₿"), "#fff");
                    conn.execute(
                        "INSERT INTO wallets (id, ord, data) VALUES (?1, ?2, ?3)",
                        rusqlite::params![w.id, 30 - i, serde_json::to_string(&w).unwrap()],
                    )
                    .unwrap();
                }
            }
            assert_eq!(updates_smoothly(&path), 30, "from v{version}");
        }
    }

    /// Real databases, copied beforehand to a folder of their own (they are converted in place):
    /// `URUTAU_MIGRATE_DIR=… cargo test -p portfolio-store real_databases -- --ignored --nocapture`
    #[test]
    #[ignore = "needs copies of real databases"]
    fn real_databases_update_without_losing_anything() {
        let dir = std::env::var("URUTAU_MIGRATE_DIR").expect("URUTAU_MIGRATE_DIR");
        for name in files(Path::new(&dir)).iter().filter(|n| n.ends_with(".db")) {
            let t = std::time::Instant::now();
            let rows = updates_smoothly(&Path::new(&dir).join(name));
            println!("{name}: {rows} rows kept, {:?}", t.elapsed());
        }
    }

    #[test]
    fn a_missing_file_is_never_created_when_a_key_is_expected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        assert_eq!(file_state(&path).unwrap(), FileState::Missing);
        let key = Key::random().unwrap();
        assert!(Store::open_with_key(&path, Some(&key)).is_err());
        assert!(!path.exists());
    }

    #[test]
    fn a_copy_that_differs_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let a = filled(&dir.path().join("a.db"));
        a.copy_to(&dir.path().join("b.db")).unwrap();
        let b = Store::open(&dir.path().join("b.db")).unwrap();
        verify(&a.conn, &b.conn, false).unwrap();
        // One value changed, with the same number of rows.
        b.conn
            .execute(
                "UPDATE wallets SET data = replace(data, 'BRL', 'USD') WHERE rowid = 7",
                [],
            )
            .unwrap();
        assert!(matches!(
            verify(&a.conn, &b.conn, false),
            Err(StoreError::Mismatch(_))
        ));
        b.conn
            .execute("DELETE FROM wallets WHERE rowid = 7", [])
            .unwrap();
        assert!(matches!(
            verify(&a.conn, &b.conn, false),
            Err(StoreError::Mismatch(_))
        ));
        b.conn.execute_batch("CREATE TABLE extra (x)").unwrap();
        assert!(matches!(
            verify(&a.conn, &b.conn, false),
            Err(StoreError::Mismatch(_))
        ));
    }

    #[test]
    fn a_failed_switch_keeps_the_current_database_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        let new = sibling(&path, ".new");
        let mut s = filled(&path);
        let (key, other) = (Key::random().unwrap(), Key::random().unwrap());

        // The new file doesn't open with the key it should.
        s.export_to(&new, Some(&key)).unwrap();
        assert!(s.replace_with(&path, &new, Some(&other)).is_err());
        assert_eq!(names(&s).len(), 50);
        assert!(!s.is_encrypted());

        // No new file at all.
        fs::remove_file(&new).unwrap();
        assert!(s.replace_with(&path, &new, Some(&key)).is_err());
        s.upsert_wallet(&Wallet::new("depois", "BRL")).unwrap();
        drop(s);
        assert_eq!(names(&Store::open(&path).unwrap()).len(), 51);
    }

    /// A failure after the current file was already moved away.
    #[cfg(unix)]
    #[test]
    fn a_switch_that_fails_halfway_is_undone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        let mut s = filled(&path);
        let key = Key::random().unwrap();
        // The new file lives in a folder that lets it be written but not moved out.
        let locked = dir.path().join("locked");
        fs::create_dir(&locked).unwrap();
        let new = locked.join("n.db");
        s.export_to(&new, Some(&key)).unwrap();
        // Opening in WAL mode needs to create files there, so they are made beforehand.
        let keep = Store::open_with_key(&new, Some(&key)).unwrap();
        keep.set_kv("x", &1).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).unwrap();
        let result = s.replace_with(&path, &new, Some(&key));
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(result.is_err());
        assert_eq!(names(&s).len(), 50);
        assert!(!s.is_encrypted());
        assert!(!sibling(&path, ".old").exists());
        s.upsert_wallet(&Wallet::new("depois", "BRL")).unwrap();
    }

    #[test]
    fn a_crash_at_any_point_of_the_switch_leaves_a_good_database() {
        let key = Key::random().unwrap();
        let setup = || {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("portfolio.db");
            let s = filled(&path);
            let new = sibling(&path, ".new");
            s.export_to(&new, Some(&key)).unwrap();
            Store::open_with_key(&new, Some(&key))
                .unwrap()
                .set_kv(REPLACED, &true)
                .unwrap();
            drop(s);
            (dir, path, new)
        };
        // Before the switch, or while the copy was being written.
        let (dir, path, _) = setup();
        recover(&path).unwrap();
        assert_eq!(names(&Store::open(&path).unwrap()).len(), 50);
        assert_eq!(files(dir.path()), ["portfolio.db"]);

        // Between the two renames.
        let (dir, path, _) = setup();
        rename_with_wal(&path, &sibling(&path, ".old")).unwrap();
        recover(&path).unwrap();
        assert_eq!(names(&Store::open(&path).unwrap()).len(), 50);
        assert_eq!(files(dir.path()), ["portfolio.db"]);

        // After the switch, before deleting the replaced file.
        let (dir, path, new) = setup();
        rename_with_wal(&path, &sibling(&path, ".old")).unwrap();
        fs::rename(&new, &path).unwrap();
        recover(&path).unwrap();
        let s = Store::open_with_key(&path, Some(&key)).unwrap();
        discard_replaced(&s, &path).unwrap();
        assert_eq!(names(&s).len(), 50);
        drop(s);
        assert_eq!(files(dir.path()), ["portfolio.db"]);
    }

    #[test]
    fn an_old_file_is_kept_when_the_database_is_not_its_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        drop(filled(&sibling(&path, ".old")));
        let mut empty = Store::open(&path).unwrap();
        discard_replaced(&empty, &path).unwrap();
        assert!(sibling(&path, ".old").exists());
        // Nor is it overwritten by a later conversion.
        let key = Key::random().unwrap();
        assert!(convert(&mut empty, &path, Some(&key)).is_err());
        assert_eq!(
            names(&Store::open(&sibling(&path, ".old")).unwrap()).len(),
            50
        );
    }

    #[test]
    fn writes_still_in_the_wal_survive_an_interrupted_switch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("portfolio.db");
        let s = filled(&path);
        // As a crash leaves it: main file and WAL copied while open.
        let crashed = dir.path().join("crashed.db");
        let old = sibling(&crashed, ".old");
        fs::copy(&path, &old).unwrap();
        fs::copy(sibling(&path, "-wal"), sibling(&old, "-wal")).unwrap();
        recover(&crashed).unwrap();
        assert_eq!(names(&Store::open(&crashed).unwrap()), names(&s));
    }
}
