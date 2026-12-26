import {
  dispose,
  init,
  registerLocale,
  utils,
  type Chart,
  type DeepPartial,
  type IndicatorDrawParams,
  type Overlay,
  type OverlayStyle,
  type Styles,
} from "klinecharts";
import { useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { CandleSeries } from "../bindings/CandleSeries";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import type { DrawingTool } from "../bindings/DrawingTool";
import {
  PERIODS,
  dateTemplate,
  intervalTemplate,
  isDaily,
  localizeNumber,
  pricePrecision,
  timeShift,
  toBar,
} from "../lib/candles";
import {
  DEFAULT_FILL,
  DEFAULT_STYLE,
  OVERLAY_OF,
  lineStyle,
  newDrawingId,
  overlayExtra,
  thinStroke,
  withOpacity,
} from "../lib/drawings";
import { indicatorAt } from "../lib/hit";
import {
  INDICATORS,
  INDICATOR_IDS,
  PANE_HEIGHT,
  type ActiveIndicator,
  type IndicatorId,
} from "../lib/indicators";
import { refreshPriceAxis } from "../lib/priceTags";
import { onBackendEvent } from "../events";
import "../lib/overlays";
import { cssVar } from "./EChart";

/** How often the open candle is updated while the chart is on screen. */
const LIVE_MS = 60_000;
const CANDLE_PANE = "candle_pane";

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
      tooltip: {
        title: { color: muted, family },
        legend: { color: text, family },
        features: [
          {
            id: "remove",
            position: "right",
            marginLeft: 8,
            marginTop: 6,
            marginRight: 0,
            marginBottom: 0,
            paddingLeft: 3,
            paddingTop: 3,
            paddingRight: 3,
            paddingBottom: 3,
            size: 8,
            color: muted,
            activeColor: text,
            backgroundColor: "transparent",
            activeBackgroundColor: border,
            borderRadius: 3,
            type: "path",
            content: { style: "stroke", path: "M1 1L7 7M7 1L1 7", lineWidth: 1.2 },
          },
        ],
      },
    },
    separator: { color: border },
    xAxis: axis,
    yAxis: axis,
    crosshair: { horizontal: crosshair, vertical: crosshair },
  };
}

const DRAWINGS = "drawings";

/** What a double click asks to edit. */
export type ChartItem = { drawing: string } | { indicator: IndicatorId };

function drawingStyles({
  tool,
  color,
  style,
}: Pick<ChartDrawing, "tool" | "color" | "style">): DeepPartial<OverlayStyle> {
  const line = lineStyle(style.width, style.dash);
  return {
    point: {
      color,
      borderColor: `${color}59`,
      activeColor: color,
      activeBorderColor: `${color}59`,
      radius: 4,
      activeRadius: 4,
    },
    line: { color, ...line },
    polygon: {
      color: withOpacity(color, style.fill ?? DEFAULT_FILL[tool] ?? 0),
      borderColor: color,
      borderSize: line.size,
      borderStyle: line.style,
      borderDashedValue: line.dashedValue,
    },
    // Labels of its points on the axes.
    text: { color: "#fff", family: cssVar("--font"), backgroundColor: color, borderColor: color },
  };
}

/** The drawing as it is on the chart, with prices back in USD. Null while it has no usable point. */
function readOverlay(
  o: Overlay,
  from: Omit<ChartDrawing, "points">,
  rate: number,
  shift: number,
): ChartDrawing | null {
  const points = o.points.flatMap(({ timestamp, value }) =>
    timestamp === undefined || value === undefined
      ? []
      : [{ t: new Date(timestamp - shift).toISOString(), price: value / rate }],
  );
  return points.length > 0 && points.length === o.points.length ? { ...from, points } : null;
}

/** Overbought and oversold: a dashed line and its value at each level, with the band shaded. */
function drawLevels({ ctx, indicator, bounding, yAxis }: IndicatorDrawParams<unknown, unknown, unknown>) {
  const { upper, lower, color } = indicator.extendData as { upper: number; lower: number; color: string };
  const [top, bottom] = [yAxis.convertToPixel(upper), yAxis.convertToPixel(lower)];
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
  onRemoveIndicator,
  drawings,
  hideDrawings,
  tool,
  drawColor,
  magnet,
  onDrawn,
  onMoved,
  onSelect,
  onEdit,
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
  loadLatest: (series: CandleSeries, fresh: boolean) => Promise<CandleSeries>;
  onRemoveIndicator: (id: IndicatorId) => void;
  drawings: ChartDrawing[];
  hideDrawings: boolean;
  /** Tool in use: the next clicks draw with it, until `onDrawn`. */
  tool: DrawingTool | null;
  drawColor: string;
  magnet: boolean;
  /** Null when the drawing came out empty. */
  onDrawn: (d: ChartDrawing | null) => void;
  onMoved: (d: ChartDrawing) => void;
  onSelect: (id: string, selected: boolean) => void;
  /** Double click on a drawing, or on an indicator (its line, or anywhere in its pane). */
  onEdit: (item: ChartItem) => void;
}) {
  const { t } = useTranslation();
  const el = useRef<HTMLDivElement>(null);
  const chart = useRef<Chart | null>(null);
  const shownInterval = useRef(series.interval);
  const load = useRef({ loadOlder, loadLatest });
  useEffect(() => {
    load.current = { loadOlder, loadLatest };
  }, [loadOlder, loadLatest]);
  const on = useRef({ onRemoveIndicator, onDrawn, onMoved, onSelect, onEdit, drawings, tool });
  useEffect(() => {
    on.current = { onRemoveIndicator, onDrawn, onMoved, onSelect, onEdit, drawings, tool };
  });
  /** When a drawing took a double click, which then isn't for what is under it. */
  const drawingHit = useRef(-Infinity);

  useEffect(() => {
    const dom = el.current;
    if (!dom) return;
    // The app has its own shortcuts: the library's are off.
    const c = init(dom, { hotkey: { enabled: false } });
    chart.current = c;
    c?.subscribeAction("onIndicatorTooltipFeatureClick", (data) => {
      const name = (data as { indicator?: { name: string } }).indicator?.name;
      const id = INDICATOR_IDS.find((x) => x === name);
      if (id) on.current.onRemoveIndicator(id);
    });
    const onDouble = (e: MouseEvent) => {
      if (!c || on.current.tool || performance.now() - drawingHit.current < 500) return;
      const indicator = indicatorAt(c, e.clientX, e.clientY);
      if (indicator) on.current.onEdit({ indicator });
    };
    dom.addEventListener("dblclick", onDouble);
    const ro = new ResizeObserver(() => c?.resize());
    ro.observe(dom);
    return () => {
      dom.removeEventListener("dblclick", onDouble);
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
        utils.formatDate(
          dateTimeFormat,
          timestamp,
          dateTemplate(intervalTemplate(template, shownInterval.current), locale),
        ),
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

  const shift = timeShift(series.interval);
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
      const [shown] = c.getIndicators({ id });
      let exists = shown !== undefined;
      if (!wanted) {
        if (exists) c.removeIndicator({ id });
        continue;
      }
      const def = INDICATORS[id];
      if (exists && !wanted.upDown && (shown.styles?.bars ?? shown.styles?.circles)) {
        // Back to the theme's colors: the library can change its own, not give them up.
        c.removeIndicator({ id });
        exists = false;
      }
      const upDown = wanted.upDown && {
        upColor: withOpacity(wanted.upDown[0], def.upDown === "bars" ? 70 : 100),
        downColor: withOpacity(wanted.upDown[1], def.upDown === "bars" ? 70 : 100),
      };
      const config = {
        id,
        name: id,
        styles: {
          lines: wanted.colors.map((color) => ({
            ...lineStyle(wanted.width, wanted.dash),
            smooth: false,
            color,
          })),
          ...(upDown && def.upDown ? { [def.upDown]: [upDown] } : {}),
        },
        // Fixed ones keep the library's params; volume has none, to leave its averages out.
        ...(def.fixed ? {} : { calcParams: wanted.params }),
        ...(def.precision === undefined
          ? {}
          : { precision: def.precision === "price" ? precision : def.precision }),
        // Always a new object: with only the styles changed, the library wouldn't draw again.
        extendData: { ...wanted.levels, color: wanted.colors[0] },
        ...(wanted.levels ? { draw: drawLevels, minValue: 0, maxValue: 100 } : {}),
      };
      if (exists) c.overrideIndicator(config);
      else if (def.overlay) c.createIndicator({ ...config, paneId: CANDLE_PANE }, true);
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
    let stop = () => {};
    c.setTimezone(isDaily(series.interval) ? "UTC" : Intl.DateTimeFormat().resolvedOptions().timeZone);
    c.setSymbol({
      ticker: series.currency,
      pricePrecision: precision,
      volumePrecision: 2,
    });
    shownInterval.current = series.interval;
    c.setPeriod(PERIODS[series.interval]);
    c.setDataLoader({
      getBars: ({ type: kind, timestamp, callback }) => {
        if (kind === "init") {
          callback(
            series.candles.map((x) => toBar(x, shift)),
            { forward: series.hasMore, backward: false },
          );
        } else if (kind === "forward" && timestamp !== null) {
          load.current
            .loadOlder(series, new Date(timestamp - shift).toISOString())
            .then((older) => {
              if (alive)
                callback(
                  older.candles.map((x) => toBar(x, shift)),
                  { forward: older.hasMore, backward: false },
                );
            })
            // Offline or rate limited: dragging again retries.
            .catch(() => alive && callback([], { forward: true, backward: false }));
        } else {
          callback([], false);
        }
      },
      subscribeBar: ({ callback }) => {
        stop();
        const update = (fresh: boolean) => {
          load.current
            .loadLatest(series, fresh)
            .then((now) => {
              // A different source or interval can't continue this series.
              if (!alive || now.source !== series.source || now.interval !== series.interval) return;
              if (now.currency !== series.currency) return;
              const shown = c.getDataList();
              const from = shown[shown.length - 1]?.timestamp ?? 0;
              for (const bar of now.candles.map((x) => toBar(x, shift)))
                if (bar.timestamp >= from) callback(bar);
            })
            .catch(() => undefined);
        };
        const timer = setInterval(() => !document.hidden && update(false), LIVE_MS);
        // "Refresh" and the automatic one: the chart follows the price just received.
        const off = onBackendEvent("quotes-updated", () => update(true));
        stop = () => {
          clearInterval(timer);
          off();
        };
      },
      unsubscribeBar: () => stop(),
    });
    return () => {
      alive = false;
      stop();
    };
  }, [series, precision, shift]);

  const rate = Number(series.rate) || 1;
  const mode = magnet ? "weak_magnet" : "normal";
  useEffect(() => {
    const c = chart.current;
    if (!c) return;
    for (const o of c.getOverlays({ groupId: DRAWINGS }))
      if (!drawings.some((d) => d.id === o.id)) c.removeOverlay({ id: o.id });
    for (const d of drawings) {
      const config = {
        id: d.id,
        points: d.points.map((p) => ({ timestamp: new Date(p.t).getTime() + shift, value: p.price * rate })),
        styles: drawingStyles(d),
        extendData: overlayExtra(d),
        visible: !hideDrawings,
        mode,
        ...(d.tool === "horizontal_line" ? { onPressedMoving: () => refreshPriceAxis(c) } : {}),
        onPressedMoveEnd: ({ overlay }: { overlay: Overlay }) => {
          const now = on.current.drawings.find((x) => x.id === d.id);
          const moved = now && readOverlay(overlay, now, rate, shift);
          if (moved && JSON.stringify(moved.points) !== JSON.stringify(now.points)) on.current.onMoved(moved);
        },
        onSelected: () => on.current.onSelect(d.id, true),
        // Still selected for the library after Esc or an undo: it wouldn't say so again.
        onClick: () => on.current.onSelect(d.id, true),
        onDeselected: () => on.current.onSelect(d.id, false),
        onDoubleClick: () => {
          drawingHit.current = performance.now();
          on.current.onEdit({ drawing: d.id });
        },
        // The library deletes on right click; here only the button and the Delete key do.
        onRightClick: (e: { preventDefault?: () => void }) => e.preventDefault?.(),
      } as const;
      if (c.getOverlays({ id: d.id }).length > 0) c.overrideOverlay(config);
      else c.createOverlay({ ...config, name: OVERLAY_OF[d.tool], groupId: DRAWINGS, paneId: CANDLE_PANE });
    }
    refreshPriceAxis(c);
  }, [drawings, hideDrawings, rate, mode, shift]);

  const defaultText = t("asset.drawingDefaultText");
  useEffect(() => {
    const c = chart.current;
    if (!c || !tool) return;
    const id = newDrawingId();
    let done = false;
    const look = { tool, color: drawColor, style: DEFAULT_STYLE, text: tool === "text" ? defaultText : null };
    c.createOverlay({
      id,
      name: OVERLAY_OF[tool],
      paneId: CANDLE_PANE,
      groupId: "drawing",
      mode,
      styles: drawingStyles(look),
      extendData: overlayExtra(look),
      onDrawEnd: ({ overlay }) => {
        done = true;
        const drawn = readOverlay(overlay, { id, coinId: "", ...look }, rate, shift);
        // Out of the library's own event: the saved drawing takes this one's place.
        setTimeout(() => {
          c.removeOverlay({ id });
          on.current.onDrawn(
            drawn?.tool === "brush" ? { ...drawn, points: thinStroke(drawn.points) } : drawn,
          );
        });
      },
      onRightClick: (e) => e.preventDefault?.(),
    });
    return () => {
      if (!done) c.removeOverlay({ id });
    };
  }, [tool, drawColor, mode, rate, shift, defaultText]);

  return <div ref={el} style={{ height: total, width: "100%" }} role="img" aria-label={ariaLabel} />;
}
