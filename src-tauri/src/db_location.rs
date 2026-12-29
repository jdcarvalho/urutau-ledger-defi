//! Where the SQLite database lives. By default in the app data folder; the user can move it
//! (Preferences) and the choice is kept in a small file next to the default location, since the
//! database itself can't say where it is.

use std::fs;
use std::path::{Path, PathBuf};

use portfolio_store::{recover, Store};
use serde::{Deserialize, Serialize};

pub const DB_FILE: &str = "portfolio.db";
const CONFIG_FILE: &str = "db-location.json";

#[derive(Serialize, Deserialize)]
struct Config {
    path: PathBuf,
}

pub fn default_path(data_dir: &Path) -> PathBuf {
    data_dir.join(DB_FILE)
}

/// Database to open: the moved one when configured and present; otherwise the default.
/// The second value is the configured path that was missing (e.g. an unplugged drive).
pub fn resolve(data_dir: &Path) -> (PathBuf, Option<PathBuf>) {
    let configured = fs::read_to_string(data_dir.join(CONFIG_FILE))
        .ok()
        .and_then(|s| serde_json::from_str::<Config>(&s).ok())
        .map(|c| c.path);
    // First of all: a replacement interrupted halfway may have left the database under another
    // name, and it must not look like a missing one.
    for p in configured.iter().chain([&default_path(data_dir)]) {
        if let Err(e) = recover(p) {
            eprintln!("recover {}: {e}", p.display());
        }
    }
    match configured {
        Some(p) if p.exists() => (p, None),
        Some(p) => (default_path(data_dir), Some(p)),
        None => (default_path(data_dir), None),
    }
}

/// Remembers the database location; the default location needs no config.
pub fn remember(data_dir: &Path, db: &Path) -> std::io::Result<()> {
    let file = data_dir.join(CONFIG_FILE);
    if db == default_path(data_dir) {
        return match fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let json =
        serde_json::to_string_pretty(&Config { path: db.into() }).map_err(std::io::Error::other)?;
    // Write then rename, so a crash never leaves a half-written config.
    let tmp = data_dir.join(format!("{CONFIG_FILE}.tmp"));
    fs::write(&tmp, json)?;
    fs::rename(tmp, file)
}

/// A copy of `backup` beside the database, out of reach of the backups' clean-up.
pub fn hold(backup: &Path, db: &Path) -> std::io::Result<PathBuf> {
    let copy = portfolio_store::sibling(db, ".backup");
    fs::copy(backup, &copy)?;
    Ok(copy)
}

/// Key file of a database opened by password, beside it.
pub fn key_file(db: &Path) -> PathBuf {
    portfolio_store::sibling(db, ".key")
}

/// Removes a database file and its WAL companions.
pub fn remove_db_files(db: &Path) {
    for suffix in ["", "-wal", "-shm"] {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        let _ = fs::remove_file(PathBuf::from(p));
    }
}

/// Moves the open database (`store`, at `current`) into `dir`: a consistent copy is written,
/// opened and remembered; then `store` becomes the new one and the old files are removed.
/// Nothing changes if a step fails. Errors are (code, message).
pub fn move_to(
    store: &mut Store,
    current: &Path,
    dir: &Path,
    data_dir: &Path,
) -> Result<PathBuf, (&'static str, String)> {
    if !dir.is_dir() {
        return Err(("db.invalid_folder", dir.to_string_lossy().into()));
    }
    let target = dir.join(DB_FILE);
    let same_dir = match (dir.canonicalize(), current.parent().map(Path::canonicalize)) {
        (Ok(a), Some(Ok(b))) => a == b,
        _ => false,
    };
    if same_dir {
        return Err(("db.same_location", target.to_string_lossy().into()));
    }
    if target.exists() {
        return Err(("db.target_exists", target.to_string_lossy().into()));
    }
    store
        .copy_to(&target)
        .map_err(|e| ("db.copy_failed", e.to_string()))?;
    // The password's key file goes along. One already there belongs to no database.
    let (old_key, new_key) = (key_file(current), key_file(&target));
    let _ = fs::remove_file(&new_key);
    if old_key.exists() {
        if let Err(e) = fs::copy(&old_key, &new_key) {
            remove_db_files(&target);
            let _ = fs::remove_file(&new_key);
            return Err(("db.copy_failed", e.to_string()));
        }
    }
    let new_store =
        match Store::open_with_key(&target, store.key()).and_then(|s| s.settings().map(|_| s)) {
            Ok(s) => s,
            Err(e) => {
                remove_db_files(&target);
                let _ = fs::remove_file(&new_key);
                return Err(("db.copy_failed", e.to_string()));
            }
        };
    if let Err(e) = remember(data_dir, &target) {
        drop(new_store);
        remove_db_files(&target);
        let _ = fs::remove_file(&new_key);
        return Err(("db.config_failed", e.to_string()));
    }
    *store = new_store;
    remove_db_files(current);
    let _ = fs::remove_file(&old_key);
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_and_falls_back_when_missing() {
        let dir = std::env::temp_dir().join(format!("dbloc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert_eq!(resolve(&dir), (default_path(&dir), None));

        let moved = dir.join("elsewhere.db");
        fs::write(&moved, b"x").unwrap();
        remember(&dir, &moved).unwrap();
        assert_eq!(resolve(&dir), (moved.clone(), None));

        fs::remove_file(&moved).unwrap();
        assert_eq!(resolve(&dir), (default_path(&dir), Some(moved)));

        remember(&dir, &default_path(&dir)).unwrap();
        assert!(!dir.join(CONFIG_FILE).exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_database_left_under_another_name_is_not_a_missing_one() {
        let dir = tempfile::tempdir().unwrap();
        let (data, other) = (dir.path().join("data"), dir.path().join("other"));
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&other).unwrap();
        let moved = other.join(DB_FILE);
        remember(&data, &moved).unwrap();
        fs::write(other.join("portfolio.db.old"), b"x").unwrap();
        assert_eq!(resolve(&data), (moved.clone(), None));
        assert!(moved.exists());
    }

    #[test]
    fn moves_an_encrypted_database_with_its_key_file() {
        let dir = tempfile::tempdir().unwrap();
        let (data, other) = (dir.path().join("data"), dir.path().join("other"));
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&other).unwrap();
        let current = default_path(&data);
        let mut store = Store::open(&current).unwrap();
        store.set_kv("marker", &"42".to_string()).unwrap();
        let key = portfolio_sync::crypto::Key::random().unwrap();
        let new = portfolio_store::sibling(&current, ".new");
        store.export_to(&new, Some(&key)).unwrap();
        store.replace_with(&current, &new, Some(&key)).unwrap();
        fs::write(key_file(&current), b"wrapped").unwrap();

        let target = move_to(&mut store, &current, &other, &data).unwrap();
        assert!(store.is_encrypted());
        assert_eq!(fs::read(key_file(&target)).unwrap(), b"wrapped");
        assert!(!key_file(&current).exists() && !current.exists());
        drop(store);
        let again = Store::open_with_key(&target, Some(&key)).unwrap();
        assert_eq!(
            again.get_kv::<String>("marker").unwrap().as_deref(),
            Some("42")
        );
    }

    #[test]
    fn moves_the_database_and_keeps_the_data() {
        let base = std::env::temp_dir().join(format!("dbmove-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (data, other) = (base.join("data"), base.join("other"));
        fs::create_dir_all(&data).unwrap();
        fs::create_dir_all(&other).unwrap();
        let current = default_path(&data);
        let mut store = Store::open(&current).unwrap();
        store.set_kv("marker", &"42".to_string()).unwrap();

        // Refused: missing folder, same folder. Nothing moves.
        let e = move_to(&mut store, &current, &base.join("nope"), &data).unwrap_err();
        assert_eq!(e.0, "db.invalid_folder");
        let e = move_to(&mut store, &current, &data, &data).unwrap_err();
        assert_eq!(e.0, "db.same_location");

        let target = move_to(&mut store, &current, &other, &data).unwrap();
        assert_eq!(target, other.join(DB_FILE));
        assert!(target.exists() && !current.exists());
        assert_eq!(
            store.get_kv::<String>("marker").unwrap().as_deref(),
            Some("42")
        );
        assert_eq!(resolve(&data), (target.clone(), None));
        // Writes go to the new file.
        store.set_kv("after", &"1".to_string()).unwrap();
        drop(store);
        let reopened = Store::open(&target).unwrap();
        assert_eq!(
            reopened.get_kv::<String>("after").unwrap().as_deref(),
            Some("1")
        );

        // And back to the default: the config goes away.
        let mut store = reopened;
        let back = move_to(&mut store, &target, &data, &data).unwrap();
        assert_eq!(back, current);
        assert_eq!(resolve(&data), (current.clone(), None));
        drop(store);
        fs::remove_dir_all(&base).unwrap();
    }
}
