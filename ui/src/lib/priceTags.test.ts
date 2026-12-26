import { describe, expect, it } from "vitest";
import { TAG, clearTicks, placeTags } from "./priceTags";

const place = (ys: number[], current: number | null, height = 400) => {
  const m = placeTags(
    ys.map((y, i) => ({ id: String(i), y })),
    current,
    height,
  );
  return ys.map((_, i) => m.get(String(i)));
};

describe("price tags", () => {
  it("leaves alone the ones with room", () => {
    expect(place([50, 300], 200)).toEqual([50, 300]);
    expect(place([50, 300], null)).toEqual([50, 300]);
  });

  it("moves away from the current price and from each other", () => {
    expect(place([195, 205], 200)).toEqual([200 - TAG, 200 + TAG]);
    expect(place([199, 198, 100], 200)).toEqual([200 - TAG, 200 - 2 * TAG, 100]);
    expect(place([100, 100], null)).toEqual([100, 100 + TAG]);
  });

  it("changes sides at the edges and skips lines out of sight", () => {
    expect(place([15], 20)).toEqual([20 + TAG]);
    expect(place([395], 390)).toEqual([390 - TAG]);
    expect(place([-5, 401], 200)).toEqual([undefined, undefined]);
  });

  it("hides only the numbers a tag would cut", () => {
    const ticks = [100, 110, 140].map((coord) => ({ coord, value: coord, text: String(coord) }));
    expect(clearTicks(ticks, [112]).map((k) => k.text)).toEqual(["", "", "140"]);
  });
});
