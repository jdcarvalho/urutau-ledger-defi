import { describe, expect, it } from "vitest";
import { atr } from "./atr";
import { DRAWING_TOOLS, OVERLAY_OF, newDrawingId, projectionPrice, retracementPrice } from "./drawings";

describe("chart drawings", () => {
  it("measures the retracement back from the end of the move", () => {
    expect(retracementPrice(100, 200, 0)).toBe(200);
    expect(retracementPrice(100, 200, 0.618)).toBeCloseTo(138.2);
    expect(retracementPrice(100, 200, 1)).toBe(100);
    // A fall retraces upwards.
    expect(retracementPrice(200, 100, 0.382)).toBeCloseTo(138.2);
  });

  it("projects the move from the pullback", () => {
    expect(projectionPrice(100, 200, 150, 0)).toBe(150);
    expect(projectionPrice(100, 200, 150, 1)).toBe(250);
    expect(projectionPrice(100, 200, 150, 1.618)).toBeCloseTo(311.8);
    expect(projectionPrice(200, 100, 150, 1)).toBe(50);
  });

  it("has a shape for every tool and unique ids", () => {
    expect([...DRAWING_TOOLS].sort()).toEqual(Object.keys(OVERLAY_OF).sort());
    expect(newDrawingId()).toMatch(/^[0-9a-f]{32}$/);
    expect(newDrawingId()).not.toBe(newDrawingId());
  });
});

describe("ATR", () => {
  it("starts with the average range and then smooths it, counting gaps", () => {
    const bars = [
      { high: 12, low: 10, close: 11 },
      { high: 14, low: 12, close: 13 }, // gap: 14 − 11 = 3
      { high: 14, low: 13, close: 14 },
    ];
    expect(atr(bars, 2)).toEqual([{}, { atr: 2.5 }, { atr: 1.75 }]);
  });
});
