//! Linking a device that only reads (the web app on a phone or in any browser).
//!
//! The computer makes a one-time **code**, shown as a QR or typed, and derives from it an
//! identifier and a key (HKDF). The service receives the hash of the identifier and, sealed by the
//! key, what the device needs: the account, the data key and an access that only reads. The device
//! asks with the identifier, once, and opens the answer with the key. The service never sees the
//! code, and the device never sees the master key or the recovery key: it can't write, delete the
//! account nor link other devices, and it is removed without touching the others.

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::crypto::{open, seal, Key, Keys, KEY_LEN};
use crate::recovery::{self, Kind};
use crate::{SyncError, SyncResult};

const VERSION: u32 = 1;

/// What the linked device keeps.
#[derive(Debug, Clone)]
pub struct Grant {
    pub account: String,
    pub data_key: Key,
    /// Sent as `Authorization: Urutau-Read <access>`.
    pub access: String,
}

/// What the service receives.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewReader {
    pub token_hash: String,
    pub link_hash: String,
    /// Base64.
    pub sealed: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wire {
    v: u32,
    account: String,
    data_key: String,
    access: String,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hash(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

/// The identifier the service looks for and the key it never sees.
fn derive(code: &str) -> (String, Key) {
    let hk = Hkdf::<Sha256>::new(Some(b"urutau-link"), code.as_bytes());
    let (mut id, mut key) = ([0u8; 16], [0u8; KEY_LEN]);
    hk.expand(b"urutau-link/id/v1", &mut id)
        .expect("16 bytes is a valid HKDF length");
    hk.expand(b"urutau-link/key/v1", &mut key)
        .expect("32 bytes is a valid HKDF length");
    (hex(&id), Key::from_bytes(key))
}

fn aad(id: &str) -> Vec<u8> {
    format!("urutau-link/v{VERSION}|{id}").into_bytes()
}

/// A new code, to show, and what goes to the service.
pub fn create(account: &str, keys: &Keys) -> SyncResult<(String, NewReader)> {
    let code = recovery::generate_for(Kind::Link)?;
    let access = hex(Key::random()?.bytes());
    let (id, key) = derive(&code);
    let plain = serde_json::to_vec(&Wire {
        v: VERSION,
        account: account.into(),
        data_key: B64.encode(keys.data.bytes()),
        access: access.clone(),
    })?;
    let reader = NewReader {
        token_hash: hash(&access),
        link_hash: hash(&id),
        sealed: B64.encode(seal(&key, &plain, &aad(&id))?),
    };
    Ok((code, reader))
}

/// The identifier to ask the service with, from the code as read or typed.
pub fn link_id(code: &str) -> SyncResult<String> {
    Ok(derive(&recovery::parse_for(Kind::Link, code)?).0)
}

/// Opens what the service answered.
pub fn accept(code: &str, sealed: &str) -> SyncResult<Grant> {
    let (id, key) = derive(&recovery::parse_for(Kind::Link, code)?);
    let sealed = B64.decode(sealed).map_err(|_| SyncError::Decrypt)?;
    let w: Wire = serde_json::from_slice(&open(&key, &sealed, &aad(&id))?)?;
    if w.v != VERSION {
        return Err(SyncError::Version(w.v));
    }
    let data_key: [u8; KEY_LEN] = B64
        .decode(w.data_key)
        .ok()
        .and_then(|k| k.try_into().ok())
        .ok_or(SyncError::Decrypt)?;
    Ok(Grant {
        account: w.account,
        data_key: Key::from_bytes(data_key),
        access: w.access,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_gets_the_data_key_and_an_access_but_not_the_owners() {
        let keys = Keys::derive(&Key::random().unwrap());
        let (code, sent) = create("1234567890123456", &keys).unwrap();
        assert!(code.starts_with("URUTAU-LINK-"), "{code}");
        let typed = code.to_lowercase().replace('-', " ");
        assert_eq!(hash(&link_id(&typed).unwrap()), sent.link_hash);
        let g = accept(&typed, &sent.sealed).unwrap();
        assert_eq!(g.account, "1234567890123456");
        assert_eq!(g.data_key.bytes(), keys.data.bytes());
        assert_eq!(hash(&g.access), sent.token_hash);
        assert_ne!(g.access, keys.auth_token());

        // Nothing the service holds opens it: not the identifier, not another code.
        let (other, _) = create("1234567890123456", &keys).unwrap();
        assert!(matches!(
            accept(&other, &sent.sealed),
            Err(SyncError::Decrypt)
        ));
        let text = serde_json::to_string(&sent).unwrap();
        for secret in [&code, &g.access, &link_id(&code).unwrap()] {
            assert!(!text.contains(secret.as_str()));
        }
    }

    #[test]
    fn a_recovery_key_is_not_a_link_code() {
        let key = recovery::generate().unwrap();
        assert!(matches!(link_id(&key), Err(SyncError::RecoveryKeyKind)));
        let (code, _) = create("1", &Keys::derive(&Key::random().unwrap())).unwrap();
        assert!(matches!(
            recovery::parse(&code),
            Err(SyncError::RecoveryKeyKind)
        ));
    }
}
