/** Sidebar size on this computer (it depends on the screen, so it is not synced or exported). */
const KEY = "urutau.sidebar";

export const SIDEBAR = { min: 180, max: 400, initial: 220, collapsed: 68 } as const;
/** Dragging the edge below this width collapses the sidebar to icons. */
const COLLAPSE_BELOW = 130;

export interface SidebarSize {
  /** Width when expanded; kept while collapsed so expanding brings it back. */
  width: number;
  collapsed: boolean;
}

export const clampWidth = (w: number) => Math.round(Math.min(SIDEBAR.max, Math.max(SIDEBAR.min, w)));

/** Size after the edge is dragged to `x` pixels from the left of the sidebar. */
export function dragTo(size: SidebarSize, x: number): SidebarSize {
  return x < COLLAPSE_BELOW ? { ...size, collapsed: true } : { width: clampWidth(x), collapsed: false };
}

export function loadSidebar(): SidebarSize {
  try {
    const v = JSON.parse(localStorage.getItem(KEY) ?? "{}") as Partial<SidebarSize> | null;
    return {
      width: typeof v?.width === "number" ? clampWidth(v.width) : SIDEBAR.initial,
      collapsed: v?.collapsed === true,
    };
  } catch {
    return { width: SIDEBAR.initial, collapsed: false };
  }
}

export function saveSidebar(size: SidebarSize) {
  try {
    localStorage.setItem(KEY, JSON.stringify(size));
  } catch {
    // Storage unavailable: the size lasts until the app closes.
  }
}
