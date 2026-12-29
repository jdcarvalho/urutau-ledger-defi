//! API keys live in the OS vault: Keychain (macOS), Credential Manager (Windows),
//! Secret Service (Linux). Never in SQLite nor in the exported JSON.

const SERVICE: &str = "app.portfoliocrypto.desktop";

fn entry(provider: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(SERVICE, provider).ok()
}

pub fn get(provider: &str) -> Option<String> {
    entry(provider)?
        .get_password()
        .ok()
        .filter(|k| !k.is_empty())
}

/// Like [`get`], telling a key that isn't there (`None`) from a vault that can't be read or whose
/// access was denied (`Err`).
pub fn read(name: &str) -> Result<Option<String>, String> {
    match entry(name).ok_or("keyring unavailable")?.get_password() {
        Ok(k) => Ok(Some(k).filter(|k| !k.is_empty())),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn set(provider: &str, key: Option<&str>) -> Result<(), String> {
    let e = entry(provider).ok_or("keyring unavailable")?;
    match key.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => e.set_password(k).map_err(|e| e.to_string()),
        None => match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        },
    }
}

pub fn has(provider: &str) -> bool {
    get(provider).is_some()
}
