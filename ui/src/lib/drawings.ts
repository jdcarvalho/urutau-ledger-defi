import type { ChartDrawing } from "../bindings/ChartDrawing";
import type { DrawingStyle } from "../bindings/DrawingStyle";
import type { DrawingTool } from "../bindings/DrawingTool";
import type { LineDash } from "../bindings/LineDash";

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
  horizontal_line: "urutau_horizontal",
  channel: "parallelStraightLine",
  rectangle: "urutau_rectangle",
  fib_retracement: "urutau_fib_retracement",
  fib_projection: "urutau_fib_projection",
  brush: "brush",
  text: "urutau_text",
};

export const DRAWING_COLORS = ["#3d8bfd", "#16c784", "#ea3943", "#ff9600", "#a56eea", "#8a94a8"];

/** Same as the default in `crates/core/src/api.rs`. */
export const DEFAULT_STYLE: DrawingStyle = {
  width: 1.5,
  dash: "solid",
  fill: null,
  textSize: 13,
  hiddenLevels: [],
};
export const LINE_WIDTHS = [1, 1.5, 2, 3, 4, 5];
export const LINE_DASHES: LineDash[] = ["solid", "dashed", "dotted"];

/** Opacity of the filling, in %, of the tools that have one. */
export const DEFAULT_FILL: Partial<Record<DrawingTool, number>> = {
  rectangle: 15,
  fib_retracement: 8,
  fib_projection: 8,
};

export function isColor(v: unknown): v is string {
  return typeof v === "string" && /^#[0-9a-f]{6}$/i.test(v);
}

/** `#rrggbb` with an opacity in %. */
export function withOpacity(color: string, percent: number): string {
  return (
    color +
    Math.round((percent * 255) / 100)
      .toString(16)
      .padStart(2, "0")
  );
}

/** A line's style in the chart library. */
export function lineStyle(width: number, dash: LineDash) {
  return {
    size: width,
    style: dash === "solid" ? ("solid" as const) : ("dashed" as const),
    dashedValue: dash === "dotted" ? [width, width * 2] : [width * 4, width * 3],
  };
}

/** What the shapes in `overlays.ts` need to know about a drawing besides its points. */
export interface OverlayExtra {
  text: string;
  textSize: number;
  fill: number;
  hiddenLevels: number[];
}

/** As text: the library merges lists item by item, and a shorter one would keep the old end. */
export function overlayExtra({ tool, text, style }: Pick<ChartDrawing, "tool" | "text" | "style">): string {
  const extra: OverlayExtra = {
    text: text ?? "",
    textSize: style.textSize,
    fill: style.fill ?? DEFAULT_FILL[tool] ?? 0,
    hiddenLevels: style.hiddenLevels,
  };
  return JSON.stringify(extra);
}

/** The value of a date field for a point: the day in UTC for daily candles, else the local time. */
export function toDateField(t: string, daily: boolean): string {
  const d = new Date(t);
  if (daily) return d.toISOString().slice(0, 10);
  return new Date(d.getTime() - d.getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
}

/** Null when it isn't a date. */
export function fromDateField(value: string, daily: boolean): string | null {
  const d = new Date(daily ? `${value}T00:00:00Z` : value);
  return Number.isNaN(d.getTime()) ? null : d.toISOString();
}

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
 * `height` is where a price is on the scale it was drawn on.
 */
export function thinStroke(
  points: Point[],
  height: (price: number) => number = (p) => p,
  tolerance = 0.002,
): Point[] {
  const xs = points.map((p) => new Date(p.t).getTime());
  const ys = points.map((p) => height(p.price));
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
