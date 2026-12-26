import { describe, expect, it } from "vitest";
import { activeIndicators, readIndicators, validParams } from "./indicators";

describe("chart indicators", () => {
  it("starts with everything off and the usual periods", () => {
    const s = readIndicators(undefined);
    expect(Object.values(s).some((x) => x.on)).toBe(false);
    expect(s.MA.params).toEqual([20, 50, 200]);
    expect(s.RSI.params).toEqual([14]);
  });

  it("keeps valid saved choices and drops invalid ones", () => {
    const s = readIndicators({
      MA: { on: true, params: [9, null, 100] },
      RSI: { on: true, params: [0] },
      MACD: { on: "yes", params: [12, 26] },
      NOPE: { on: true, params: [] },
    });
    expect(s.MA).toEqual({ on: true, params: [9, null, 100] });
    expect(s.RSI).toEqual({ on: true, params: [14] });
    expect(s.MACD).toEqual({ on: false, params: [12, 26, 9] });
    expect(Object.keys(s)).not.toContain("NOPE");
  });

  it("only lets independent lines be empty, and never all of them", () => {
    expect(validParams("MA", [null, 50, null])).toBe(true);
    expect(validParams("MA", [null, null, null])).toBe(false);
    expect(validParams("MACD", [12, null, 9])).toBe(false);
    expect(validParams("BOLL", [20, 2.5])).toBe(true);
    expect(validParams("BOLL", [20.5, 2])).toBe(false);
  });

  it("keeps each line's color and leaves volume ones out without volume", () => {
    const s = readIndicators({
      MA: { on: true, params: [null, 50, 200] },
      VOL: { on: true, params: [] },
      OBV: { on: true, params: [30] },
    });
    const all = readIndicators({ MA: { on: true, params: [20, 50, 200] } });
    const [full] = activeIndicators(all, true);
    const [ma, ...rest] = activeIndicators(s, true);
    expect(ma.params).toEqual([50, 200]);
    expect(ma.colors).toEqual(full.colors.slice(1));
    expect(rest.map((x) => x.id)).toEqual(["VOL", "OBV"]);
    expect(activeIndicators(s, false).map((x) => x.id)).toEqual(["MA"]);
  });
});
