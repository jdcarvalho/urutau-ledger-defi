import { useCallback, useEffect, useRef, useState } from "react";
import { api } from "../api";
import { errorText } from "../errors";
import { onBackendEvent } from "../events";
import { loadChartPrefs, saveChartPrefs } from "../lib/candles";
import {
  changedIndicators,
  readIndicators,
  type IndicatorId,
  type IndicatorSetting,
  type IndicatorSettings,
} from "../lib/indicators";
import { useApp } from "../store";

export type IndicatorChanges = Partial<Record<IndicatorId, IndicatorSetting>>;

/**
 * The chart's indicators, the same for every coin. They live in the database (and travel in
 * Urutau Sync); the browser storage only has a copy, to draw the chart before the answer.
 */
export function useIndicators(): [IndicatorSettings, (changes: IndicatorChanges) => void] {
  const { toast } = useApp();
  const [indicators, setIndicators] = useState(() => loadChartPrefs().indicators);
  const now = useRef(indicators);
  // One at a time: reading never crosses a change that is still being saved.
  const queue = useRef(Promise.resolve());

  const show = useCallback((next: IndicatorSettings) => {
    now.current = next;
    setIndicators(next);
    saveChartPrefs({ ...loadChartPrefs(), indicators: next });
  }, []);

  const load = useCallback(() => {
    const read = async (): Promise<void> => {
      const before = now.current;
      const saved = await api.getChartIndicators();
      // Changed meanwhile: that change is next in the queue and wins.
      const kept = now.current === before ? null : now.current;
      if (Object.keys(saved).length > 0) {
        show({ ...readIndicators(saved), ...(kept ? changedSince(before, kept) : {}) });
      } else {
        // Chosen before they were in the database.
        const chosen = changedIndicators(now.current);
        if (Object.keys(chosen).length > 0) await api.saveChartIndicators(chosen);
      }
    };
    queue.current = queue.current.then(read).catch((e: unknown) => toast(errorText(e), "error"));
  }, [show, toast]);

  useEffect(() => {
    load();
    return onBackendEvent<{ run: { applied: number } | null }>("urutau-synced", ({ run }) => {
      if (run && run.applied > 0) load();
    });
  }, [load]);

  const change = useCallback(
    (changes: IndicatorChanges) => {
      show({ ...now.current, ...changes });
      queue.current = queue.current
        .then(() => api.saveChartIndicators(changes))
        .catch((e: unknown) => toast(errorText(e), "error"));
    },
    [show, toast],
  );
  return [indicators, change];
}

function changedSince(before: IndicatorSettings, after: IndicatorSettings): IndicatorChanges {
  return Object.fromEntries(
    Object.entries(after).filter(([id, s]) => before[id as IndicatorId] !== s),
  ) as IndicatorChanges;
}
