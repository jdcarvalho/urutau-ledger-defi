//! Keys and encryption.
//!
//! - The **master key** is 32 random bytes made once, on the first device.
//! - It is stored only wrapped (encrypted) by a key derived from the **recovery phrase** with
//!   Argon2id, in a [`KeyFile`] that can sit in the shared folder or on the server: without the
//!   phrase it is useless.
//! - From the master key, HKDF-SHA256 derives the **data key**, which encrypts every batch with
//!   XChaCha20-Poly1305, and the **auth key**, which the hosted service checks (it stores only a
//!   hash of it). Knowing an account number is not enough to read or erase anything.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::{SyncError, SyncResult};

pub const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const KEYFILE_VERSION: u32 = 1;
const PHRASE_AAD: &[u8] = b"urutau-sync/keyfile/v1";
const PASSWORD_AAD: &[u8] = b"urutau-db/keyfile/v1";
/// Shortest password accepted for the local database.
pub const MIN_PASSWORD: usize = 8;

#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct Key([u8; KEY_LEN]);

impl Key {
    pub fn random() -> SyncResult<Self> {
        let mut k = [0u8; KEY_LEN];
        fill_random(&mut k)?;
        Ok(Key(k))
    }

    pub fn bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }

    /// A key kept by the device (e.g. in the OS vault), to resume without the phrase.
    pub fn from_bytes(bytes: [u8; KEY_LEN]) -> Self {
        Key(bytes)
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(…)")
    }
}

fn fill_random(buf: &mut [u8]) -> SyncResult<()> {
    getrandom::getrandom(buf).map_err(|e| SyncError::Invalid(format!("random: {e}")))
}

/// Argon2id cost. Stored in the key file, so it can be raised later without breaking old files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub m_kib: u32,
    pub t: u32,
    pub p: u32,
}

impl Default for KdfParams {
    /// 64 MiB, 3 passes: about half a second on a recent laptop, once per device setup.
    fn default() -> Self {
        KdfParams {
            m_kib: 64 * 1024,
            t: 3,
            p: 1,
        }
    }
}

impl KdfParams {
    /// Cheap parameters for tests only.
    pub fn insecure_for_tests() -> Self {
        KdfParams {
            m_kib: 8,
            t: 1,
            p: 1,
        }
    }
}

/// The wrapped master key, safe to store next to the encrypted data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyFile {
    pub v: u32,
    pub kdf: KdfParams,
    pub salt: String,
    pub nonce: String,
    pub wrapped: String,
}

fn stretch(secret: &[u8], salt: &[u8], kdf: KdfParams) -> SyncResult<Key> {
    let params = Params::new(kdf.m_kib, kdf.t, kdf.p, Some(KEY_LEN))
        .map_err(|e| SyncError::Invalid(format!("kdf params: {e}")))?;
    let mut out = [0u8; KEY_LEN];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret, salt, &mut out)
        .map_err(|e| SyncError::Invalid(format!("kdf: {e}")))?;
    Ok(Key(out))
}

/// Case and spacing do not matter when the phrase is typed again on another device.
fn normalize_phrase(phrase: &str) -> String {
    phrase
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl KeyFile {
    /// Wraps `master` with the recovery phrase.
    pub fn wrap(master: &Key, phrase: &str, kdf: KdfParams) -> SyncResult<Self> {
        if normalize_phrase(phrase).len() < 16 {
            return Err(SyncError::Invalid("recovery phrase too short".into()));
        }
        Self::wrap_with(master, normalize_phrase(phrase).as_bytes(), PHRASE_AAD, kdf)
    }

    /// Wraps the key of the local database with a password, taken exactly as typed.
    pub fn wrap_password(master: &Key, password: &str, kdf: KdfParams) -> SyncResult<Self> {
        if password.chars().count() < MIN_PASSWORD {
            return Err(SyncError::Invalid("password too short".into()));
        }
        Self::wrap_with(master, password.as_bytes(), PASSWORD_AAD, kdf)
    }

    fn wrap_with(master: &Key, secret: &[u8], aad: &[u8], kdf: KdfParams) -> SyncResult<Self> {
        let mut salt = [0u8; 16];
        fill_random(&mut salt)?;
        let wrap_key = stretch(secret, &salt, kdf)?;
        let sealed = seal(&wrap_key, master.bytes(), aad)?;
        let (nonce, wrapped) = sealed.split_at(NONCE_LEN);
        Ok(KeyFile {
            v: KEYFILE_VERSION,
            kdf,
            salt: B64.encode(salt),
            nonce: B64.encode(nonce),
            wrapped: B64.encode(wrapped),
        })
    }

    /// The master key, or [`SyncError::WrongPassphrase`].
    pub fn unwrap_key(&self, phrase: &str) -> SyncResult<Key> {
        self.unwrap_with(normalize_phrase(phrase).as_bytes(), PHRASE_AAD)
    }

    /// The database key, or [`SyncError::WrongPassphrase`].
    pub fn unwrap_password(&self, password: &str) -> SyncResult<Key> {
        self.unwrap_with(password.as_bytes(), PASSWORD_AAD)
    }

    fn unwrap_with(&self, secret: &[u8], aad: &[u8]) -> SyncResult<Key> {
        if self.v != KEYFILE_VERSION {
            return Err(SyncError::Version(self.v));
        }
        let dec = |s: &str| B64.decode(s).map_err(|_| SyncError::WrongPassphrase);
        let salt = dec(&self.salt)?;
        let mut sealed = dec(&self.nonce)?;
        sealed.extend(dec(&self.wrapped)?);
        let wrap_key = stretch(secret, &salt, self.kdf)?;
        let mut raw = open(&wrap_key, &sealed, aad).map_err(|_| SyncError::WrongPassphrase)?;
        let key: [u8; KEY_LEN] = raw
            .as_slice()
            .try_into()
            .map_err(|_| SyncError::WrongPassphrase)?;
        raw.zeroize();
        Ok(Key(key))
    }
}

/// Keys derived from the master key.
#[derive(Debug, Clone)]
pub struct Keys {
    pub data: Key,
    pub auth: Key,
}

impl Keys {
    pub fn derive(master: &Key) -> Self {
        let hk = Hkdf::<Sha256>::new(Some(b"urutau-sync"), master.bytes());
        let expand = |info: &[u8]| {
            let mut k = [0u8; KEY_LEN];
            hk.expand(info, &mut k)
                .expect("32 bytes is a valid HKDF length");
            Key(k)
        };
        Keys {
            data: expand(b"urutau-sync/data/v1"),
            auth: expand(b"urutau-sync/auth/v1"),
        }
    }

    /// What the device sends to the hosted service to prove it may write to the account.
    pub fn auth_token(&self) -> String {
        B64.encode(self.auth.bytes())
    }
}

/// `nonce || ciphertext`. `aad` binds the ciphertext to where it belongs (account, device,
/// sequence), so a batch moved or replayed elsewhere fails to open.
pub fn seal(key: &Key, plaintext: &[u8], aad: &[u8]) -> SyncResult<Vec<u8>> {
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut nonce)?;
    let ct = XChaCha20Poly1305::new(key.bytes().into())
        .encrypt(
            &XNonce::from(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| SyncError::Invalid("encrypt".into()))?;
    let mut out = nonce.to_vec();
    out.extend(ct);
    Ok(out)
}

pub fn open(key: &Key, sealed: &[u8], aad: &[u8]) -> SyncResult<Vec<u8>> {
    if sealed.len() < NONCE_LEN {
        return Err(SyncError::Decrypt);
    }
    let (nonce, ct) = sealed.split_at(NONCE_LEN);
    let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| SyncError::Decrypt)?;
    XChaCha20Poly1305::new(key.bytes().into())
        .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad })
        .map_err(|_| SyncError::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "urutau observa quieto no galho de noite";

    #[test]
    fn key_file_unwraps_with_the_phrase_ignoring_case_and_spacing() {
        let master = Key::random().unwrap();
        let kf = KeyFile::wrap(&master, PHRASE, KdfParams::insecure_for_tests()).unwrap();
        let json = serde_json::to_string(&kf).unwrap();
        let back: KeyFile = serde_json::from_str(&json).unwrap();
        let again = back
            .unwrap_key("  Urutau OBSERVA quieto no  galho de noite ")
            .unwrap();
        assert_eq!(again.bytes(), master.bytes());
    }

    #[test]
    fn wrong_phrase_or_tampered_file_is_refused() {
        let master = Key::random().unwrap();
        let mut kf = KeyFile::wrap(&master, PHRASE, KdfParams::insecure_for_tests()).unwrap();
        assert!(matches!(
            kf.unwrap_key("outra frase qualquer longa"),
            Err(SyncError::WrongPassphrase)
        ));
        kf.salt = B64.encode([0u8; 16]);
        assert!(matches!(
            kf.unwrap_key(PHRASE),
            Err(SyncError::WrongPassphrase)
        ));
    }

    #[test]
    fn short_phrases_are_refused() {
        let master = Key::random().unwrap();
        assert!(KeyFile::wrap(&master, "curta", KdfParams::insecure_for_tests()).is_err());
    }

    #[test]
    fn passwords_are_taken_exactly_as_typed() {
        let master = Key::random().unwrap();
        let kdf = KdfParams::insecure_for_tests();
        let kf = KeyFile::wrap_password(&master, "Senha  Boa", kdf).unwrap();
        assert_eq!(
            kf.unwrap_password("Senha  Boa").unwrap().bytes(),
            master.bytes()
        );
        for wrong in ["senha  boa", "Senha Boa", "Senha  Boa "] {
            assert!(matches!(
                kf.unwrap_password(wrong),
                Err(SyncError::WrongPassphrase)
            ));
        }
        assert!(KeyFile::wrap_password(&master, "curta", kdf).is_err());
    }

    #[test]
    fn derived_keys_are_stable_and_distinct() {
        let master = Key::random().unwrap();
        let a = Keys::derive(&master);
        let b = Keys::derive(&master);
        assert_eq!(a.data.bytes(), b.data.bytes());
        assert_eq!(a.auth_token(), b.auth_token());
        assert_ne!(a.data.bytes(), a.auth.bytes());
        assert_ne!(a.data.bytes(), master.bytes());
    }

    #[test]
    fn sealed_data_needs_the_same_key_and_aad() {
        let k = Key::random().unwrap();
        let sealed = seal(&k, b"segredo", b"conta:1/dev:a/0").unwrap();
        assert_eq!(open(&k, &sealed, b"conta:1/dev:a/0").unwrap(), b"segredo");
        assert!(open(&k, &sealed, b"conta:1/dev:a/1").is_err());
        assert!(open(&Key::random().unwrap(), &sealed, b"conta:1/dev:a/0").is_err());
        let mut bad = sealed.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(open(&k, &bad, b"conta:1/dev:a/0").is_err());
        assert!(open(&k, &sealed[..10], b"").is_err());
    }
}
