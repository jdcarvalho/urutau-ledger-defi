import { beforeEach, describe, expect, it } from "vitest";
import { dragTo, loadSidebar, saveSidebar, SIDEBAR } from "./sidebar";

describe("sidebar size", () => {
  beforeEach(() => localStorage.clear());

  it("follows the drag within the limits and collapses when dragged too narrow", () => {
    const start = { width: 220, collapsed: false };
    expect(dragTo(start, 300)).toEqual({ width: 300, collapsed: false });
    expect(dragTo(start, 900)).toEqual({ width: SIDEBAR.max, collapsed: false });
    expect(dragTo(start, 150)).toEqual({ width: SIDEBAR.min, collapsed: false });
    // The width survives the collapse.
    expect(dragTo({ width: 300, collapsed: false }, 60)).toEqual({ width: 300, collapsed: true });
    expect(dragTo({ width: 300, collapsed: true }, 250)).toEqual({ width: 250, collapsed: false });
  });

  it("is remembered, and a damaged value falls back to the default", () => {
    saveSidebar({ width: 320, collapsed: true });
    expect(loadSidebar()).toEqual({ width: 320, collapsed: true });
    for (const bad of ["{", "null", '{"width":"x"}']) {
      localStorage.setItem("urutau.sidebar", bad);
      expect(loadSidebar()).toEqual({ width: SIDEBAR.initial, collapsed: false });
    }
  });
});
