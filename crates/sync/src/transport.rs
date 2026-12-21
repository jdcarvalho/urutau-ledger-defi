//! Where batches go. The engine does not care whether it is a folder synced by iCloud, Dropbox or
//! Syncthing, or the hosted service: both keep, per device, an append-only list of sealed batches
//! numbered from 0, plus the key file.

pub mod folder;

use std::collections::BTreeMap;

use crate::crypto::KeyFile;
use crate::SyncResult;

/// One sealed batch as stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Envelope {
    pub device: String,
    pub seq: u64,
    pub sealed: Vec<u8>,
}

/// Next sequence number to read from each device. A device missing here is read from 0.
pub type Cursor = BTreeMap<String, u64>;

pub trait Transport {
    /// Scope that every batch is bound to: the account number, or a fixed name for a folder.
    fn scope(&self) -> String;
    fn key_file(&self) -> SyncResult<Option<KeyFile>>;
    fn put_key_file(&mut self, kf: &KeyFile) -> SyncResult<()>;
    /// Sequence number the next batch of `device` must carry.
    fn next_seq(&self, device: &str) -> SyncResult<u64>;
    fn append(&mut self, env: &Envelope) -> SyncResult<()>;
    /// Every batch after the cursor, of every device, in order per device.
    fn read_since(&self, cursor: &Cursor) -> SyncResult<Vec<Envelope>>;
}

/// Device ids end up in file names and URLs.
pub fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
