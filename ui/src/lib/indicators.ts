import type { LineDash } from "../bindings/LineDash";
import { LINE_DASHES, isColor } from "./drawings";

/** Indicators offered in the asset chart: the usual ones first, also the order of the panes. */
export const INDICATOR_IDS = [
  "MA",
  "EMA",
  "VOL",
  "RSI",
  "MACD",
  "BOLL",
  "SAR",
  "ATR",
  "KDJ",
  "OBV",
  "DMI",
  "CCI",
  "WR",
  "AO",
  "MTM",
  "ROC",
  "TRIX",
  "BBI",
  "BIAS",
  "PVT",
  "EMV",
  "PSY",
  "VR",
] as const;
export type IndicatorId = (typeof INDICATOR_IDS)[number];

export interface IndicatorParam {
  /** Key under `asset.indicatorParams`. */
  label: string;
  default: number;
  min: number;
  max: number;
  /** Accepts decimals (otherwise whole numbers only). */
  decimal?: boolean;
}

export interface IndicatorDef {
  /** Drawn over the candles; the others get a pane below. */
  overlay: boolean;
  params: IndicatorParam[];
  /** Params are independent lines: any of them may be left empty, but not all. */
  optionalParams?: boolean;
  needsVolume?: boolean;
  /** Drawn with the library's own params. */
  fixed?: boolean;
  /** Decimal places, or the price's own for the ones on its scale. The default is 4. */
  precision?: number | "price";
  /** Other names people search for. */
  aliases?: string;
  /** One per line. */
  colors: string[];
  /** Names of the lines, where the indicator's own name isn't enough. */
  lines?: string[];
  /** Bars or dots in a color for up and another for down: the theme's, unless changed. */
  upDown?: "bars" | "circles";
}

const period = (n: number, label = "period"): IndicatorParam => ({ label, default: n, min: 1, max: 500 });

const LINE_PAIR = ["#3d8bfd", "#ff9600"];

export const INDICATORS: Record<IndicatorId, IndicatorDef> = {
  MA: {
    overlay: true,
    optionalParams: true,
    params: [period(20), period(50), period(200)],
    colors: ["#ff9600", "#3d8bfd", "#e11d74"],
  },
  EMA: {
    overlay: true,
    optionalParams: true,
    params: [period(9), period(21), period(100)],
    colors: ["#01b8b7", "#a56eea", "#c9a400"],
  },
  BOLL: {
    overlay: true,
    params: [period(20), { label: "deviations", default: 2, min: 0.1, max: 10, decimal: true }],
    colors: ["#8a94a8", "#8a94a8", "#8a94a8"],
    lines: ["UP", "MID", "DN"],
  },
  SAR: {
    overlay: true,
    params: [],
    fixed: true,
    colors: [],
    upDown: "circles",
    aliases: "parabolic parabolico stop",
  },
  VOL: { overlay: false, params: [], needsVolume: true, colors: [], upDown: "bars" },
  MACD: {
    overlay: false,
    params: [period(12, "fast"), period(26, "slow"), period(9, "signal")],
    precision: "price",
    aliases: "moving average convergence divergence convergencia divergencia",
    colors: LINE_PAIR,
    lines: ["DIF", "DEA"],
    upDown: "bars",
  },
  RSI: {
    overlay: false,
    params: [
      period(14),
      { label: "overbought", default: 70, min: 1, max: 99 },
      { label: "oversold", default: 30, min: 1, max: 99 },
    ],
    precision: 2,
    aliases: "relative strength index forca relativa",
    colors: ["#a56eea"],
  },
  KDJ: {
    overlay: false,
    params: [period(9), period(3, "smoothK"), period(3, "smoothD")],
    precision: 2,
    aliases: "stochastic estocastico",
    colors: ["#3d8bfd", "#ff9600", "#e11d74"],
    lines: ["K", "D", "J"],
  },
  OBV: {
    overlay: false,
    params: [period(30, "average")],
    needsVolume: true,
    aliases: "on balance volume saldo",
    colors: LINE_PAIR,
  },
  ATR: {
    overlay: false,
    params: [period(14)],
    precision: "price",
    aliases: "average true range volatility volatilidade amplitude",
    colors: ["#ff9600"],
  },
  DMI: {
    overlay: false,
    params: [period(14), period(6, "smoothing")],
    precision: 2,
    aliases: "adx directional movement index movimento direcional",
    colors: ["#16c784", "#ea3943", "#3d8bfd", "#ff9600"],
    lines: ["+DI", "−DI", "ADX", "ADXR"],
  },
  CCI: {
    overlay: false,
    params: [period(20)],
    precision: 2,
    aliases: "commodity channel index canal de commodities",
    colors: ["#01b8b7"],
  },
  WR: {
    overlay: false,
    params: [period(14)],
    precision: 2,
    aliases: "williams %r percent range",
    colors: ["#e11d74"],
  },
  AO: {
    overlay: false,
    params: [period(5, "fast"), period(34, "slow")],
    precision: "price",
    aliases: "awesome oscillator oscilador incrivel",
    colors: [],
    upDown: "bars",
  },
  MTM: {
    overlay: false,
    params: [period(12), period(6, "average")],
    precision: "price",
    aliases: "momentum momento",
    colors: LINE_PAIR,
  },
  ROC: {
    overlay: false,
    params: [period(12), period(6, "average")],
    precision: 2,
    aliases: "rate of change taxa de variacao",
    colors: LINE_PAIR,
  },
  TRIX: {
    overlay: false,
    params: [period(12), period(9, "average")],
    aliases: "triple exponential media tripla",
    colors: LINE_PAIR,
  },
  BBI: {
    overlay: true,
    params: [],
    fixed: true,
    aliases: "bull bear index touro urso",
    colors: ["#e11d74"],
  },
  BIAS: {
    overlay: false,
    optionalParams: true,
    params: [period(6), period(12), period(24)],
    precision: 2,
    aliases: "desvio da media deviation",
    colors: ["#ff9600", "#3d8bfd", "#e11d74"],
  },
  PVT: {
    overlay: false,
    params: [],
    fixed: true,
    needsVolume: true,
    aliases: "price volume trend tendencia preco",
    colors: ["#01b8b7"],
  },
  EMV: {
    overlay: false,
    params: [period(14), period(9, "average")],
    needsVolume: true,
    aliases: "ease of movement facilidade de movimento",
    colors: LINE_PAIR,
  },
  PSY: {
    overlay: false,
    params: [period(12), period(6, "average")],
    precision: 2,
    aliases: "psychological line linha psicologica",
    colors: LINE_PAIR,
  },
  VR: {
    overlay: false,
    params: [period(26), period(6, "average")],
    needsVolume: true,
    precision: 2,
    aliases: "volume ratio variation razao",
    colors: LINE_PAIR,
  },
};

export interface IndicatorSetting {
  on: boolean;
  /** One per param; `null` turns that line off (only where `optionalParams`). */
  params: (number | null)[];
  /** Only what differs from the default look. */
  colors?: string[];
  upDown?: [up: string, down: string];
  width?: number;
  dash?: LineDash;
}
export type IndicatorSettings = Record<IndicatorId, IndicatorSetting>;

export function validParam(p: IndicatorParam, v: number): boolean {
  return Number.isFinite(v) && v >= p.min && v <= p.max && (p.decimal === true || Number.isInteger(v));
}

export function validParams(id: IndicatorId, params: unknown): params is (number | null)[] {
  const def = INDICATORS[id];
  if (!Array.isArray(params) || params.length !== def.params.length) return false;
  const ok = params.every((v, i) =>
    v === null ? def.optionalParams === true : typeof v === "number" && validParam(def.params[i], v),
  );
  if (id === "RSI" && !(Number(params[1]) > Number(params[2]))) return false;
  return ok && (params.length === 0 || params.some((v) => v !== null));
}

export function defaultParams(id: IndicatorId): number[] {
  return INDICATORS[id].params.map((p) => p.default);
}

/** The valid part of a saved look. */
function readLook(id: IndicatorId, s: Partial<IndicatorSetting> | undefined): Partial<IndicatorSetting> {
  const def = INDICATORS[id];
  const colors = (v: unknown, n: number) => Array.isArray(v) && v.length === n && v.every(isColor);
  return {
    ...(colors(s?.colors, def.colors.length) && def.colors.length > 0 ? { colors: s!.colors } : {}),
    ...(def.upDown && colors(s?.upDown, 2) ? { upDown: s!.upDown } : {}),
    ...(typeof s?.width === "number" && s.width >= 0.5 && s.width <= 10 ? { width: s.width } : {}),
    ...(s?.dash && LINE_DASHES.includes(s.dash) ? { dash: s.dash } : {}),
  };
}

/** Name of an indicator's line, by its place in `colors`. */
export function lineName(id: IndicatorId, i: number): string {
  return INDICATORS[id].lines?.[i] ?? (i === 0 ? id : `MA${id}`);
}

/** Saved choices, with the default wherever they are missing or invalid. */
export function readIndicators(saved: unknown): IndicatorSettings {
  const from = (typeof saved === "object" && saved !== null ? saved : {}) as Record<
    string,
    Partial<IndicatorSetting> | undefined
  >;
  return Object.fromEntries(
    INDICATOR_IDS.map((id) => {
      const s = from[id];
      return [
        id,
        {
          on: s?.on === true,
          params: validParams(id, s?.params) ? s!.params! : defaultParams(id),
          ...readLook(id, s),
        },
      ];
    }),
  ) as IndicatorSettings;
}

/** Height of each indicator pane below the candles, in px. */
export const PANE_HEIGHT = 96;

const plain = (s: string) =>
  s
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();

/** Indicators that match every word of the query, by name, abbreviation or another name. */
export function searchIndicators(query: string, name: (id: IndicatorId) => string): IndicatorId[] {
  const words = plain(query).split(/\s+/).filter(Boolean);
  return INDICATOR_IDS.filter((id) => {
    const text = plain(`${id} ${name(id)} ${INDICATORS[id].aliases ?? ""}`);
    return words.every((w) => text.includes(w));
  });
}

/** The ones that are not as they come, to save them. */
export function changedIndicators(s: IndicatorSettings): Partial<IndicatorSettings> {
  const initial = readIndicators(null);
  return Object.fromEntries(
    INDICATOR_IDS.filter((id) => JSON.stringify(s[id]) !== JSON.stringify(initial[id])).map((id) => [
      id,
      s[id],
    ]),
  );
}

export interface ActiveIndicator {
  id: IndicatorId;
  params: number[];
  /** A color per line, kept when another line of the same indicator is off. */
  colors: string[];
  upDown?: [up: string, down: string];
  width: number;
  dash: LineDash;
  /** Overbought and oversold marks (RSI). */
  levels?: { upper: number; lower: number };
}

/** What the chart draws: the ones turned on that the series has data for. */
export function activeIndicators(s: IndicatorSettings, hasVolume: boolean): ActiveIndicator[] {
  return INDICATOR_IDS.filter((id) => s[id].on && (hasVolume || !INDICATORS[id].needsVolume)).map((id) => {
    const def = INDICATORS[id];
    const { params, upDown, width = 1, dash = "solid" } = s[id];
    const colors = s[id].colors ?? def.colors;
    const look = { upDown, width, dash };
    if (id === "RSI") {
      const [length, upper, lower] = params.map(Number);
      return { id, params: [length], colors, ...look, levels: { upper, lower } };
    }
    return {
      id,
      params: params.filter((v) => v !== null),
      colors: def.optionalParams ? colors.filter((_, i) => params[i] !== null) : colors,
      ...look,
    };
  });
}
