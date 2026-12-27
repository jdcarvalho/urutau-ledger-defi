import type { ChartDrawing } from "../bindings/ChartDrawing";

export interface Spot {
  x: number;
  y: number;
}

/** A copied drawing and its shape on the screen, in px, to paste on another coin's chart. */
export interface Copied {
  drawing: ChartDrawing;
  shape: Spot[];
}

// Outlives the chart: it is copied from one coin and pasted on another.
let copied: Copied | null = null;
export const getCopied = () => copied;
export function setCopied(c: Copied | null) {
  copied = c;
}

/** How far from the original a copy goes, in px. */
export const STEP = 24;

/**
 * Where a pasted drawing goes: beside the original while that is in sight, else in the middle of
 * the chart. `beside` is how far to the side, or null away from the original's chart.
 */
export function pastePlace(
  shape: Spot[],
  area: { width: number; height: number },
  beside: number | null,
  horizontal = false,
): Spot[] {
  const span = (v: number[]) => [Math.min(...v), Math.max(...v)];
  const [left, right] = span(shape.map((p) => p.x));
  const [top, bottom] = span(shape.map((p) => p.y));
  if (beside !== null) {
    const seen =
      top + STEP < area.height &&
      bottom + STEP > 0 &&
      // A horizontal line crosses the whole chart, wherever it was clicked.
      (horizontal || (left + beside < area.width && right + beside > 0));
    if (seen) return shape.map((p) => ({ x: p.x + beside, y: p.y + STEP }));
  }
  const [dx, dy] = [(area.width - left - right) / 2, (area.height - top - bottom) / 2];
  return shape.map((p) => ({ x: p.x + dx, y: p.y + dy }));
}
