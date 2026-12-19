//! Pure domain and calculations: no I/O, fully unit-tested.

pub mod api;
pub mod cost;
pub mod currency;
pub mod defi;
pub mod error;
pub mod model;
pub mod portfolio;
pub mod quote;
pub mod rebalance;
pub mod settings;
pub mod tax_br;
pub mod update;

pub use error::{CoreError, CoreResult};
