import { describe, expect, it } from "vitest";
import {
  INDICATOR_IDS,
  activeIndicators,
  changedIndicators,
  readIndicators,
  searchIndicators,
  validParams,
} from "./indicators";

describe("chart indicators", () => {
  it("lists every indicator and finds them by any of their names", () => {
    const name = (id: string) => (id === "BOLL" ? "Bandas de Bollinger" : id === "MA" ? "Médias móveis" : id);
    expect(searchIndicators("  ", name)).toEqual([...INDICATOR_IDS]);
    expect(searchIndicators("bollinger", name)).toEqual(["BOLL"]);
    expect(searchIndicators("MEDIAS mov", name)).toEqual(["MA"]);
    expect(searchIndicators("adx", name)).toEqual(["DMI"]);
    expect(searchIndicators("força", name)).toEqual(["RSI"]);
    expect(searchIndicators("zzz", name)).toEqual([]);
  });

  it("saves only what was changed", () => {
    expect(changedIndicators(readIndicators(null))).toEqual({});
    const rsi = { on: true, params: [21, 70, 30] };
    expect(changedIndicators(readIndicators({ RSI: rsi }))).toEqual({ RSI: rsi });
  });

  it("starts with everything off and the usual periods", () => {
    const s = readIndicators(undefined);
    expect(Object.values(s).some((x) => x.on)).toBe(false);
    expect(s.MA.params).toEqual([20, 50, 200]);
    expect(s.RSI.params).toEqual([14, 70, 30]);
  });

  it("keeps valid saved choices and drops invalid ones", () => {
    const s = readIndicators({
      MA: { on: true, params: [9, null, 100] },
      RSI: { on: true, params: [0, 70, 30] },
      MACD: { on: "yes", params: [12, 26] },
      NOPE: { on: true, params: [] },
    });
    expect(s.MA).toEqual({ on: true, params: [9, null, 100] });
    expect(s.RSI).toEqual({ on: true, params: [14, 70, 30] });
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

  it("separates the RSI period from its levels, which can't cross", () => {
    const s = readIndicators({ RSI: { on: true, params: [21, 80, 20] } });
    expect(activeIndicators(s, true)[0]).toMatchObject({ params: [21], levels: { upper: 80, lower: 20 } });
    expect(validParams("RSI", [14, 30, 70])).toBe(false);
    expect(validParams("RSI", [14, 50, 50])).toBe(false);
    expect(validParams("RSI", [14, 100, 30])).toBe(false);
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

  it("keeps the valid part of a saved look", () => {
    const look = { colors: ["#111111", "#222222", "#333333"], width: 2, dash: "dotted" };
    const s = readIndicators({
      MA: { on: true, params: [null, 50, 200], ...look },
      EMA: { on: true, params: [9, 21, 100], colors: ["red"], upDown: ["#111111", "#222222"], width: 99 },
      SAR: { on: true, params: [], upDown: ["#111111", "#222222"] },
    });
    const [ma, ema, sar] = activeIndicators(s, true);
    expect(ma).toMatchObject({ colors: ["#222222", "#333333"], width: 2, dash: "dotted" });
    expect(s.EMA).toEqual({ on: true, params: [9, 21, 100] });
    expect(ema).toMatchObject({ width: 1, dash: "solid", upDown: undefined });
    expect(sar.upDown).toEqual(["#111111", "#222222"]);
  });
});
