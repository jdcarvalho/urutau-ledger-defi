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
pub mod engine;
pub mod hlc;
pub mod merge;
pub mod op;
pub mod phrase;
pub mod transport;

pub use engine::Session;
pub use hlc::{Clock, Hlc};
pub use op::{Entity, Op};

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("clock: {0}")]
    Clock(String),
    #[error("wrong recovery phrase or corrupted key file")]
    WrongPassphrase,
    #[error("batch could not be decrypted (wrong key, tampered or out of place)")]
    Decrypt,
    #[error("unsupported format version {0}")]
    Version(u32),
    #[error("the recovery phrase has {0} words, it needs {n}", n = crate::phrase::WORDS)]
    PhraseLength(usize),
    /// 1-based position of a word that is not in the list.
    #[error("word {0} of the recovery phrase is not in the list")]
    PhraseWord(usize),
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
