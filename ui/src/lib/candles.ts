import type { Candle } from "../bindings/Candle";
import type { CandleInterval } from "../bindings/CandleInterval";
import { DRAWING_COLORS } from "./drawings";
import { readIndicators, type IndicatorSettings } from "./indicators";

/** A candle as the chart library reads it (display only: calculations stay on decimals). */
export type Bar = {
  timestamp: number;
  open: number;
  high: number;
  low: number;
  close: number;
  volume?: number;
};

/**
 * The library counts months in local time, where a candle that opens at 00:00 UTC on the 1st may
 * still be in the month before. On the monthly chart every time is shown 12 hours later.
 */
export function timeShift(interval: CandleInterval): number {
  return interval === "1M" ? 12 * 3_600_000 : 0;
}

export function toBar(c: Candle, shift = 0): Bar {
  return {
    timestamp: new Date(c.t).getTime() + shift,
    open: Number(c.open),
    high: Number(c.high),
    low: Number(c.low),
    close: Number(c.close),
    ...(c.volume === null ? {} : { volume: Number(c.volume) }),
  };
}

export const PERIODS: Record<
  CandleInterval,
  { type: "minute" | "hour" | "day" | "week" | "month"; span: number }
> = {
  "15m": { type: "minute", span: 15 },
  "30m": { type: "minute", span: 30 },
  "1h": { type: "hour", span: 1 },
  "4h": { type: "hour", span: 4 },
  "12h": { type: "hour", span: 12 },
  "1d": { type: "day", span: 1 },
  "4d": { type: "day", span: 4 },
  "1w": { type: "week", span: 1 },
  "1M": { type: "month", span: 1 },
};

/** Candles of a day or longer open at 00:00 UTC: in local time they would show the day before. */
export function isDaily(interval: CandleInterval): boolean {
  const { type } = PERIODS[interval];
  return type === "day" || type === "week" || type === "month";
}

/** Decimal places for a price: 2 from 1 up, five significant digits below it. */
export function pricePrecision(price: number): number {
  const p = Math.abs(price);
  if (!Number.isFinite(p) || p === 0) return 2;
  if (p >= 10) return 2;
  if (p >= 1) return 4;
  return Math.min(14, Math.ceil(-Math.log10(p)) + 4);
}

/** Localizes a plain number ("49323.50"), keeping its decimals; other texts pass through. */
export function localizeNumber(value: string | number, locale: string): string {
  const s = String(value);
  if (!/^-?\d+(\.\d+)?$/.test(s)) return s;
  const digits = s.split(".")[1]?.length ?? 0;
  return Number(s).toLocaleString(locale, { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

/** Points of drawings are labeled with the time, which says nothing in candles of a day or longer. */
export function intervalTemplate(template: string, interval: CandleInterval): string {
  if (!isDaily(interval) || template !== "YYYY-MM-DD HH:mm") return template;
  return interval === "1M" ? "YYYY-MM" : "YYYY-MM-DD";
}

/** The library's date templates are year first; Portuguese reads day first. */
export function dateTemplate(template: string, locale: string): string {
  if (!locale.toLowerCase().startsWith("pt")) return template;
  return template.replace("YYYY-MM-DD", "DD/MM/YYYY").replace("YYYY-MM", "MM/YYYY").replace("MM-DD", "DD/MM");
}

export interface ChartPrefs {
  interval: CandleInterval;
  type: "candles" | "line";
  /** Logarithmic price scale: the same percentage takes the same height. */
  log: boolean;
  /** Prices in the base currency instead of USD. */
  inBase: boolean;
  indicators: IndicatorSettings;
  /** Color of new drawings. */
  drawColor: string;
  /** Drawing points stick to the candle's open, high, low or close. */
  magnet: boolean;
}

const KEY = "urutau.assetChart";
const DEFAULTS: ChartPrefs = {
  interval: "1d",
  type: "candles",
  log: false,
  inBase: false,
  indicators: readIndicators(null),
  drawColor: DRAWING_COLORS[0],
  magnet: true,
};

export function loadChartPrefs(): ChartPrefs {
  try {
    const p = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<ChartPrefs>;
    return {
      interval: p.interval && Object.keys(PERIODS).includes(p.interval) ? p.interval : DEFAULTS.interval,
      type: p.type === "line" ? "line" : "candles",
      log: p.log === true,
      inBase: p.inBase === true,
      indicators: readIndicators(p.indicators),
      drawColor: DRAWING_COLORS.includes(p.drawColor ?? "") ? p.drawColor! : DEFAULTS.drawColor,
      magnet: p.magnet !== false,
    };
  } catch {
    return DEFAULTS;
  }
}

export function saveChartPrefs(p: ChartPrefs) {
  try {
    localStorage.setItem(KEY, JSON.stringify(p));
  } catch {
    // Only a convenience: the chart works without it.
  }
}
