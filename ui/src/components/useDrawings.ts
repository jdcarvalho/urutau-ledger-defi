import { useCallback, useEffect, useState } from "react";
import { api } from "../api";
import type { ChartDrawing } from "../bindings/ChartDrawing";
import { errorText } from "../errors";
import { useApp } from "../store";

/** The drawings of a coin's chart: shown at once, then saved in the local database. */
export function useDrawings(coinId: string) {
  const { toast } = useApp();
  const [drawings, setDrawings] = useState<ChartDrawing[]>([]);

  const load = useCallback(
    () =>
      api
        .listDrawings(coinId)
        .then(setDrawings)
        .catch((e) => toast(errorText(e), "error")),
    [coinId, toast],
  );
  useEffect(() => void load(), [load]);

  // Whatever could not be saved goes back to what the database has.
  const failed = useCallback(
    (e: unknown) => {
      toast(errorText(e), "error");
      void load();
    },
    [load, toast],
  );
  const save = useCallback(
    (d: ChartDrawing) => {
      setDrawings((ds) =>
        ds.some((x) => x.id === d.id) ? ds.map((x) => (x.id === d.id ? d : x)) : [...ds, d],
      );
      api.saveDrawing(d).catch(failed);
    },
    [failed],
  );
  const remove = useCallback(
    (ids: string[]) => {
      setDrawings((ds) => ds.filter((x) => !ids.includes(x.id)));
      Promise.all(ids.map((id) => api.deleteDrawing(id))).catch(failed);
    },
    [failed],
  );
  return { drawings, save, remove };
}
