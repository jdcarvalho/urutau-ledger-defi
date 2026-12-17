// Leverage of an Aave market position and what a stablecoin reserve does to it.
//
// Assumes the debt is in stablecoins and the collateral moves with one price, the usual
// "long the collateral" position. With V = collateral, D = debt, E = V − D (own equity) and
// LT = liquidation threshold:
//
//   leverage             L  = V / E
//   price drop to liq.      = 1 − D / (V · LT)            (= 1 − 1/HF)
//   HF at a target L*       = L* · LT / (L* − 1)
//   repay to reach L*    X0 = V / L* − E                  (from outside cash; 0 when L ≤ L*)
//   real leverage with R    = V / (E + R)                 (collateral over all the money in it)
//   drop defended at L*     = (R − X0) / (D − X0)         (keeping L* costs d · debt for a drop d)
//   drop to liq. using R    = 1 − (D − R) / (V · LT)      (none when R ≥ D)
//
// All values are decimal strings; percentages come out ×100 (e.g. "23.08").

import * as D from "./decimal";

export type LeverageInput = {
  collateralUsd: string;
  debtUsd: string;
  /** Fraction, e.g. "0.78". */
  liquidationThreshold: string;
  /** Leverage aimed for, e.g. "2.5"; null when not set. */
  target: string | null;
  /** Stablecoins kept to repay debt, in USD; null when not set. */
  reserveUsd: string | null;
};

export type LeverageView = {
  /** Collateral ÷ own equity; null when the equity is not positive. */
  leverage: string | null;
  /** Price drop that takes the health factor to 1, in %. */
  dropToLiquidation: string | null;
  target: {
    healthFactor: string | null;
    /** Debt to repay with outside cash to get back to the target; "0" when at or below it. */
    repay: string;
  } | null;
  reserve: {
    /** Reserve as % of the debt. */
    pctOfDebt: string;
    /** Collateral ÷ (equity + reserve). */
    realLeverage: string | null;
    /** Drop the reserve can absorb while keeping the target, in %; null without a target. */
    defendedDrop: string | null;
    /** Missing cash to reach the target, when the reserve is not enough even for that. */
    shortfall: string | null;
    /** Drop to liquidation after repaying the whole reserve, in %; null when it repays all debt. */
    dropToLiquidation: string | null;
  } | null;
};

const pct = (fraction: string) => D.round(D.mul(fraction, "100"), 2);
const clamp0 = (v: string) => (D.sign(v) < 0 ? "0" : v);

/** Drop that takes `debt` to the liquidation threshold of `collateral`, in %; null if never. */
function dropTo(collateral: string, debt: string, lt: string): string | null {
  if (D.sign(debt) <= 0) return null;
  const limit = D.mul(collateral, lt);
  const ratio = D.div(debt, limit);
  if (ratio === null) return "0";
  return pct(clamp0(D.sub("1", ratio)));
}

export function leverageView(i: LeverageInput): LeverageView | null {
  const ok = [i.collateralUsd, i.debtUsd, i.liquidationThreshold].every(D.isDecimal);
  if (!ok || D.sign(i.debtUsd) <= 0 || D.sign(i.collateralUsd) <= 0) return null;
  const v = i.collateralUsd;
  const debt = i.debtUsd;
  const lt = i.liquidationThreshold;
  const equity = D.sub(v, debt);
  const leverage = D.sign(equity) > 0 ? D.round(D.div(v, equity) ?? "0", 2) : null;

  const target = D.isDecimal(i.target) && D.cmp(i.target, "1") > 0 ? i.target : null;
  const repay = target ? clamp0(D.sub(D.div(v, target) ?? "0", equity)) : "0";

  const reserve = D.isDecimal(i.reserveUsd) && D.sign(i.reserveUsd) > 0 ? i.reserveUsd : null;
  let reserveView: LeverageView["reserve"] = null;
  if (reserve) {
    const withReserve = D.add(equity, reserve);
    const left = D.sub(reserve, repay);
    const shortfall = target && D.sign(left) < 0 ? D.neg(left) : null;
    const debtAtTarget = D.sub(debt, repay);
    const defended =
      target && !shortfall && D.sign(debtAtTarget) > 0
        ? pct(D.min(D.div(left, debtAtTarget) ?? "0", "1"))
        : null;
    reserveView = {
      pctOfDebt: pct(D.div(reserve, debt) ?? "0"),
      realLeverage: D.sign(withReserve) > 0 ? D.round(D.div(v, withReserve) ?? "0", 2) : null,
      defendedDrop: defended,
      shortfall: shortfall && D.round(shortfall, 2),
      dropToLiquidation: dropTo(v, D.sub(debt, reserve), lt),
    };
  }

  return {
    leverage,
    dropToLiquidation: dropTo(v, debt, lt),
    target: target
      ? {
          healthFactor: D.round(D.div(D.mul(target, lt), D.sub(target, "1")) ?? "0", 2),
          repay: D.round(repay, 2),
        }
      : null,
    reserve: reserveView,
  };
}
