//! Key of the encrypted local database (SQLCipher).
//!
//! There is one secret: a recovery key (`URUTAU-DB-…`, see [`recovery`](crate::recovery)) made by
//! the app. The 256-bit database key is derived from it, so the file plus the recovery key are
//! always enough to open the data, on any computer.

use hkdf::Hkdf;
use sha2::Sha256;
use zeroize::Zeroize;

use crate::crypto::{Key, KEY_LEN};
use crate::recovery::{self, Kind};
use crate::SyncResult;

/// A new random recovery key for a database, in its display form.
pub fn generate() -> SyncResult<String> {
    recovery::generate_for(Kind::Database)
}

/// The recovery key in its display form, from what the user typed.
pub fn parse(input: &str) -> SyncResult<String> {
    recovery::parse_for(Kind::Database, input)
}

/// The database key a recovery key stands for. The recovery key has 130 random bits, so a fast
/// derivation is enough.
pub fn derive(recovery_key: &str) -> SyncResult<Key> {
    let mut canonical = parse(recovery_key)?;
    let mut out = [0u8; KEY_LEN];
    Hkdf::<Sha256>::new(Some(b"urutau-db"), canonical.as_bytes())
        .expand(b"urutau-db/sqlcipher/v1", &mut out)
        .expect("32 bytes is a valid HKDF length");
    canonical.zeroize();
    let key = Key::from_bytes(out);
    out.zeroize();
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_recovery_key_always_gives_the_same_key() {
        let k = generate().unwrap();
        let typed = k.to_lowercase().replace('-', " ");
        assert_eq!(derive(&k).unwrap().bytes(), derive(&typed).unwrap().bytes());
        assert_ne!(
            derive(&k).unwrap().bytes(),
            derive(&generate().unwrap()).unwrap().bytes()
        );
    }

    /// Changing the derivation would lock everyone out: this value must never change.
    #[test]
    fn the_derivation_is_frozen() {
        let hex: String = derive(FROZEN_KEY)
            .unwrap()
            .bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(hex, FROZEN_HEX);
    }
    const FROZEN_KEY: &str = "URUTAU-DB-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMTJ";
    const FROZEN_HEX: &str = "68eaf2b34503abff88423cdb977a2117a4e3721f4cf684dda0566e926c0ce492";
}
