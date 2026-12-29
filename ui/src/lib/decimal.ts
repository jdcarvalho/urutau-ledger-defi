// Minimal exact decimal helpers on strings (BigInt-scaled). Money never goes through floats here.

const SCALE = 18;
const ONE = 10n ** BigInt(SCALE);
const DEC_RE = /^-?\d+(\.\d+)?$/;

export function isDecimal(s: string | null | undefined): s is string {
  return typeof s === "string" && DEC_RE.test(s.trim());
}

function toScaled(s: string): bigint {
  const t = s.trim();
  if (!DEC_RE.test(t)) throw new Error(`invalid decimal: ${s}`);
  const neg = t.startsWith("-");
  const [int, frac = ""] = (neg ? t.slice(1) : t).split(".");
  const f = (frac + "0".repeat(SCALE)).slice(0, SCALE);
  const v = BigInt(int) * ONE + BigInt(f || "0");
  return neg ? -v : v;
}

function fromScaled(v: bigint): string {
  const neg = v < 0n;
  const a = neg ? -v : v;
  const int = a / ONE;
  const frac = (a % ONE).toString().padStart(SCALE, "0").replace(/0+$/, "");
  const s = frac ? `${int}.${frac}` : `${int}`;
  return neg && s !== "0" ? `-${s}` : s;
}

/** -1, 0 or 1. */
export function sign(s: string | null | undefined): -1 | 0 | 1 {
  if (!isDecimal(s)) return 0;
  const v = toScaled(s);
  return v === 0n ? 0 : v < 0n ? -1 : 1;
}

export function cmp(a: string, b: string): -1 | 0 | 1 {
  const x = toScaled(a);
  const y = toScaled(b);
  return x === y ? 0 : x < y ? -1 : 1;
}

export function add(a: string, b: string): string {
  return fromScaled(toScaled(a) + toScaled(b));
}

export function sub(a: string, b: string): string {
  return fromScaled(toScaled(a) - toScaled(b));
}

export function neg(a: string): string {
  return fromScaled(-toScaled(a));
}

export function abs(a: string): string {
  const v = toScaled(a);
  return fromScaled(v < 0n ? -v : v);
}

/** a / b truncated to 18 decimal places; null when b is zero. */
export function div(a: string, b: string): string | null {
  const y = toScaled(b);
  if (y === 0n) return null;
  return fromScaled((toScaled(a) * ONE) / y);
}

/**
 * Normalizes user input to a plain decimal string: accepts "0,05", "1.234,56", "1234.56", " 10 ".
 * Returns null when the text is not a number.
 */
export function parseInput(text: string): string | null {
  let t = text.trim().replace(/\s/g, "");
  if (!t) return null;
  if (t.includes(",")) {
    t = t.replace(/\./g, "").replace(",", ".");
  }
  return DEC_RE.test(t) ? t.replace(/^(-?)0+(\d)/, "$1$2") : null;
}

/** a × b (18 decimal places, truncated). */
export function mul(a: string, b: string): string {
  return fromScaled((toScaled(a) * toScaled(b)) / ONE);
}

/** Cuts to `dp` decimal places, toward zero (never rounds up). */
export function trunc(a: string, dp: number): string {
  const unit = 10n ** BigInt(SCALE - dp);
  return fromScaled((toScaled(a) / unit) * unit);
}

/** Rounds to `dp` decimal places (half away from zero). */
export function round(a: string, dp: number): string {
  const v = toScaled(a);
  const unit = 10n ** BigInt(SCALE - dp);
  const half = unit / 2n;
  const r = v < 0n ? -(((-v + half) / unit) * unit) : ((v + half) / unit) * unit;
  return fromScaled(r);
}

export function sum(values: Array<string | null | undefined>): string {
  return values.reduce<string>((acc, v) => (isDecimal(v) ? add(acc, v) : acc), "0");
}

export function min(a: string, b: string): string {
  return cmp(a, b) <= 0 ? a : b;
}

export function max(a: string, b: string): string {
  return cmp(a, b) >= 0 ? a : b;
}
