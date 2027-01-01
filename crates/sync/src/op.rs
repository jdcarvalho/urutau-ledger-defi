//! A change to one synced record. `data: None` is a tombstone: the record was deleted.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Hlc;

/// What can be synced. Caches the app can rebuild (prices, catalog, Aave snapshots) are not here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Entity {
    Wallet,
    Asset,
    Transaction,
    DefiAccount,
    BorrowRound,
    RebalanceState,
    /// Keyed by the setting name; only settings on the synced list (chart indicators).
    Setting,
    /// What the user decided about an event read from Aave (classification, notes, wallets…),
    /// keyed by the event id, the same on every device. The event itself is a [`Self::DefiHistory`].
    DefiClassification,
    /// An event read from Aave, without the user's decisions, keyed by the event id. Saves a
    /// device that only reads (the web app) from going through the whole history on its own.
    DefiHistory,
    /// A wallet entry derived from an Aave event. For devices that only read: the ones that
    /// edit derive their own and ignore these.
    DefiEntry,
    /// An event entered by hand (adjustment): no device can read it from Aave, so it travels whole.
    DefiEvent,
    /// Something drawn on a coin's chart.
    ChartDrawing,
}

/// An op of a kind this version of the app doesn't know: kept until an update does.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UnknownOp {
    pub entity: String,
    pub id: String,
    pub hlc: Hlc,
    #[serde(default)]
    pub data: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Op {
    pub entity: Entity,
    pub id: String,
    pub hlc: Hlc,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Op {
    pub fn put(entity: Entity, id: impl Into<String>, hlc: Hlc, data: Value) -> Self {
        Op {
            entity,
            id: id.into(),
            hlc,
            data: Some(data),
        }
    }

    pub fn delete(entity: Entity, id: impl Into<String>, hlc: Hlc) -> Self {
        Op {
            entity,
            id: id.into(),
            hlc,
            data: None,
        }
    }

    pub fn is_delete(&self) -> bool {
        self.data.is_none()
    }

    pub fn key(&self) -> (Entity, &str) {
        (self.entity, &self.id)
    }
}
