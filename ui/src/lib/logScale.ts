/** Stands for zero and negative prices, which have no logarithm: far below any real one. */
const FLOOR = 1e-18;

export function toLog(price: number): number {
  return Math.log10(Math.max(price, FLOOR));
}

export function fromLog(log: number): number {
  return 10 ** log;
}

/**
 * The lowest price for a logarithmic axis to show. An indicator (the lower Bollinger band, for
 * one) can go below zero: then the axis starts at half of the lowest candle.
 */
export function lowestShown(from: number, to: number, lows: number[]): number {
  if (from > 0) return from;
  const low = lows.reduce((m, x) => (x > 0 ? Math.min(m, x) : m), Infinity);
  return Number.isFinite(low) ? low / 2 : Math.max(to / 1000, FLOOR);
}

/** From the roundest numbers to the least round. */
const MANTISSAS = [[1], [2, 5], [3], [1.5, 4, 7], [6, 8]];
/** Closer than this, in px, two numbers of the axis are too close. */
const ROOM = 36;

/**
 * Prices to write on a logarithmic axis: 1, 2, 5, 10… with more in between where there is room.
 * Evenly spaced prices, as on the arithmetic one, would pile up at the top.
 */
export function logTicks(from: number, to: number, height: number): number[] {
  if (!(from > 0) || !(to > from) || !(height > 0)) return [];
  const [low, high] = [toLog(from), toLog(to)];
  const place = (v: number) => ((toLog(v) - low) / (high - low)) * height;
  const chosen: number[] = [];
  for (const mantissas of MANTISSAS)
    for (let e = Math.floor(low); e <= Math.floor(high); e++)
      for (const m of mantissas) {
        const v = Number(`${m}e${e}`);
        if (v < from || v > to) continue;
        if (chosen.every((c) => Math.abs(place(c) - place(v)) >= ROOM)) chosen.push(v);
      }
  return chosen.sort((a, b) => a - b);
}

/** A price of the axis with the chart's decimals, or more when it needs them to be itself. */
export function tickText(price: number, precision: number): string {
  let digits = precision;
  while (digits < 18 && Math.abs(Number(price.toFixed(digits)) - price) > price * 1e-6) digits++;
  return price.toFixed(digits);
}

/**
 * A whole drawing dragged on a logarithmic axis. The library adds the same amount to every price,
 * which there changes the shape (and can go below zero): it takes the same proportion instead.
 * Null when only a point was dragged.
 */
export function dragged(before: number[], after: number[], ratio: number): number[] | null {
  if (before.length < 2 || before.length !== after.length || !(ratio > 0)) return null;
  const by = after[0] - before[0];
  const size = Math.max(...before.map(Math.abs), Math.abs(by));
  const together = by !== 0 && before.every((v, i) => Math.abs(after[i] - v - by) <= size * 1e-9);
  return together ? before.map((v) => v * ratio) : null;
}
