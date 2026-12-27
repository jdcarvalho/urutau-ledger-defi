import { beforeEach, describe, expect, it } from "vitest";
import {
  dateTemplate,
  isDaily,
  loadChartPrefs,
  localizeNumber,
  pricePrecision,
  saveChartPrefs,
  intervalTemplate,
  timeShift,
  toBar,
} from "./candles";

describe("candles", () => {
  beforeEach(() => localStorage.clear());

  it("converts a candle, leaving volume out when the source has none", () => {
    const c = { t: "2026-12-26T00:00:00Z", open: "1", high: "4", low: "0.5", close: "2", volume: null };
    expect(toBar(c)).toEqual({ timestamp: Date.UTC(2026, 11, 26), open: 1, high: 4, low: 0.5, close: 2 });
    expect(toBar({ ...c, volume: "10.5" }).volume).toBe(10.5);
  });

  it("keeps significant digits of small prices", () => {
    expect(pricePrecision(49323)).toBe(2);
    expect(pricePrecision(1.5)).toBe(4);
    expect(pricePrecision(0.35)).toBe(5);
    expect(pricePrecision(0.00001234)).toBe(9);
    expect(pricePrecision(0)).toBe(2);
  });

  it("formats numbers and dates for the locale", () => {
    expect(localizeNumber("49323.50", "pt-BR")).toBe("49.323,50");
    expect(localizeNumber("49323.50", "en-US")).toBe("49,323.50");
    expect(localizeNumber("n/a", "pt-BR")).toBe("n/a");
    expect(dateTemplate("YYYY-MM-DD HH:mm", "pt-BR")).toBe("DD/MM/YYYY HH:mm");
    expect(dateTemplate("YYYY-MM", "pt-BR")).toBe("MM/YYYY");
    expect(dateTemplate("MM-DD", "pt-BR")).toBe("DD/MM");
    expect(dateTemplate("YYYY-MM-DD", "en-US")).toBe("YYYY-MM-DD");
  });

  it("labels drawing points without the time in long candles", () => {
    expect(intervalTemplate("YYYY-MM-DD HH:mm", "4h")).toBe("YYYY-MM-DD HH:mm");
    expect(intervalTemplate("YYYY-MM-DD HH:mm", "1d")).toBe("YYYY-MM-DD");
    expect(intervalTemplate("YYYY-MM-DD HH:mm", "1M")).toBe("YYYY-MM");
  });

  it("shows daily candles in UTC", () => {
    expect(isDaily("1d")).toBe(true);
    expect(isDaily("1w")).toBe(true);
    expect(isDaily("1M")).toBe(true);
    expect(isDaily("12h")).toBe(false);
    expect(isDaily("4h")).toBe(false);
  });

  it("keeps a monthly candle in its month in local time", () => {
    const c = { t: "2026-12-01T00:00:00Z", open: "1", high: "4", low: "0.5", close: "2", volume: null };
    expect(new Date(toBar(c, timeShift("1M")).timestamp).getMonth()).toBe(11);
    expect(timeShift("1w")).toBe(0);
  });

  it("starts in USD candles and remembers the choice", () => {
    const first = loadChartPrefs();
    expect(first).toMatchObject({ interval: "1d", type: "candles", log: false, inBase: false });
    const indicators = { ...first.indicators, RSI: { on: true, params: [21, 80, 20] } };
    const chosen = {
      interval: "4h",
      type: "line",
      log: true,
      inBase: true,
      indicators,
      drawColor: "#ea3943",
      magnet: false,
    } as const;
    saveChartPrefs(chosen);
    expect(loadChartPrefs()).toEqual(chosen);
    localStorage.setItem("urutau.assetChart", '{"interval":"toString"}');
    expect(loadChartPrefs().interval).toBe("1d");
  });
});
