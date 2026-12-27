import { describe, expect, it } from "vitest";
import { dragged, fromLog, logTicks, lowestShown, tickText, toLog } from "./logScale";

describe("logarithmic scale", () => {
  it("gives the same height to the same percentage, also below 1", () => {
    expect(toLog(20) - toLog(10)).toBeCloseTo(toLog(0.00002) - toLog(0.00001));
    expect(fromLog(toLog(0.0000123))).toBeCloseTo(0.0000123, 12);
    // No logarithm, but still a place on the chart.
    expect(Number.isFinite(toLog(0))).toBe(true);
    expect(toLog(-5)).toBe(toLog(0));
  });

  it("starts above zero when an indicator goes below it", () => {
    expect(lowestShown(3, 10, [4])).toBe(3);
    expect(lowestShown(-2, 10, [6, 4, 0])).toBe(2);
    expect(lowestShown(-2, 10, [])).toBe(0.01);
  });

  it("writes round prices with room between them", () => {
    expect(logTicks(0.9, 1100, 300)).toEqual([1, 3, 10, 30, 100, 300, 1000]);
    const heights = logTicks(0.00001, 0.004, 400).map((v) => (toLog(v / 0.00001) / toLog(400)) * 400);
    expect(heights.length).toBeGreaterThan(5);
    heights.slice(1).forEach((h, i) => expect(h - heights[i]).toBeGreaterThan(35));
    expect(logTicks(0, 10, 400)).toEqual([]);
    expect(logTicks(5, 5, 400)).toEqual([]);
  });

  it("adds decimals only to the prices that need them", () => {
    expect(tickText(100, 2)).toBe("100.00");
    expect(tickText(0.005, 2)).toBe("0.005");
    expect(tickText(1.5, 2)).toBe("1.50");
  });

  it("keeps the shape of a whole drawing dragged, and leaves a single point alone", () => {
    expect(dragged([100, 50], [40, -10], 0.4)).toEqual([40, 20]);
    expect(dragged([100, 50], [100, 70], 1.2)).toBeNull();
    expect(dragged([100, 50], [100, 50], 1)).toBeNull();
    expect(dragged([100], [120], 1.2)).toBeNull();
  });
});
