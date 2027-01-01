//! Where batches go: per device, an append-only list of sealed batches numbered from 0, plus the
//! key file. The app uses the Urutau Sync service ([`http`]); a plain folder ([`folder`]) exists
//! only to test the engine without a server.

#[cfg(any(test, feature = "folder"))]
pub mod folder;
#[cfg(feature = "http")]
pub mod http;
#[cfg(any(test, feature = "test-server"))]
pub mod test_server;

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

/// What [`Transport::read_since`] found.
#[derive(Debug, Default)]
pub struct Reading {
    pub batches: Vec<Envelope>,
    /// Goes up when the service erases the batches of a subscription long expired: whoever knew
    /// another one must read from the start and send everything again.
    pub generation: u64,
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
    fn read_since(&self, cursor: &Cursor) -> SyncResult<Reading>;
    /// The auth key derived from the master key, once the session has it. A transport that talks
    /// to a service sends it with every request; a folder ignores it.
    fn authenticate(&mut self, _auth_token: &str) {}
}

/// The scope of the batches of an account of the service.
pub fn account_scope(number: &str) -> String {
    format!("account:{number}")
}

/// Device ids end up in file names and URLs.
pub fn valid_device_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}
