//! Domain types shared by every crate and exported to TypeScript (`ui/src/bindings`).
//!
//! Financial values are always `Decimal` and serialize as decimal strings.

use chrono::{DateTime, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::error::{CoreError, CoreResult};

pub type Id = String;

pub fn new_id() -> Id {
    uuid::Uuid::new_v4().to_string()
}

/// Maximum number of decimal places kept for any quantity (ERC-20 tokens use 18).
pub const MAX_SCALE: u32 = 18;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Wallet {
    pub id: Id,
    pub name: String,
    pub color: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub exclude_from_total: bool,
    /// Target cash percentage (0–100). `None` disables rebalancing suggestions.
    #[serde(default)]
    #[ts(type = "string | null")]
    pub cash_target_pct: Option<Decimal>,
    /// Tolerance band in percentage points (default 3).
    #[serde(default = "default_band")]
    #[ts(type = "string")]
    pub rebalance_band_pct: Decimal,
    /// Assets of this wallet that count as cash. Stablecoins and fiat are added on creation.
    #[serde(default)]
    pub cash_asset_ids: Vec<Id>,
    #[serde(default)]
    pub order: i32,
    #[serde(default = "Utc::now")]
    pub created_at: DateTime<Utc>,
    /// "Missão Bitcoin": accumulate `target` BTC in this wallet, in milestones of `step`.
    /// `None` = disabled.
    #[serde(default)]
    pub btc_mission: Option<BtcMission>,
    /// Where the coins are held, for the Brazilian income tax report.
    #[serde(default)]
    pub tax_regime: TaxRegime,
}

/// Tax treatment of a wallet (Brazil): Brazilian exchange, foreign exchange (Law 14,754) or
/// self-custody, or left out of the report. How self-custody is taxed is the user's (accountant's) call.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS, Default,
)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TaxRegime {
    #[default]
    Unset,
    ExchangeBr,
    ExchangeForeign,
    SelfCustody,
    /// Left out of the tax report (e.g. someone else's coins tracked in the app).
    Ignored,
}

impl TaxRegime {
    pub fn is_unset(&self) -> bool {
        *self == TaxRegime::Unset
    }
}

/// Goal of accumulating BTC in a wallet, shown as a progress bar with milestones.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BtcMission {
    /// Target in BTC (suggested: 1).
    #[ts(type = "string")]
    pub target: Decimal,
    /// Milestone size in BTC (default 0.1).
    #[ts(type = "string")]
    pub step: Decimal,
}

impl Default for BtcMission {
    fn default() -> Self {
        BtcMission {
            target: Decimal::ONE,
            step: Decimal::new(1, 1),
        }
    }
}

/// Max milestones drawn on the bar (keeps the step sensible).
pub const MAX_MISSION_MILESTONES: u32 = 100;

fn default_band() -> Decimal {
    Decimal::from(3)
}

impl Wallet {
    pub fn new(name: impl Into<String>, color: impl Into<String>) -> Self {
        Wallet {
            id: new_id(),
            name: name.into(),
            color: color.into(),
            icon: None,
            description: None,
            archived: false,
            exclude_from_total: false,
            cash_target_pct: None,
            rebalance_band_pct: default_band(),
            cash_asset_ids: vec![],
            order: 0,
            created_at: Utc::now(),
            btc_mission: None,
            tax_regime: TaxRegime::Unset,
        }
    }

    pub fn validate(&self) -> CoreResult<()> {
        if self.name.trim().is_empty() {
            return Err(CoreError::validation("name", "wallet.name_required"));
        }
        if let Some(t) = self.cash_target_pct {
            if t < Decimal::ZERO || t > Decimal::from(100) {
                return Err(CoreError::validation(
                    "cashTargetPct",
                    "wallet.cash_target_range",
                ));
            }
        }
        if self.rebalance_band_pct < Decimal::ZERO || self.rebalance_band_pct > Decimal::from(50) {
            return Err(CoreError::validation(
                "rebalanceBandPct",
                "wallet.band_range",
            ));
        }
        if let Some(m) = &self.btc_mission {
            if m.target <= Decimal::ZERO {
                return Err(CoreError::validation(
                    "btcMission.target",
                    "wallet.mission_target",
                ));
            }
            if m.step <= Decimal::ZERO
                || m.step > m.target
                || (m.target / m.step).ceil() > Decimal::from(MAX_MISSION_MILESTONES)
            {
                return Err(CoreError::validation(
                    "btcMission.step",
                    "wallet.mission_step",
                ));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AssetKind {
    /// Listed in the quote provider catalog (`coin_id` set).
    #[default]
    Crypto,
    /// Fiat cash typed by the user; `symbol` is the ISO 4217 code.
    Fiat,
    /// Off-catalog asset priced by `manual_price`.
    Manual,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Asset {
    pub id: Id,
    /// Omitted in the exported file (assets are nested under their wallet).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub wallet_id: Id,
    #[serde(default)]
    pub kind: AssetKind,
    /// Provider id (CoinGecko id), e.g. `bitcoin`.
    #[serde(default)]
    pub coin_id: Option<String>,
    pub symbol: String,
    pub name: String,
    #[serde(default)]
    pub image: Option<String>,
    /// Manual price in `manual_price_currency` (manual assets only).
    #[serde(default)]
    #[ts(type = "string | null")]
    pub manual_price: Option<Decimal>,
    #[serde(default)]
    pub manual_price_currency: Option<String>,
}

impl Asset {
    pub fn validate(&self) -> CoreResult<()> {
        if self.symbol.trim().is_empty() {
            return Err(CoreError::validation("symbol", "asset.symbol_required"));
        }
        match self.kind {
            AssetKind::Crypto if self.coin_id.as_deref().unwrap_or("").is_empty() => {
                Err(CoreError::validation("coinId", "asset.coin_id_required"))
            }
            AssetKind::Fiat if !crate::currency::is_fiat(&self.symbol) => {
                Err(CoreError::validation("symbol", "asset.invalid_fiat"))
            }
            AssetKind::Manual if self.manual_price.is_some_and(|p| p < Decimal::ZERO) => {
                Err(CoreError::validation("manualPrice", "asset.negative_price"))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TxType {
    Buy,
    Sell,
    TransferIn,
    TransferOut,
    /// Quantity correction; positive or negative quantity.
    Adjustment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PriceSource {
    #[default]
    User,
    /// Price was not informed and the market quote at the time was used.
    MarketEstimate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FundingSource {
    #[default]
    Own,
    Leverage,
}

/// Where a transaction came from when it was created automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TxOrigin {
    Manual,
    Rebalance,
    /// Aave withdrawal returning own capital.
    CapitalRecovered,
    /// Aave withdrawal beyond own capital.
    RealizedProfit,
    /// Own capital sent from the wallet to an Aave supply.
    AaveSupply,
    /// One leg of a swap between two assets (a sell and a buy linked by `swap_id`).
    Swap,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Transaction {
    pub id: Id,
    /// Omitted in the exported file (transactions are nested under their asset).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub asset_id: Id,
    #[serde(rename = "type")]
    pub tx_type: TxType,
    #[ts(type = "string")]
    pub quantity: Decimal,
    /// Unit price in `price_currency`. Missing only while a market estimate is pending.
    #[serde(default)]
    #[ts(type = "string | null")]
    pub unit_price: Option<Decimal>,
    #[serde(default)]
    pub price_source: PriceSource,
    pub price_currency: String,
    #[serde(default)]
    #[ts(type = "string")]
    pub fee: Decimal,
    #[serde(default)]
    pub fee_currency: Option<String>,
    #[serde(default)]
    pub funding_source: FundingSource,
    #[serde(default)]
    pub borrow_round_id: Option<Id>,
    /// Links both legs of a transfer between wallets.
    #[serde(default)]
    pub transfer_id: Option<Id>,
    /// Links the sell and the buy of a swap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swap_id: Option<Id>,
    #[serde(default)]
    pub origin: Option<TxOrigin>,
    /// Aave event that generated this entry (withdraw to HOLD).
    #[serde(default)]
    pub defi_event_id: Option<Id>,
    pub date: DateTime<Utc>,
    #[serde(default)]
    pub note: Option<String>,
}

impl Transaction {
    pub fn validate(&self) -> CoreResult<()> {
        let q = self.quantity;
        match self.tx_type {
            TxType::Adjustment if q.is_zero() => {
                return Err(CoreError::validation("quantity", "tx.quantity_nonzero"))
            }
            TxType::Adjustment => {}
            _ if q <= Decimal::ZERO => {
                return Err(CoreError::validation("quantity", "tx.quantity_positive"))
            }
            _ => {}
        }
        if q.scale() > MAX_SCALE {
            return Err(CoreError::validation("quantity", "tx.too_many_decimals"));
        }
        if self.unit_price.is_some_and(|p| p < Decimal::ZERO) {
            return Err(CoreError::validation("unitPrice", "tx.negative_price"));
        }
        if self.fee < Decimal::ZERO {
            return Err(CoreError::validation("fee", "tx.negative_fee"));
        }
        if !crate::currency::is_valid_code(&self.price_currency) {
            return Err(CoreError::validation(
                "priceCurrency",
                "tx.invalid_currency",
            ));
        }
        if self.date > Utc::now() + chrono::Duration::days(1) {
            return Err(CoreError::validation("date", "tx.future_date"));
        }
        Ok(())
    }

    /// Fee charged in units of the asset itself (reduces received quantity).
    pub fn fee_in_asset(&self, asset_symbol: &str) -> bool {
        self.fee_currency.as_deref().is_some_and(|c| {
            c.eq_ignore_ascii_case(asset_symbol) && !c.eq_ignore_ascii_case(&self.price_currency)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn tx(q: Decimal) -> Transaction {
        Transaction {
            id: new_id(),
            asset_id: "a".into(),
            tx_type: TxType::Buy,
            quantity: q,
            unit_price: Some(dec!(1)),
            price_source: PriceSource::User,
            price_currency: "BRL".into(),
            fee: Decimal::ZERO,
            fee_currency: None,
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: None,
            defi_event_id: None,
            date: Utc::now(),
            note: None,
        }
    }

    #[test]
    fn wallet_validation() {
        let mut w = Wallet::new("Ledger", "#F7931A");
        assert!(w.validate().is_ok());
        w.name = "  ".into();
        assert!(w.validate().is_err());
        w.name = "x".into();
        w.cash_target_pct = Some(dec!(120));
        assert!(w.validate().is_err());
    }

    #[test]
    fn transaction_validation() {
        assert!(tx(dec!(0.00000001)).validate().is_ok());
        assert!(tx(dec!(0)).validate().is_err());
        assert!(tx(dec!(-1)).validate().is_err());
        let mut t = tx(dec!(1));
        t.price_currency = "??".into();
        assert!(t.validate().is_err());
        let mut adj = tx(dec!(-1));
        adj.tx_type = TxType::Adjustment;
        assert!(adj.validate().is_ok());
    }

    #[test]
    fn decimals_serialize_as_strings() {
        let t = tx(dec!(0.00000001));
        let v = serde_json::to_value(&t).unwrap();
        assert_eq!(v["quantity"], "0.00000001");
        assert_eq!(v["type"], "buy");
        let back: Transaction = serde_json::from_value(v).unwrap();
        assert_eq!(back, t);
    }
}

#[cfg(test)]
mod mission_tests {
    use super::*;
    use rust_decimal_macros::dec;

    #[test]
    fn mission_validation() {
        let mut w = Wallet::new("HODL", "#f7931a");
        w.btc_mission = Some(BtcMission::default());
        assert!(w.validate().is_ok());
        w.btc_mission = Some(BtcMission {
            target: dec!(0),
            step: dec!(0.1),
        });
        assert_eq!(
            w.validate().unwrap_err().field.as_deref(),
            Some("btcMission.target")
        );
        w.btc_mission = Some(BtcMission {
            target: dec!(1),
            step: dec!(2),
        });
        assert_eq!(
            w.validate().unwrap_err().field.as_deref(),
            Some("btcMission.step")
        );
        w.btc_mission = Some(BtcMission {
            target: dec!(1),
            step: dec!(0.001),
        });
        assert!(w.validate().is_err(), "1000 milestones is too many");
    }
}
