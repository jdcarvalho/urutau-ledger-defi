//! A batch: the ops one device sends at once, encrypted with the data key. The additional data
//! binds it to its scope (the account, or the folder), device and sequence number, so a batch
//! copied to another place, another device's log or another position fails to open.

use serde::{Deserialize, Serialize};

use crate::crypto::{open, seal, Keys};
use crate::{Op, SyncError, SyncResult};

pub const BATCH_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    pub v: u32,
    pub device: String,
    pub seq: u64,
    pub ops: Vec<Op>,
}

fn aad(scope: &str, device: &str, seq: u64) -> Vec<u8> {
    format!("urutau-sync/batch/v{BATCH_VERSION}|{scope}|{device}|{seq}").into_bytes()
}

pub fn seal_batch(keys: &Keys, scope: &str, batch: &Batch) -> SyncResult<Vec<u8>> {
    let plain = serde_json::to_vec(batch)?;
    seal(&keys.data, &plain, &aad(scope, &batch.device, batch.seq))
}

pub fn open_batch(
    keys: &Keys,
    scope: &str,
    device: &str,
    seq: u64,
    sealed: &[u8],
) -> SyncResult<Batch> {
    let plain = open(&keys.data, sealed, &aad(scope, device, seq))?;
    let b: Batch = serde_json::from_slice(&plain)?;
    if b.v != BATCH_VERSION {
        return Err(SyncError::Version(b.v));
    }
    if b.device != device || b.seq != seq {
        return Err(SyncError::Decrypt);
    }
    Ok(b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::Key;
    use crate::{Entity, Hlc};
    use serde_json::json;

    #[test]
    fn a_batch_opens_only_in_its_own_place() {
        let keys = Keys::derive(&Key::random().unwrap());
        let hlc = Hlc {
            ms: 1,
            counter: 0,
            device: "a".into(),
        };
        let b = Batch {
            v: BATCH_VERSION,
            device: "a".into(),
            seq: 3,
            ops: vec![Op::put(Entity::Wallet, "w", hlc, json!({"n": 1}))],
        };
        let sealed = seal_batch(&keys, "folder", &b).unwrap();
        assert_eq!(open_batch(&keys, "folder", "a", 3, &sealed).unwrap(), b);
        assert!(open_batch(&keys, "folder", "a", 4, &sealed).is_err());
        assert!(open_batch(&keys, "folder", "b", 3, &sealed).is_err());
        assert!(open_batch(&keys, "1234567890123456", "a", 3, &sealed).is_err());
    }
}
