import {
  dispose,
  init,
  registerLocale,
  utils,
  type Chart,
  type DeepPartial,
  type IndicatorDrawParams,
  type Styles,
} from "klinecharts";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { CandleSeries } from "../bindings/CandleSeries";
import { PERIODS, dateTemplate, isDaily, localizeNumber, pricePrecision, toBar } from "../lib/candles";
import { INDICATORS, INDICATOR_IDS, type ActiveIndicator } from "../lib/indicators";
import { cssVar } from "./EChart";

/** How often the open candle is updated while the chart is on screen. */
const LIVE_MS = 60_000;
const CANDLE_PANE = "candle_pane";
/** Height of each indicator pane below the candles. */
const PANE_HEIGHT = 96;

function chartStyles(type: "candles" | "line", hasVolume: boolean): DeepPartial<Styles> {
  const up = cssVar("--up");
  const down = cssVar("--down");
  const muted = cssVar("--muted");
  const text = cssVar("--text");
  const border = cssVar("--border");
  const primary = cssVar("--primary");
  const family = cssVar("--font");
  const axis = {
    axisLine: { color: border },
    tickLine: { color: border },
    tickText: { color: muted, family },
  };
  const crosshair = {
    line: { color: muted },
    text: { color: "#fff", backgroundColor: "#58667e", borderColor: "#58667e", family },
  };
  const legends = ["time", "open", "high", "low", "close", ...(hasVolume ? ["volume"] : []), "change"];
  return {
    grid: { horizontal: { color: border }, vertical: { show: false } },
    candle: {
      type: type === "line" ? "area" : "candle_solid",
      bar: {
        upColor: up,
        downColor: down,
        noChangeColor: muted,
        upBorderColor: up,
        downBorderColor: down,
        noChangeBorderColor: muted,
        upWickColor: up,
        downWickColor: down,
        noChangeWickColor: muted,
      },
      area: {
        lineColor: primary,
        lineSize: 1.5,
        backgroundColor: [
          { offset: 0, color: "rgba(56, 97, 251, 0.02)" },
          { offset: 1, color: "rgba(56, 97, 251, 0.18)" },
        ],
        point: { show: false, animation: false },
      },
      priceMark: {
        high: { color: muted, textFamily: family },
        low: { color: muted, textFamily: family },
        last: { upColor: up, downColor: down, noChangeColor: muted, text: { family } },
      },
      tooltip: {
        title: { show: false },
        legend: { color: text, family, template: legends.map((k) => ({ title: k, value: `{${k}}` })) },
      },
    },
    indicator: {
      ohlc: { upColor: up, downColor: down, noChangeColor: muted },
      bars: [{ upColor: `${up}b3`, downColor: `${down}b3`, noChangeColor: muted }],
      circles: [{ upColor: up, downColor: down, noChangeColor: muted }],
      tooltip: { title: { color: muted, family }, legend: { color: text, family } },
    },
    separator: { color: border },
    xAxis: axis,
    yAxis: axis,
    crosshair: { horizontal: crosshair, vertical: crosshair },
  };
}

/** Overbought and oversold: a dashed line and its value at each level, with the band shaded. */
function drawLevels({ ctx, indicator, bounding, yAxis }: IndicatorDrawParams<unknown, unknown, unknown>) {
  const { upper, lower } = indicator.extendData as { upper: number; lower: number };
  const [top, bottom] = [yAxis.convertToPixel(upper), yAxis.convertToPixel(lower)];
  const color = INDICATORS.RSI.colors[0];
  ctx.fillStyle = color;
  ctx.globalAlpha = 0.08;
  ctx.fillRect(0, top, bounding.width, bottom - top);
  ctx.globalAlpha = 0.8;
  ctx.strokeStyle = color;
  ctx.lineWidth = 1;
  ctx.setLineDash([4, 4]);
  ctx.font = `10px ${cssVar("--font")}`;
  ctx.textAlign = "right";
  for (const [y, value, baseline] of [
    [top, upper, "bottom"],
    [bottom, lower, "top"],
  ] as const) {
    ctx.beginPath();
    ctx.moveTo(0, Math.round(y) + 0.5);
    ctx.lineTo(bounding.width, Math.round(y) + 0.5);
    ctx.stroke();
    ctx.textBaseline = baseline;
    ctx.fillText(String(value), bounding.width - 4, y + (baseline === "top" ? 2 : -1));
  }
  // The library still draws the line itself, on top.
  return false;
}

/**
 * KLineChart wrapper: draws a series, asks for older candles when dragged to its start and
 * keeps the last candle up to date.
 */
export function CandleChart({
  series,
  type,
  theme,
  locale,
  height,
  indicators,
  ariaLabel,
  loadOlder,
  loadLatest,
}: {
  series: CandleSeries;
  type: "candles" | "line";
  /** Only to redraw with the new colors when it changes. */
  theme: string;
  locale: string;
  /** Height of the candles; each indicator pane adds to it. */
  height: number;
  indicators: ActiveIndicator[];
  ariaLabel: string;
  loadOlder: (series: CandleSeries, before: string) => Promise<CandleSeries>;
  loadLatest: (series: CandleSeries) => Promise<CandleSeries>;
}) {
  const { t } = useTranslation();
  const el = useRef<HTMLDivElement>(null);
  const chart = useRef<Chart | null>(null);
  const load = useRef({ loadOlder, loadLatest });
  useEffect(() => {
    load.current = { loadOlder, loadLatest };
  }, [loadOlder, loadLatest]);

  useEffect(() => {
    const dom = el.current;
    if (!dom) return;
    // The app has its own shortcuts: the library's are off.
    const c = init(dom, { hotkey: { enabled: false } });
    chart.current = c;
    const ro = new ResizeObserver(() => c?.resize());
    ro.observe(dom);
    return () => {
      ro.disconnect();
      dispose(dom);
      chart.current = null;
    };
  }, []);

  useEffect(() => {
    const c = chart.current;
    if (!c) return;
    registerLocale(locale, {
      time: t("asset.candle.time"),
      open: t("asset.candle.open"),
      high: t("asset.candle.high"),
      low: t("asset.candle.low"),
      close: t("asset.candle.close"),
      volume: t("asset.candle.volume"),
      change: t("asset.candle.change"),
      turnover: "",
      second: "",
      minute: "",
      hour: "",
      day: "",
      week: "",
      month: "",
      year: "",
    });
    c.setLocale(locale);
    c.setThousandsSeparator({ sign: "", format: (v) => localizeNumber(v, locale) });
    const compact = new Intl.NumberFormat(locale, { notation: "compact", maximumFractionDigits: 2 });
    c.setFormatter({
      formatDate: ({ dateTimeFormat, timestamp, template }) =>
        utils.formatDate(dateTimeFormat, timestamp, dateTemplate(template, locale)),
      formatBigNumber: (v) => (Number.isFinite(Number(v)) ? compact.format(Number(v)) : String(v)),
    });
  }, [locale, t]);

  const hasVolume = series.candles.some((x) => x.volume !== null);
  useEffect(() => {
    const apply = () => chart.current?.setStyles(chartStyles(type, hasVolume));
    apply();
    // "System" theme: the colors change without the setting changing.
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    media.addEventListener("change", apply);
    return () => media.removeEventListener("change", apply);
  }, [type, theme, hasVolume]);

  const precision = pricePrecision(Number(series.candles[series.candles.length - 1]?.close ?? 0));
  const panes = indicators.filter((x) => !INDICATORS[x.id].overlay).length;
  const total = height + panes * PANE_HEIGHT;
  useEffect(() => {
    const c = chart.current;
    if (!c) return;
    // The new panes need the new height.
    c.resize();
    for (const id of INDICATOR_IDS) {
      const wanted = indicators.find((x) => x.id === id);
      const exists = c.getIndicators({ id }).length > 0;
      if (!wanted) {
        if (exists) c.removeIndicator({ id });
        continue;
      }
      const config = {
        id,
        name: id,
        styles: {
          lines: wanted.colors.map((color) => ({
            style: "solid" as const,
            smooth: false,
            size: 1,
            dashedValue: [2, 2],
            color,
          })),
        },
        // SAR keeps the library's own params; volume has none, to leave its averages out.
        ...(id === "SAR" ? {} : { calcParams: wanted.params }),
        // MACD follows the price's scale, which the library doesn't know; these two go 0 to 100.
        ...(id === "MACD" ? { precision } : id === "RSI" || id === "KDJ" ? { precision: 2 } : {}),
        ...(wanted.levels
          ? { extendData: { ...wanted.levels }, draw: drawLevels, minValue: 0, maxValue: 100 }
          : {}),
      };
      if (exists) c.overrideIndicator(config);
      else if (INDICATORS[id].overlay) c.createIndicator({ ...config, paneId: CANDLE_PANE }, true);
      else {
        const paneId = `pane_${id}`;
        c.createIndicator({ ...config, paneId });
        c.setPaneOptions({ id: paneId, height: PANE_HEIGHT, order: INDICATOR_IDS.indexOf(id) + 1 });
      }
    }
  }, [indicators, precision, total]);

  useEffect(() => {
    const c = chart.current;
    if (!c) return;
    let alive = true;
    let timer: ReturnType<typeof setInterval> | undefined;
    c.setTimezone(isDaily(series.interval) ? "UTC" : Intl.DateTimeFormat().resolvedOptions().timeZone);
    c.setSymbol({
      ticker: series.currency,
      pricePrecision: precision,
      volumePrecision: 2,
    });
    c.setPeriod(PERIODS[series.interval]);
    c.setDataLoader({
      getBars: ({ type: kind, timestamp, callback }) => {
        if (kind === "init") {
          callback(series.candles.map(toBar), { forward: series.hasMore, backward: false });
        } else if (kind === "forward" && timestamp !== null) {
          load.current
            .loadOlder(series, new Date(timestamp).toISOString())
            .then((older) => {
              if (alive) callback(older.candles.map(toBar), { forward: older.hasMore, backward: false });
            })
            // Offline or rate limited: dragging again retries.
            .catch(() => alive && callback([], { forward: true, backward: false }));
        } else {
          callback([], false);
        }
      },
      subscribeBar: ({ callback }) => {
        clearInterval(timer);
        timer = setInterval(() => {
          if (document.hidden) return;
          load.current
            .loadLatest(series)
            .then((now) => {
              // A different source or interval can't continue this series.
              if (!alive || now.source !== series.source || now.interval !== series.interval) return;
              if (now.currency !== series.currency) return;
              const shown = c.getDataList();
              const from = shown[shown.length - 1]?.timestamp ?? 0;
              for (const bar of now.candles.map(toBar)) if (bar.timestamp >= from) callback(bar);
            })
            .catch(() => undefined);
        }, LIVE_MS);
      },
      unsubscribeBar: () => clearInterval(timer),
    });
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [series, precision]);

  return <div ref={el} style={{ height: total, width: "100%" }} role="img" aria-label={ariaLabel} />;
}
