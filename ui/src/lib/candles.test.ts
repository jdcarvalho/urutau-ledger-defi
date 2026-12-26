import { beforeEach, describe, expect, it } from "vitest";
import {
  dateTemplate,
  isDaily,
  loadChartPrefs,
  localizeNumber,
  pricePrecision,
  saveChartPrefs,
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

  it("shows daily candles in UTC", () => {
    expect(isDaily("1d")).toBe(true);
    expect(isDaily("1w")).toBe(true);
    expect(isDaily("4h")).toBe(false);
  });

  it("starts in USD candles and remembers the choice", () => {
    const first = loadChartPrefs();
    expect(first).toMatchObject({ interval: "1d", type: "candles", inBase: false });
    const indicators = { ...first.indicators, RSI: { on: true, params: [21, 80, 20] } };
    const chosen = {
      interval: "4h",
      type: "line",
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
