import { describe, expect, it } from "vitest";
import { STEP, pastePlace } from "./clipboard";

const area = { width: 800, height: 400 };
const line = [
  { x: 100, y: 100 },
  { x: 200, y: 50 },
];

describe("pasting a drawing", () => {
  it("goes beside the original", () => {
    expect(pastePlace(line, area, 30)).toEqual([
      { x: 130, y: 100 + STEP },
      { x: 230, y: 50 + STEP },
    ]);
  });

  it("goes to the middle, with the same shape, on another chart or out of sight", () => {
    const middle = [
      { x: 350, y: 225 },
      { x: 450, y: 175 },
    ];
    expect(pastePlace(line, area, null)).toEqual(middle);
    const away = line.map((p) => ({ ...p, x: p.x - 5000 }));
    expect(pastePlace(away, area, 30)).toEqual(middle);
  });

  it("a horizontal line is in sight wherever it was clicked", () => {
    expect(pastePlace([{ x: -900, y: 100 }], area, 30, true)).toEqual([{ x: -870, y: 100 + STEP }]);
    expect(pastePlace([{ x: 10, y: 900 }], area, 30, true)).toEqual([{ x: 400, y: 200 }]);
  });
});
