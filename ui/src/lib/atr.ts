interface Hlc {
  high: number;
  low: number;
  close: number;
}

/** Average true range with Wilder's smoothing; the library doesn't have it. */
export function atr(bars: Hlc[], period: number): { atr?: number }[] {
  let sum = 0;
  let prev = 0;
  return bars.map((b, i) => {
    const last = bars[i - 1]?.close ?? b.close;
    const range = Math.max(b.high - b.low, Math.abs(b.high - last), Math.abs(b.low - last));
    if (i < period) sum += range;
    if (i < period - 1) return {};
    prev = i === period - 1 ? sum / period : (prev * (period - 1) + range) / period;
    return { atr: prev };
  });
}
