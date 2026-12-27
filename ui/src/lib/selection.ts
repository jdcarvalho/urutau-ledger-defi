import type { Chart, Overlay } from "klinecharts";

type ClickInfo = {
  paneId: string;
  overlay: Overlay | null;
  figureType: string;
  figureIndex: number;
  figure: null;
};

/** The part of the library's own state that says which drawing shows its points. */
interface Internals {
  getChartStore?: () => {
    getClickOverlayInfo?: () => { overlay: Overlay | null };
    setClickOverlayInfo?: (info: ClickInfo, onSelected: () => void, onDeselected: () => void) => void;
  };
}

/**
 * Shows as selected the drawing the app has selected (one just pasted, or none after Esc): the
 * library only selects on a click and has no public call for it. Without it, only the points on
 * the drawing are missing.
 */
export function showSelected(c: Chart, id: string | null, paneId: string) {
  const store = (c as unknown as Internals).getChartStore?.();
  if (!store?.getClickOverlayInfo || !store.setClickOverlayInfo) return;
  const overlay = id ? (c.getOverlays({ id })[0] ?? null) : null;
  if ((store.getClickOverlayInfo().overlay?.id ?? null) === (overlay?.id ?? null)) return;
  const nothing = () => undefined;
  store.setClickOverlayInfo(
    { paneId, overlay, figureType: overlay ? "other" : "none", figureIndex: -1, figure: null },
    nothing,
    nothing,
  );
}
