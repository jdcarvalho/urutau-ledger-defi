import type { ChartDrawing } from "../bindings/ChartDrawing";

/** A drawing before and after a change: null before it is drawn and after it is deleted. */
export interface DrawingChange {
  before: ChartDrawing | null;
  after: ChartDrawing | null;
}

/** Each step undoes as a whole ("delete all" is a single one). */
export interface History {
  done: DrawingChange[][];
  undone: DrawingChange[][];
}

export const NO_HISTORY: History = { done: [], undone: [] };
const MAX_STEPS = 100;

/** Only the text differs: typing it is one step, not one per letter. */
function isTyping({ before, after }: DrawingChange): boolean {
  return (
    before !== null &&
    after !== null &&
    before.text !== after.text &&
    before.color === after.color &&
    JSON.stringify(before.points) === JSON.stringify(after.points)
  );
}

export function record(h: History, step: DrawingChange[]): History {
  const last = h.done[h.done.length - 1];
  if (last?.length === 1 && step.length === 1 && isTyping(last[0]) && isTyping(step[0])) {
    if (last[0].after?.id === step[0].after?.id) {
      const joined = [{ before: last[0].before, after: step[0].after }];
      return { done: [...h.done.slice(0, -1), joined], undone: [] };
    }
  }
  return { done: [...h.done, step].slice(-MAX_STEPS), undone: [] };
}

/** The changes to apply to go back one step, and the history after it. Null with nothing to undo. */
export function undo(h: History): { apply: DrawingChange[]; history: History } | null {
  const step = h.done[h.done.length - 1];
  if (!step) return null;
  return {
    apply: step.map(({ before, after }) => ({ before: after, after: before })),
    history: { done: h.done.slice(0, -1), undone: [...h.undone, step] },
  };
}

export function redo(h: History): { apply: DrawingChange[]; history: History } | null {
  const step = h.undone[h.undone.length - 1];
  if (!step) return null;
  return { apply: step, history: { done: [...h.done, step], undone: h.undone.slice(0, -1) } };
}

export function applyChanges(drawings: ChartDrawing[], changes: DrawingChange[]): ChartDrawing[] {
  let next = drawings;
  for (const { before, after } of changes) {
    const id = (after ?? before)?.id;
    if (!after) next = next.filter((d) => d.id !== id);
    else if (next.some((d) => d.id === id)) next = next.map((d) => (d.id === id ? after : d));
    else next = [...next, after];
  }
  return next;
}

/** Drops what was done to drawings another device changed: undoing it would bring old data back. */
export function forget(h: History, ids: Set<string>): History {
  const keep = (steps: DrawingChange[][]) =>
    steps
      .map((step) => step.filter(({ before, after }) => !ids.has((after ?? before)?.id ?? "")))
      .filter((step) => step.length > 0);
  return { done: keep(h.done), undone: keep(h.undone) };
}

/** Ids that were added, removed or changed between two lists. */
export function differences(a: ChartDrawing[], b: ChartDrawing[]): Set<string> {
  const text = (ds: ChartDrawing[]) => new Map(ds.map((d) => [d.id, canonical(d)]));
  const [x, y] = [text(a), text(b)];
  return new Set([...x.keys(), ...y.keys()].filter((id) => x.get(id) !== y.get(id)));
}

/** Dates come back from the database without the zero milliseconds. */
function canonical(d: ChartDrawing): string {
  const points = d.points.map((p) => [new Date(p.t).getTime(), p.price]);
  return JSON.stringify([d.coinId, d.tool, d.color, d.text, d.style, points]);
}
