import type { DrawingTool } from "../bindings/DrawingTool";

/** Toolbar order. */
export const DRAWING_TOOLS: DrawingTool[] = [
  "trend_line",
  "ray",
  "horizontal_line",
  "channel",
  "rectangle",
  "fib_retracement",
  "fib_projection",
  "brush",
  "text",
];

/** Each tool's shape in the chart library; the `urutau_*` ones are in `overlays.ts`. */
export const OVERLAY_OF: Record<DrawingTool, string> = {
  trend_line: "segment",
  ray: "rayLine",
  horizontal_line: "horizontalStraightLine",
  channel: "parallelStraightLine",
  rectangle: "urutau_rectangle",
  fib_retracement: "urutau_fib_retracement",
  fib_projection: "urutau_fib_projection",
  brush: "brush",
  text: "urutau_text",
};

export const DRAWING_COLORS = ["#3d8bfd", "#16c784", "#ea3943", "#ff9600", "#a56eea", "#8a94a8"];

export interface FibLevel {
  ratio: number;
  color: string;
}

export const RETRACEMENT: FibLevel[] = [
  { ratio: 0, color: "#8a94a8" },
  { ratio: 0.236, color: "#ea3943" },
  { ratio: 0.382, color: "#ff9600" },
  { ratio: 0.5, color: "#16c784" },
  { ratio: 0.618, color: "#01b8b7" },
  { ratio: 0.786, color: "#3d8bfd" },
  { ratio: 1, color: "#8a94a8" },
];

export const PROJECTION: FibLevel[] = [
  { ratio: 0, color: "#8a94a8" },
  { ratio: 0.382, color: "#ff9600" },
  { ratio: 0.618, color: "#01b8b7" },
  { ratio: 1, color: "#16c784" },
  { ratio: 1.272, color: "#3d8bfd" },
  { ratio: 1.618, color: "#a56eea" },
  { ratio: 2, color: "#e11d74" },
  { ratio: 2.618, color: "#ea3943" },
];

/** Retracement of the move from `start` to `end`: 0 is where it ended, 1 where it began. */
export function retracementPrice(start: number, end: number, ratio: number): number {
  return end + (start - end) * ratio;
}

/** The move from `start` to `end` repeated from the pullback, times the ratio. */
export function projectionPrice(start: number, end: number, pullback: number, ratio: number): number {
  return pullback + (end - start) * ratio;
}

export function newDrawingId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("");
}

interface Point {
  t: string;
  price: number;
}

/**
 * A brush stroke without the points that don't change its shape (Ramer–Douglas–Peucker, within
 * 0.2% of its size) and with prices of ten digits: hundreds of points become a few dozen.
 */
export function thinStroke(points: Point[], tolerance = 0.002): Point[] {
  const xs = points.map((p) => new Date(p.t).getTime());
  const ys = points.map((p) => p.price);
  const span = (v: number[]) =>
    v.reduce((m, x) => Math.max(m, x), -Infinity) - v.reduce((m, x) => Math.min(m, x), Infinity) || 1;
  const [w, h] = [span(xs), span(ys)];
  const keep = new Set([0, points.length - 1]);
  const pending: [number, number][] = [[0, points.length - 1]];
  for (let range = pending.pop(); range; range = pending.pop()) {
    const [a, b] = range;
    const [dx, dy] = [(xs[b] - xs[a]) / w, (ys[b] - ys[a]) / h];
    const length = Math.hypot(dx, dy);
    let [far, at] = [tolerance, -1];
    for (let i = a + 1; i < b; i++) {
      const [px, py] = [(xs[i] - xs[a]) / w, (ys[i] - ys[a]) / h];
      const along = length === 0 ? 0 : Math.min(1, Math.max(0, (px * dx + py * dy) / length ** 2));
      const d = Math.hypot(px - along * dx, py - along * dy);
      if (d > far) [far, at] = [d, i];
    }
    if (at > 0) {
      keep.add(at);
      pending.push([a, at], [at, b]);
    }
  }
  return points.filter((_, i) => keep.has(i)).map((p) => ({ ...p, price: Number(p.price.toPrecision(10)) }));
}
