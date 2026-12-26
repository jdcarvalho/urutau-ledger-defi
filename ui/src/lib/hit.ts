import type { Chart, Coordinate } from "klinecharts";
import { INDICATOR_IDS, type IndicatorId } from "./indicators";

const CANDLE_PANE = "candle_pane";
/** How far from a line, in px, a click still counts as on it. */
const REACH = 7;

/** Distance from a point to the segment between two others. */
export function segmentDistance(p: Coordinate, a: Coordinate, b: Coordinate): number {
  const [dx, dy] = [b.x - a.x, b.y - a.y];
  const length = dx * dx + dy * dy;
  const along = length === 0 ? 0 : Math.min(1, Math.max(0, ((p.x - a.x) * dx + (p.y - a.y) * dy) / length));
  return Math.hypot(p.x - a.x - along * dx, p.y - a.y - along * dy);
}

/**
 * The indicator at a place of the window: the one that owns the pane or, over the candles, the
 * one with the nearest line. The library has no event for that.
 */
export function indicatorAt(c: Chart, clientX: number, clientY: number): IndicatorId | null {
  let [found, best]: [IndicatorId | null, number] = [null, REACH];
  for (const indicator of c.getIndicators()) {
    const id = INDICATOR_IDS.find((x) => x === indicator.name);
    const { paneId, result, figures } = indicator;
    const box = c.getDom(paneId, "main")?.getBoundingClientRect();
    if (!id || !box) continue;
    const p = { x: clientX - box.left, y: clientY - box.top };
    if (p.x < 0 || p.y < 0 || p.x > box.width || p.y > box.height) continue;
    if (paneId !== CANDLE_PANE) return id;
    const at = (c.convertFromPixel([{ x: p.x }], { paneId }) as { dataIndex?: number }[])[0]?.dataIndex;
    if (at === undefined) continue;
    for (const { key, type } of figures) {
      const place = (i: number): Coordinate | null => {
        const value = (result[i] as Record<string, unknown> | undefined)?.[key];
        if (typeof value !== "number") return null;
        const [q] = c.convertToPixel([{ dataIndex: i, value }], { paneId }) as Partial<Coordinate>[];
        return q?.x === undefined || q.y === undefined ? null : { x: q.x, y: q.y };
      };
      for (const i of [at - 1, at, at + 1]) {
        const a = place(i);
        // Dots stand alone; a line goes on to the next candle.
        const b = type === "line" ? place(i + 1) : a;
        if (!a || !b) continue;
        const d = segmentDistance(p, a, b);
        if (d < best) [found, best] = [id, d];
      }
    }
  }
  return found;
}
