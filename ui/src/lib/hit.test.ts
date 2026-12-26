import { describe, expect, it } from "vitest";
import { fromDateField, toDateField, withOpacity } from "./drawings";
import { segmentDistance } from "./hit";

describe("double click on the chart", () => {
  it("measures the distance to a line, not to the points it joins", () => {
    const [a, b] = [
      { x: 0, y: 0 },
      { x: 10, y: 0 },
    ];
    expect(segmentDistance({ x: 5, y: 3 }, a, b)).toBe(3);
    expect(segmentDistance({ x: 13, y: 4 }, a, b)).toBe(5);
    expect(segmentDistance({ x: 3, y: 4 }, a, a)).toBe(5);
  });
});

describe("drawing properties", () => {
  it("edits dates in UTC days or local time", () => {
    const t = "2026-12-01T15:30:00.000Z";
    expect(toDateField(t, true)).toBe("2026-12-01");
    expect(fromDateField("2026-12-01", true)).toBe("2026-12-01T00:00:00.000Z");
    expect(fromDateField(toDateField(t, false), false)).toBe(t);
    expect(fromDateField("", true)).toBeNull();
    expect(fromDateField("", false)).toBeNull();
  });

  it("writes the opacity after the color", () => {
    expect(withOpacity("#3d8bfd", 15)).toBe("#3d8bfd26");
    expect(withOpacity("#3d8bfd", 0)).toBe("#3d8bfd00");
    expect(withOpacity("#3d8bfd", 100)).toBe("#3d8bfdff");
  });
});
