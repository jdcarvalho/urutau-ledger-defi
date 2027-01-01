//! Urutau Sync engine.
//!
//! Every change to a synced record becomes an [`Op`] stamped with a hybrid logical clock
//! ([`Hlc`]). Devices exchange ops in encrypted [`batch`]es through a [`transport`] (a shared
//! folder for free, or the hosted service), and each device applies them with a per-record
//! last-writer-wins rule ([`merge`]), so all devices converge to the same state whatever the order
//! the ops arrive in. Nothing here reads or writes the app database: the store integration feeds
//! ops in and applies the winners.

pub mod batch;
pub mod crypto;
pub mod db_key;
pub mod engine;
pub mod hlc;
pub mod link;
pub mod merge;
pub mod op;
pub mod recovery;
pub mod transport;

pub use engine::{Pulled, Session};
pub use hlc::{Clock, Hlc};
pub use op::{Entity, Op, UnknownOp};

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("clock: {0}")]
    Clock(String),
    #[error("wrong recovery key or corrupted key file")]
    WrongPassphrase,
    #[error("batch could not be decrypted (wrong key, tampered or out of place)")]
    Decrypt,
    #[error("unsupported format version {0}")]
    Version(u32),
    #[error("the recovery key has {0} characters, it needs {n}", n = crate::recovery::LEN)]
    RecoveryKeyLength(usize),
    /// 1-based position of a character that is not in the key's alphabet.
    #[error("character {0} of the recovery key is not valid")]
    RecoveryKeyChar(usize),
    /// The check characters don't match: a typo somewhere.
    #[error("the recovery key has a typo")]
    RecoveryKeyTypo,
    /// A database key where the Urutau Sync key goes, or the other way around.
    #[error("this recovery key is for something else")]
    RecoveryKeyKind,
    #[error("invalid data: {0}")]
    Invalid(String),
    /// Creating a sync where one already exists (key file present, account number taken).
    #[error("a sync already exists here")]
    Exists,
    /// Joining where there is no sync (no key file, unknown account).
    #[error("no sync here")]
    NotFound,
    /// The service refused the auth key.
    #[error("not authorized")]
    Unauthorized,
    /// The account has no active subscription.
    #[error("subscription not active")]
    Inactive,
    #[error("network: {0}")]
    Network(String),
    #[error("server answered {0}: {1}")]
    Server(u16, String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
}

pub type SyncResult<T> = Result<T, SyncError>;
