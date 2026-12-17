//! Average cost and P&L engine (RF2.4, RF2.5, RF2.8).
//!
//! Positions are always recomputed from transactions; nothing derived is stored.
//! Fees are part of the cost on buys and reduce proceeds on sells.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::model::{FundingSource, PriceSource, Transaction, TxType};

/// Converts an amount between currencies (current rate). Same currency must return 1.
pub trait Fx {
    fn rate(&self, from: &str, to: &str) -> Option<Decimal>;

    fn convert(&self, amount: Decimal, from: &str, to: &str) -> Option<Decimal> {
        if from.eq_ignore_ascii_case(to) {
            return Some(amount);
        }
        self.rate(from, to).map(|r| amount * r)
    }
}

/// Fx that only knows identity conversions.
pub struct NoFx;
impl Fx for NoFx {
    fn rate(&self, from: &str, to: &str) -> Option<Decimal> {
        from.eq_ignore_ascii_case(to).then_some(Decimal::ONE)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PositionStats {
    #[ts(type = "string")]
    pub quantity: Decimal,
    /// Weighted average cost per unit in `cost_currency`.
    #[ts(type = "string")]
    pub avg_cost: Decimal,
    #[ts(type = "string")]
    pub total_cost: Decimal,
    #[ts(type = "string")]
    pub realized_pnl: Decimal,
    pub cost_currency: String,
    /// Quantity acquired with own capital still held (proportional after sells).
    #[ts(type = "string")]
    pub own_quantity: Decimal,
    #[ts(type = "string")]
    pub leverage_quantity: Decimal,
    /// Some buy used a market estimate instead of the price paid.
    pub has_estimates: bool,
    /// Some transaction lacked a price or could not be converted to `cost_currency`.
    pub incomplete: bool,
    /// More was sold/transferred than held at some point.
    pub oversold: bool,
    /// Per-transaction cost and realized P&L, in `cost_currency`, in chronological order.
    pub tx_pnl: Vec<TxPnl>,
}

/// What one transaction contributed to the position, in the position's `cost_currency`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TxPnl {
    pub tx_id: String,
    /// Cost basis: for inbound with a price, quantity × unit price + fee (the lot's cost);
    /// for sells, sold quantity × average cost at the time of the sale.
    #[ts(type = "string | null")]
    pub cost: Option<Decimal>,
    /// Sells: proceeds − fee − sold quantity × average cost at the time of the sale.
    #[ts(type = "string | null")]
    pub realized: Option<Decimal>,
}

impl PositionStats {
    pub fn unrealized_pnl(&self, price: Decimal) -> Decimal {
        self.quantity * price - self.total_cost
    }

    pub fn value(&self, price: Decimal) -> Decimal {
        self.quantity * price
    }
}

fn sorted(txs: &[Transaction]) -> Vec<&Transaction> {
    let mut v: Vec<&Transaction> = txs.iter().collect();
    // Stable: same-date transactions keep insertion order.
    v.sort_by_key(|t| t.date);
    v
}

/// Computes the position of one asset from its transactions.
pub fn compute_position(
    txs: &[Transaction],
    asset_symbol: &str,
    cost_currency: &str,
    fx: &dyn Fx,
) -> PositionStats {
    let mut s = PositionStats {
        cost_currency: cost_currency.to_string(),
        ..Default::default()
    };
    for t in sorted(txs) {
        let fee_in_asset = t.fee_in_asset(asset_symbol);
        let fee_cost = if fee_in_asset || t.fee.is_zero() {
            Decimal::ZERO
        } else {
            let fc = t.fee_currency.as_deref().unwrap_or(&t.price_currency);
            match fx.convert(t.fee, fc, cost_currency) {
                Some(v) => v,
                None => {
                    s.incomplete = true;
                    Decimal::ZERO
                }
            }
        };
        let fee_qty = if fee_in_asset { t.fee } else { Decimal::ZERO };
        let price = match t.unit_price {
            Some(p) => match fx.convert(p, &t.price_currency, cost_currency) {
                Some(v) => Some(v),
                None => {
                    s.incomplete = true;
                    None
                }
            },
            None => None,
        };
        if t.price_source == PriceSource::MarketEstimate && t.tx_type == TxType::Buy {
            s.has_estimates = true;
        }

        let inbound = matches!(t.tx_type, TxType::Buy | TxType::TransferIn)
            || (t.tx_type == TxType::Adjustment && t.quantity > Decimal::ZERO);

        if inbound {
            let q_in = t.quantity - fee_qty;
            let unit = match (price, t.tx_type) {
                (Some(p), _) => p,
                // Adjustment without price keeps the current average cost.
                (None, TxType::Adjustment) => avg(&s),
                (None, _) => {
                    s.incomplete = true;
                    Decimal::ZERO
                }
            };
            s.total_cost += t.quantity * unit + fee_cost;
            s.quantity += q_in;
            s.tx_pnl.push(TxPnl {
                tx_id: t.id.clone(),
                cost: price.map(|p| t.quantity * p + fee_cost),
                realized: None,
            });
            match t.funding_source {
                FundingSource::Own => s.own_quantity += q_in,
                FundingSource::Leverage => s.leverage_quantity += q_in,
            }
        } else {
            let q_out = t.quantity.abs() + fee_qty;
            let q_out = if q_out > s.quantity {
                s.oversold = true;
                s.quantity
            } else {
                q_out
            };
            let a = avg(&s);
            let mut realized = None;
            let mut basis = None;
            if t.tx_type == TxType::Sell {
                let sold = t.quantity.min(q_out);
                match price {
                    Some(p) => {
                        let r = sold * p - fee_cost - sold * a;
                        s.realized_pnl += r;
                        realized = Some(r);
                        basis = Some(sold * a);
                    }
                    None => s.incomplete = true,
                }
            } else if !fee_cost.is_zero() {
                // Network fee on transfers is a realized loss.
                s.realized_pnl -= fee_cost;
                realized = Some(-fee_cost);
            }
            s.tx_pnl.push(TxPnl {
                tx_id: t.id.clone(),
                cost: basis,
                realized,
            });
            let before = s.quantity;
            s.quantity -= q_out;
            s.total_cost = if s.quantity.is_zero() {
                Decimal::ZERO
            } else {
                s.quantity * a
            };
            // Reduce own/leverage proportionally.
            if !before.is_zero() {
                let keep = s.quantity / before;
                s.own_quantity *= keep;
                s.leverage_quantity *= keep;
            }
        }
    }
    s.avg_cost = avg(&s);
    s
}

fn avg(s: &PositionStats) -> Decimal {
    if s.quantity.is_zero() {
        Decimal::ZERO
    } else {
        s.total_cost / s.quantity
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BuySimulation {
    #[ts(type = "string")]
    pub current_quantity: Decimal,
    #[ts(type = "string")]
    pub current_avg_cost: Decimal,
    #[ts(type = "string")]
    pub new_quantity: Decimal,
    #[ts(type = "string")]
    pub new_avg_cost: Decimal,
    /// Price used: informed, or market estimate when blank.
    #[ts(type = "string")]
    pub unit_price: Decimal,
    pub estimated: bool,
}

/// CM_novo = (Q_atual·CM_atual + Q_compra·P_compra + taxa) / (Q_atual + Q_compra)
pub fn simulate_buy(
    current: &PositionStats,
    quantity: Decimal,
    unit_price: Option<Decimal>,
    market_price: Option<Decimal>,
    fee: Decimal,
) -> Option<BuySimulation> {
    let (price, estimated) = match unit_price {
        Some(p) => (p, false),
        None => (market_price?, true),
    };
    let new_q = current.quantity + quantity;
    if new_q <= Decimal::ZERO {
        return None;
    }
    let new_avg = (current.quantity * current.avg_cost + quantity * price + fee) / new_q;
    Some(BuySimulation {
        current_quantity: current.quantity,
        current_avg_cost: current.avg_cost,
        new_quantity: new_q,
        new_avg_cost: new_avg,
        unit_price: price,
        estimated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::new_id;
    use chrono::{Duration, TimeZone, Utc};
    use proptest::prelude::*;
    use rust_decimal_macros::dec;

    pub(crate) fn t(
        kind: TxType,
        q: Decimal,
        p: Option<Decimal>,
        fee: Decimal,
        day: i64,
    ) -> Transaction {
        Transaction {
            id: new_id(),
            asset_id: "btc".into(),
            tx_type: kind,
            quantity: q,
            unit_price: p,
            price_source: if p.is_some() {
                PriceSource::User
            } else {
                PriceSource::MarketEstimate
            },
            price_currency: "BRL".into(),
            fee,
            fee_currency: Some("BRL".into()),
            funding_source: FundingSource::Own,
            borrow_round_id: None,
            transfer_id: None,
            swap_id: None,
            origin: None,
            defi_event_id: None,
            date: Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::days(day),
            note: None,
        }
    }

    #[test]
    fn prd_use_case_4_average_cost_preview() {
        // 0.15 BTC at R$ 300.000, buying 0.05 at R$ 350.000 → R$ 312.500
        let txs = vec![t(TxType::Buy, dec!(0.15), Some(dec!(300000)), dec!(0), 0)];
        let pos = compute_position(&txs, "BTC", "BRL", &NoFx);
        assert_eq!(pos.avg_cost, dec!(300000));
        let sim = simulate_buy(&pos, dec!(0.05), Some(dec!(350000)), None, dec!(0)).unwrap();
        assert_eq!(sim.new_avg_cost, dec!(312500));
        // Same result through the engine.
        let mut txs2 = txs.clone();
        txs2.push(t(TxType::Buy, dec!(0.05), Some(dec!(350000)), dec!(0), 1));
        assert_eq!(
            compute_position(&txs2, "BTC", "BRL", &NoFx).avg_cost,
            dec!(312500)
        );
    }

    #[test]
    fn blank_price_uses_market_estimate() {
        let pos = PositionStats::default();
        let sim = simulate_buy(&pos, dec!(1), None, Some(dec!(100)), dec!(0)).unwrap();
        assert!(sim.estimated);
        assert_eq!(sim.new_avg_cost, dec!(100));
        assert!(simulate_buy(&pos, dec!(1), None, None, dec!(0)).is_none());
    }

    #[test]
    fn fees_are_part_of_cost() {
        let txs = vec![t(TxType::Buy, dec!(2), Some(dec!(100)), dec!(10), 0)];
        let pos = compute_position(&txs, "BTC", "BRL", &NoFx);
        assert_eq!(pos.total_cost, dec!(210));
        assert_eq!(pos.avg_cost, dec!(105));
    }

    #[test]
    fn sell_keeps_average_and_realizes_pnl() {
        let txs = vec![
            t(TxType::Buy, dec!(1), Some(dec!(100)), dec!(0), 0),
            t(TxType::Buy, dec!(1), Some(dec!(200)), dec!(0), 1),
            t(TxType::Sell, dec!(1), Some(dec!(300)), dec!(5), 2),
        ];
        let pos = compute_position(&txs, "BTC", "BRL", &NoFx);
        assert_eq!(pos.avg_cost, dec!(150));
        assert_eq!(pos.quantity, dec!(1));
        assert_eq!(pos.realized_pnl, dec!(145));
        assert_eq!(pos.unrealized_pnl(dec!(300)), dec!(150));
        let costs: Vec<_> = pos.tx_pnl.iter().map(|x| x.cost).collect();
        let realized: Vec<_> = pos.tx_pnl.iter().map(|x| x.realized).collect();
        assert_eq!(
            costs,
            vec![Some(dec!(100)), Some(dec!(200)), Some(dec!(150))]
        );
        assert_eq!(realized, vec![None, None, Some(dec!(145))]);
        assert_eq!(pos.tx_pnl[2].tx_id, txs[2].id);
    }

    #[test]
    fn transfer_preserves_cost() {
        let src = vec![
            t(TxType::Buy, dec!(2), Some(dec!(100)), dec!(0), 0),
            t(TxType::TransferOut, dec!(1), None, dec!(0), 1),
        ];
        let p = compute_position(&src, "BTC", "BRL", &NoFx);
        assert_eq!(p.quantity, dec!(1));
        assert_eq!(p.avg_cost, dec!(100));
        assert_eq!(p.realized_pnl, dec!(0));
        let dst = vec![t(TxType::TransferIn, dec!(1), Some(dec!(100)), dec!(0), 1)];
        assert_eq!(
            compute_position(&dst, "BTC", "BRL", &NoFx).avg_cost,
            dec!(100)
        );
    }

    #[test]
    fn fee_in_asset_reduces_quantity() {
        let mut tx = t(TxType::Buy, dec!(1), Some(dec!(100)), dec!(0.01), 0);
        tx.fee_currency = Some("BTC".into());
        let p = compute_position(&[tx], "BTC", "BRL", &NoFx);
        assert_eq!(p.quantity, dec!(0.99));
        assert_eq!(p.total_cost, dec!(100));
    }

    #[test]
    fn oversell_is_flagged_and_clamped() {
        let txs = vec![
            t(TxType::Buy, dec!(1), Some(dec!(100)), dec!(0), 0),
            t(TxType::Sell, dec!(2), Some(dec!(100)), dec!(0), 1),
        ];
        let p = compute_position(&txs, "BTC", "BRL", &NoFx);
        assert!(p.oversold);
        assert_eq!(p.quantity, dec!(0));
    }

    #[test]
    fn funding_split_is_tracked() {
        let mut lev = t(TxType::Buy, dec!(1), Some(dec!(100)), dec!(0), 1);
        lev.funding_source = FundingSource::Leverage;
        let txs = vec![
            t(TxType::Buy, dec!(3), Some(dec!(100)), dec!(0), 0),
            lev,
            t(TxType::Sell, dec!(2), Some(dec!(100)), dec!(0), 2),
        ];
        let p = compute_position(&txs, "BTC", "BRL", &NoFx);
        assert_eq!(p.own_quantity, dec!(1.5));
        assert_eq!(p.leverage_quantity, dec!(0.5));
    }

    proptest! {
        #[test]
        fn buy_then_sell_everything_zeroes_position(
            buys in proptest::collection::vec((1u32..1_000_000, 1u32..10_000_000), 1..10)
        ) {
            let mut txs = vec![];
            let mut total = Decimal::ZERO;
            for (i, (q, p)) in buys.iter().enumerate() {
                let q = Decimal::new(*q as i64, 6);
                total += q;
                txs.push(t(TxType::Buy, q, Some(Decimal::new(*p as i64, 2)), dec!(0), i as i64));
            }
            txs.push(t(TxType::Sell, total, Some(dec!(1)), dec!(0), 100));
            let p = compute_position(&txs, "BTC", "BRL", &NoFx);
            prop_assert_eq!(p.quantity, Decimal::ZERO);
            prop_assert_eq!(p.total_cost, Decimal::ZERO);
            prop_assert!(!p.oversold);
        }

        #[test]
        fn average_is_between_min_and_max_price(
            buys in proptest::collection::vec((1u32..1_000_000, 1u32..10_000_000), 1..10)
        ) {
            let txs: Vec<_> = buys.iter().enumerate()
                .map(|(i, (q, p))| t(TxType::Buy, Decimal::new(*q as i64, 6), Some(Decimal::new(*p as i64, 2)), dec!(0), i as i64))
                .collect();
            let p = compute_position(&txs, "BTC", "BRL", &NoFx);
            let min = txs.iter().map(|t| t.unit_price.unwrap()).min().unwrap();
            let max = txs.iter().map(|t| t.unit_price.unwrap()).max().unwrap();
            prop_assert!(p.avg_cost >= min - dec!(0.000001) && p.avg_cost <= max + dec!(0.000001));
        }
    }
}
