import {
  registerIndicator,
  registerOverlay,
  registerYAxis,
  type Chart,
  type Coordinate,
  type OverlayCreateFiguresCallback,
  type OverlayFigure,
} from "klinecharts";
import { atr } from "./atr";
import {
  PROJECTION,
  RETRACEMENT,
  projectionPrice,
  retracementPrice,
  withOpacity,
  type FibLevel,
  type OverlayExtra,
} from "./drawings";
import { fromLog, lowestShown, toLog } from "./logScale";
import { HORIZONTAL, LOG_AXIS, priceTags } from "./priceTags";

/**
 * What the library doesn't have: both Fibonacci tools, rectangle, plain text, a horizontal line
 * that always shows its price, the ATR and a logarithmic scale that works below 1.
 */

const extraOf = (o: { extendData: unknown }) => JSON.parse(String(o.extendData)) as OverlayExtra;

/** Plain text, without the box the library puts behind it. */
const bare = { backgroundColor: "transparent", borderSize: 0 };

const defaults = {
  needDefaultPointFigure: true,
  needDefaultXAxisFigure: true,
  needDefaultYAxisFigure: true,
};

/** A colored line and label per level, from the drawing to the right edge, and the guide line. */
function levelFigures(
  chart: Chart,
  levels: (FibLevel & { price: number; y: number })[],
  guide: Coordinate[],
  width: number,
  fill: number,
): OverlayFigure[] {
  const precision = chart.getSymbol()?.pricePrecision ?? 2;
  const format = (v: string) => chart.getThousandsSeparator().format(v);
  const x = Math.min(...guide.map((c) => c.x));
  const figures: OverlayFigure[] = [];
  levels.forEach((l, i) => {
    const next = levels[i + 1];
    if (next)
      figures.push({
        type: "polygon",
        attrs: {
          coordinates: [
            { x, y: l.y },
            { x: width, y: l.y },
            { x: width, y: next.y },
            { x, y: next.y },
          ],
        },
        styles: { style: "fill", color: withOpacity(next.color, fill) },
        ignoreEvent: true,
      });
  });
  for (const l of levels) {
    figures.push({
      type: "line",
      attrs: {
        coordinates: [
          { x, y: l.y },
          { x: width, y: l.y },
        ],
      },
      styles: { color: l.color },
    });
    figures.push({
      type: "text",
      attrs: {
        // Still readable when the drawing starts before the first candle shown.
        x: Math.max(x, 0) + 4,
        y: l.y,
        text: `${format(String(l.ratio))} (${format(l.price.toFixed(precision))})`,
        baseline: "bottom",
      },
      styles: {
        color: l.color,
        ...bare,
        size: 11,
        paddingLeft: 0,
        paddingTop: 0,
        paddingRight: 0,
        paddingBottom: 2,
      },
      ignoreEvent: true,
    });
  }
  figures.push({
    type: "line",
    attrs: { coordinates: guide },
    styles: { style: "dashed", dashedValue: [4, 4] },
  });
  return figures;
}

const retracement: OverlayCreateFiguresCallback<unknown> = ({
  chart,
  overlay,
  coordinates,
  bounding,
  yAxis,
}) => {
  const [a, b] = overlay.points.map((p) => p.value);
  if (coordinates.length < 2 || a === undefined || b === undefined || !yAxis) return [];
  const { fill, hiddenLevels } = extraOf(overlay);
  const levels = RETRACEMENT.filter((l) => !hiddenLevels.includes(l.ratio)).map((l) => {
    const price = retracementPrice(a, b, l.ratio);
    return { ...l, price, y: yAxis.convertToPixel(price) };
  });
  return levelFigures(chart, levels, coordinates, bounding.width, fill);
};

const projection: OverlayCreateFiguresCallback<unknown> = ({
  chart,
  overlay,
  coordinates,
  bounding,
  yAxis,
}) => {
  const [a, b, c] = overlay.points.map((p) => p.value);
  if (coordinates.length < 2 || a === undefined || b === undefined || !yAxis) return [];
  // Until the third click there is only the move to measure.
  if (coordinates.length < 3 || c === undefined) return { type: "line", attrs: { coordinates } };
  const { fill, hiddenLevels } = extraOf(overlay);
  const levels = PROJECTION.filter((l) => !hiddenLevels.includes(l.ratio)).map((l) => {
    const price = projectionPrice(a, b, c, l.ratio);
    return { ...l, price, y: yAxis.convertToPixel(price) };
  });
  return levelFigures(chart, levels, coordinates, bounding.width, fill);
};

registerOverlay({
  name: "urutau_fib_retracement",
  totalStep: 3,
  ...defaults,
  createPointFigures: retracement,
});
registerOverlay({ name: "urutau_fib_projection", totalStep: 4, ...defaults, createPointFigures: projection });

registerOverlay({
  name: "urutau_rectangle",
  totalStep: 3,
  ...defaults,
  createPointFigures: ({ coordinates: [a, b] }) => {
    if (!a || !b) return [];
    const coordinates = [a, { x: b.x, y: a.y }, b, { x: a.x, y: b.y }];
    return { type: "polygon", attrs: { coordinates }, styles: { style: "stroke_fill" } };
  },
});

registerOverlay({
  name: HORIZONTAL,
  totalStep: 2,
  ...defaults,
  // The library only shows the price of what is selected.
  needDefaultYAxisFigure: false,
  createPointFigures: ({ coordinates: [a], bounding }) =>
    a
      ? {
          type: "line",
          attrs: {
            coordinates: [
              { x: 0, y: a.y },
              { x: bounding.width, y: a.y },
            ],
          },
        }
      : [],
  createYAxisFigures: ({ chart, overlay, coordinates: [a], bounding, yAxis }) => {
    const price = overlay.points[0]?.value;
    if (!a || price === undefined || !yAxis) return [];
    const y = priceTags(chart, yAxis, bounding.height).lines.get(overlay.id);
    if (y === undefined) return [];
    const left = yAxis.isFromZero();
    const text = chart.getThousandsSeparator().format(price.toFixed(chart.getSymbol()?.pricePrecision ?? 2));
    return {
      type: "text",
      attrs: {
        x: left ? 0 : bounding.width,
        y,
        text,
        align: left ? "left" : "right",
        baseline: "middle",
      },
      ignoreEvent: true,
    };
  },
});

registerOverlay({
  name: "urutau_text",
  totalStep: 2,
  needDefaultPointFigure: true,
  createPointFigures: ({ overlay, coordinates: [a] }) =>
    a
      ? {
          type: "text",
          attrs: { x: a.x, y: a.y, text: extraOf(overlay).text, baseline: "bottom" },
          styles: { ...bare, size: extraOf(overlay).textSize, color: overlay.styles?.line?.color },
        }
      : [],
});

// The library's own is log(1 + price), which for a coin worth cents is the arithmetic one.
registerYAxis({
  name: LOG_AXIS,
  minSpan: () => 1e-5,
  valueToRealValue: toLog,
  realValueToValue: fromLog,
  realValueToDisplayValue: fromLog,
  displayValueToRealValue: toLog,
  createRange: ({ chart, defaultRange }) => {
    const shown = chart.getVisibleRange();
    const lows = chart
      .getDataList()
      .slice(Math.max(0, shown.from), shown.to)
      .map((b) => b.low);
    const to = Math.max(defaultRange.to, Number.MIN_VALUE);
    const from = lowestShown(defaultRange.from, to, lows);
    const [realFrom, realTo] = [toLog(from), toLog(to)];
    return {
      from,
      to,
      range: to - from,
      realFrom,
      realTo,
      realRange: realTo - realFrom,
      displayFrom: from,
      displayTo: to,
      displayRange: to - from,
    };
  },
});

registerIndicator<{ atr?: number }, number>({
  name: "ATR",
  shortName: "ATR",
  calcParams: [14],
  figures: [{ key: "atr", title: "ATR: ", type: "line" }],
  calc: (bars, indicator) => atr(bars, indicator.calcParams[0]),
});
