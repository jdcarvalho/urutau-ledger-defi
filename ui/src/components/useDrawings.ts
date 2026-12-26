import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import { errorText } from "../errors";
import { onBackendEvent } from "../events";
import {
  NO_HISTORY,
  applyChanges,
  differences,
  forget,
  record,
  redo as redoStep,
  undo as undoStep,
  type DrawingChange,
  type History,
} from "../lib/history";
import { useApp } from "../store";

interface State {
  drawings: ChartDrawing[];
  history: History;
}

/**
 * The drawings of a coin's chart: shown at once, then saved in the local database. What was done
 * can be undone while the chart is open.
 */
export function useDrawings(coinId: string) {
  const { toast } = useApp();
  const [state, setState] = useState<State>({ drawings: [], history: NO_HISTORY });
  // The latest state, for changes that come before the next render.
  const now = useRef(state);
  // One write at a time: a quick undo can't reach the database before what it undoes.
  const writes = useRef(Promise.resolve());

  const show = useCallback((s: State) => {
    now.current = s;
    setState(s);
  }, []);

  const load = useCallback(
    () =>
      api
        .listDrawings(coinId)
        .then((drawings) => show({ drawings, history: NO_HISTORY }))
        .catch((e) => toast(errorText(e), "error")),
    [coinId, toast, show],
  );
  useEffect(() => void load(), [load]);

  const commit = useCallback(
    (changes: DrawingChange[], history: History) => {
      show({ drawings: applyChanges(now.current.drawings, changes), history });
      writes.current = writes.current
        .then(async () => {
          for (const { before, after } of changes) {
            if (after) await api.saveDrawing(after);
            else if (before) await api.deleteDrawing(before.id);
          }
        })
        // Whatever could not be saved goes back to what the database has.
        .catch((e: unknown) => {
          toast(errorText(e), "error");
          return load();
        });
    },
    [show, load, toast],
  );

  // What another device drew appears here, without losing the undo of the rest.
  useEffect(() => {
    const refresh = (): void => {
      writes.current = writes.current
        .then(async () => {
          const before = now.current;
          const drawings = await api.listDrawings(coinId);
          // Changed meanwhile: reads again after that change is saved.
          if (now.current !== before) return refresh();
          const changed = differences(before.drawings, drawings);
          if (changed.size > 0) show({ drawings, history: forget(before.history, changed) });
        })
        .catch((e: unknown) => toast(errorText(e), "error"));
    };
    return onBackendEvent<{ run: { applied: number } | null }>("urutau-synced", ({ run }) => {
      if (run && run.applied > 0) refresh();
    });
  }, [coinId, show, toast]);

  const save = useCallback(
    (d: ChartDrawing) => {
      const { drawings, history } = now.current;
      const step = [{ before: drawings.find((x) => x.id === d.id) ?? null, after: d }];
      commit(step, record(history, step));
    },
    [commit],
  );
  const remove = useCallback(
    (ids: string[]) => {
      const { drawings, history } = now.current;
      const step = drawings.filter((d) => ids.includes(d.id)).map((d) => ({ before: d, after: null }));
      if (step.length > 0) commit(step, record(history, step));
    },
    [commit],
  );
  const undo = useCallback(() => {
    const r = undoStep(now.current.history);
    if (r) commit(r.apply, r.history);
  }, [commit]);
  const redo = useCallback(() => {
    const r = redoStep(now.current.history);
    if (r) commit(r.apply, r.history);
  }, [commit]);

  return {
    drawings: state.drawings,
    save,
    remove,
    undo,
    redo,
    canUndo: state.history.done.length > 0,
    canRedo: state.history.undone.length > 0,
  };
}
