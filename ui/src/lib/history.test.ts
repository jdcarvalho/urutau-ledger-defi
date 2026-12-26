import { describe, expect, it } from "vitest";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import { DEFAULT_STYLE } from "./drawings";
import {
  NO_HISTORY,
  applyChanges,
  differences,
  forget,
  record,
  redo,
  undo,
  type DrawingChange,
} from "./history";

const line = (id: string, price = 1, text: string | null = null): ChartDrawing => ({
  id,
  coinId: "bitcoin",
  tool: text === null ? "horizontal_line" : "text",
  points: [{ t: "2026-12-01T00:00:00Z", price }],
  color: "#3d8bfd",
  text,
  style: DEFAULT_STYLE,
});

describe("drawing history", () => {
  it("undoes and redoes drawing, moving and deleting all", () => {
    let h = NO_HISTORY;
    let ds: ChartDrawing[] = [];
    const change = (step: DrawingChange[]) => {
      h = record(h, step);
      ds = applyChanges(ds, step);
    };
    const go = (f: typeof undo) => {
      const r = f(h);
      if (!r) return false;
      h = r.history;
      ds = applyChanges(ds, r.apply);
      return true;
    };
    change([{ before: null, after: line("a") }]);
    change([{ before: null, after: line("b") }]);
    change([{ before: line("a"), after: line("a", 2) }]);
    change([
      { before: line("a", 2), after: null },
      { before: line("b"), after: null },
    ]);
    expect(ds).toEqual([]);
    go(undo);
    expect(ds).toEqual([line("a", 2), line("b")]);
    go(undo);
    expect(ds).toEqual([line("a"), line("b")]);
    go(redo);
    expect(ds).toEqual([line("a", 2), line("b")]);
    go(undo);
    go(undo);
    go(undo);
    expect(ds).toEqual([]);
    expect(go(undo)).toBe(false);
    // A new change discards what could be redone.
    change([{ before: null, after: line("c") }]);
    expect(go(redo)).toBe(false);
  });

  it("forgets only the steps on drawings another device changed", () => {
    let h = record(NO_HISTORY, [{ before: null, after: line("a") }]);
    h = record(h, [{ before: null, after: line("b") }]);
    const sameDate = { ...line("a"), points: [{ t: "2026-12-01T00:00:00.000Z", price: 1 }] };
    const changed = differences([line("a"), line("b")], [sameDate, line("b", 5), line("c")]);
    expect([...changed].sort()).toEqual(["b", "c"]);
    expect(forget(h, changed).done).toEqual([[{ before: null, after: line("a") }]]);
  });

  it("takes typing a text as one step", () => {
    let h = record(NO_HISTORY, [{ before: null, after: line("t", 1, "Text") }]);
    h = record(h, [{ before: line("t", 1, "Text"), after: line("t", 1, "a") }]);
    h = record(h, [{ before: line("t", 1, "a"), after: line("t", 1, "ab") }]);
    expect(h.done).toHaveLength(2);
    expect(undo(h)?.apply[0].after?.text).toBe("Text");
  });
});
