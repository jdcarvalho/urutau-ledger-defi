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
