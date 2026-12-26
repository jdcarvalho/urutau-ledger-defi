/** Indicators offered in the asset chart, in menu and pane order. Calculated by KLineChart. */
export const INDICATOR_IDS = ["MA", "EMA", "BOLL", "SAR", "VOL", "MACD", "RSI", "KDJ", "OBV"] as const;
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
  colors: string[];
}

const period = (n: number, label = "period"): IndicatorParam => ({ label, default: n, min: 1, max: 500 });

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
  },
  SAR: { overlay: true, params: [], colors: [] },
  VOL: { overlay: false, params: [], needsVolume: true, colors: [] },
  MACD: {
    overlay: false,
    params: [period(12, "fast"), period(26, "slow"), period(9, "signal")],
    colors: ["#3d8bfd", "#ff9600"],
  },
  RSI: {
    overlay: false,
    params: [
      period(14),
      { label: "overbought", default: 70, min: 1, max: 99 },
      { label: "oversold", default: 30, min: 1, max: 99 },
    ],
    colors: ["#a56eea"],
  },
  KDJ: {
    overlay: false,
    params: [period(9), period(3, "smoothK"), period(3, "smoothD")],
    colors: ["#3d8bfd", "#ff9600", "#e11d74"],
  },
  OBV: {
    overlay: false,
    params: [period(30, "average")],
    needsVolume: true,
    colors: ["#3d8bfd", "#ff9600"],
  },
};

export interface IndicatorSetting {
  on: boolean;
  /** One per param; `null` turns that line off (only where `optionalParams`). */
  params: (number | null)[];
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
        { on: s?.on === true, params: validParams(id, s?.params) ? s!.params! : defaultParams(id) },
      ];
    }),
  ) as IndicatorSettings;
}

export interface ActiveIndicator {
  id: IndicatorId;
  params: number[];
  /** A color per line, kept when another line of the same indicator is off. */
  colors: string[];
  /** Overbought and oversold marks (RSI). */
  levels?: { upper: number; lower: number };
}

/** What the chart draws: the ones turned on that the series has data for. */
export function activeIndicators(s: IndicatorSettings, hasVolume: boolean): ActiveIndicator[] {
  return INDICATOR_IDS.filter((id) => s[id].on && (hasVolume || !INDICATORS[id].needsVolume)).map((id) => {
    const def = INDICATORS[id];
    const { params } = s[id];
    if (id === "RSI") {
      const [length, upper, lower] = params.map(Number);
      return { id, params: [length], colors: def.colors, levels: { upper, lower } };
    }
    return {
      id,
      params: params.filter((v) => v !== null),
      colors: def.optionalParams ? def.colors.filter((_, i) => params[i] !== null) : def.colors,
    };
  });
}
