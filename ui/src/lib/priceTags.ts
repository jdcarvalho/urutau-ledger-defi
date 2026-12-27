import type { AxisTick, Chart, YAxis } from "klinecharts";
import { logTicks, tickText } from "./logScale";

const CANDLE_PANE = "candle_pane";
export const HORIZONTAL = "urutau_horizontal";
export const LOG_AXIS = "urutau_log";
/** Height of a price tag on the axis, with a pixel between two of them. */
export const TAG = 21;
/** Closer than this to a tag, a number of the axis would be cut by it. */
const TICK_ROOM = 16;

/**
 * Where to put the tags of the horizontal lines so that none covers another or the current
 * price, which stays in place: the ones above it are pushed up, the others down.
 */
export function placeTags(
  lines: { id: string; y: number }[],
  current: number | null,
  height: number,
): Map<string, number> {
  const placed = new Map<string, number>();
  const sorted = lines.filter((l) => l.y >= 0 && l.y <= height).sort((a, b) => a.y - b.y);
  const from = current ?? -Infinity;
  const below = sorted.filter((l) => l.y > from);
  let top = from;
  for (const l of sorted.filter((x) => x.y <= from).reverse()) {
    const y = Math.min(l.y, top - TAG);
    // No room left up there.
    if (y < TAG / 2) below.unshift(l);
    else {
      placed.set(l.id, y);
      top = y;
    }
  }
  let bottom = from;
  for (const l of below) {
    let y = Math.max(l.y, bottom + TAG);
    if (y > height - TAG / 2 && top - TAG >= TAG / 2 && Number.isFinite(top)) {
      y = top - TAG;
      top = y;
    } else bottom = y;
    placed.set(l.id, y);
  }
  return placed;
}

/** The place of every tag on the chart's price axis: the horizontal lines and the current price. */
export function priceTags(c: Chart, axis: YAxis, height: number) {
  const bars = c.getDataList();
  const last = bars[bars.length - 1];
  const current = last ? axis.convertToNicePixel(last.close) : null;
  const lines = c.getOverlays({ paneId: CANDLE_PANE }).flatMap((o) => {
    const price = o.points[0]?.value;
    return o.name === HORIZONTAL && o.visible && price !== undefined
      ? [{ id: o.id, y: axis.convertToPixel(price) }]
      : [];
  });
  return { current, lines: placeTags(lines, current, height) };
}

/** Leaves out the numbers of the axis that a tag would cut; their grid lines stay. */
export function clearTicks(ticks: AxisTick[], tags: number[]): AxisTick[] {
  return ticks.map((k) => (tags.some((y) => Math.abs(y - k.coord) < TICK_ROOM) ? { ...k, text: "" } : k));
}

/** Fewer than this and the evenly spaced prices, which fit a short range, say more. */
const FEW_TICKS = 5;

/** The numbers of a logarithmic axis. */
function logAxisTicks(c: Chart, axis: YAxis, height: number, even: AxisTick[]): AxisTick[] {
  const { from, to } = axis.getRange();
  const precision = c.getSymbol()?.pricePrecision ?? 2;
  const ticks = logTicks(from, to, height).flatMap((v) => {
    const coord = axis.convertToPixel(v);
    // As the library does: none cut by the edges.
    if (coord < TICK_ROOM || coord > height - TICK_ROOM) return [];
    return [{ value: v, coord, text: c.getThousandsSeparator().format(tickText(v, precision)) }];
  });
  return ticks.length < FEW_TICKS && even.length > ticks.length ? even : ticks;
}

/**
 * Rewrites the numbers of the price axis around the tags, now and whenever its range changes.
 * With `log`, also switches the scale.
 */
export function refreshPriceAxis(c: Chart, log?: boolean) {
  c.overrideYAxis({
    paneId: CANDLE_PANE,
    ...(log === undefined ? {} : { name: log ? LOG_AXIS : "normal" }),
    createTicks: ({ defaultTicks: evenTicks, bounding }) => {
      const [axis] = c.getYAxes({ paneId: CANDLE_PANE });
      if (!axis) return evenTicks;
      const defaultTicks =
        axis.name === LOG_AXIS ? logAxisTicks(c, axis, bounding.height, evenTicks) : evenTicks;
      const { current, lines } = priceTags(c, axis, bounding.height);
      return clearTicks(defaultTicks, [...(current === null ? [] : [current]), ...lines.values()]);
    },
  });
}
