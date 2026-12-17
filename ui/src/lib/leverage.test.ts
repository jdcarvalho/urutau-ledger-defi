import { describe, expect, it } from "vitest";
import { leverageView } from "./leverage";

// 1 BTC of own capital at 2.5x, then BTC −20%: collateral 2.5 BTC × 80 000 = 200 000,
// debt 150 000 (1.5 × 100 000), equity 50 000, LT 78%.
const afterDrop = { collateralUsd: "200000", debtUsd: "150000", liquidationThreshold: "0.78" };

describe("leverageView", () => {
  it("measures leverage and the drop left to liquidation", () => {
    const v = leverageView({ ...afterDrop, target: null, reserveUsd: null })!;
    expect(v.leverage).toBe("4");
    // HF = 200 000 × 0.78 / 150 000 = 1.04 → drop 1 − 1/1.04 ≈ 3.85%
    expect(v.dropToLiquidation).toBe("3.85");
    expect(v.target).toBeNull();
    expect(v.reserve).toBeNull();
  });

  it("at entry, 2.5x liquidates after a 23% drop and has HF 1.30", () => {
    const v = leverageView({
      collateralUsd: "250000",
      debtUsd: "150000",
      liquidationThreshold: "0.78",
      target: "2.5",
      reserveUsd: null,
    })!;
    expect(v.leverage).toBe("2.5");
    expect(v.dropToLiquidation).toBe("23.08");
    expect(v.target).toEqual({ healthFactor: "1.3", repay: "0" });
  });

  it("repaying d × debt brings the leverage back to the target", () => {
    // Back to 2.5x: V / 2.5 − E = 80 000 − 50 000 = 30 000 = 20% of the 150 000 debt.
    const v = leverageView({ ...afterDrop, target: "2.5", reserveUsd: null })!;
    expect(v.target?.repay).toBe("30000");
  });

  it("a reserve is the same as a lower leverage", () => {
    // Opened at 2.5x with 30% of the debt (45 000) in cash: real leverage 250 000 / 145 000.
    const v = leverageView({
      collateralUsd: "250000",
      debtUsd: "150000",
      liquidationThreshold: "0.78",
      target: "2.5",
      reserveUsd: "45000",
    })!;
    expect(v.reserve?.pctOfDebt).toBe("30");
    expect(v.reserve?.realLeverage).toBe("1.72");
    expect(v.reserve?.defendedDrop).toBe("30");
    // Liquidation 46.2% below: the same as a position opened at 1.72x.
    expect(v.reserve?.dropToLiquidation).toBe("46.15");
  });

  it("tells the shortfall when the reserve does not reach the target", () => {
    const v = leverageView({ ...afterDrop, target: "2.5", reserveUsd: "10000" })!;
    expect(v.reserve?.shortfall).toBe("20000");
    expect(v.reserve?.defendedDrop).toBeNull();
  });

  it("a reserve that covers the whole debt leaves nothing to liquidate", () => {
    const v = leverageView({ ...afterDrop, target: null, reserveUsd: "150000" })!;
    expect(v.reserve?.dropToLiquidation).toBeNull();
    expect(v.reserve?.realLeverage).toBe("1");
  });

  it("ignores markets without debt or with bad numbers", () => {
    expect(
      leverageView({
        collateralUsd: "1000",
        debtUsd: "0",
        liquidationThreshold: "0.8",
        target: null,
        reserveUsd: null,
      }),
    ).toBeNull();
    expect(
      leverageView({
        collateralUsd: "x",
        debtUsd: "1",
        liquidationThreshold: "0.8",
        target: null,
        reserveUsd: null,
      }),
    ).toBeNull();
  });
});
