// Display formatting. Values arrive as decimal strings; Intl formats strings exactly where the
// engine supports it (Intl.NumberFormat v3) and only for display otherwise.
import { isDecimal, sign, trunc } from "./decimal";

export const MASK = "••••";
const FIATS = new Set(["BRL", "USD", "EUR", "GBP", "JPY", "CAD", "AUD", "CHF", "ARS", "MXN"]);

export function isFiat(code: string): boolean {
  return FIATS.has(code.toUpperCase());
}

type Num = string | number | null | undefined;

const cache = new Map<string, Intl.NumberFormat>();
function nf(locale: string, opts: Intl.NumberFormatOptions): Intl.NumberFormat {
  const key = locale + JSON.stringify(opts);
  let f = cache.get(key);
  if (!f) {
    f = new Intl.NumberFormat(locale, opts);
    cache.set(key, f);
  }
  return f;
}

function fmt(f: Intl.NumberFormat, v: string | number): string {
  // Intl accepts decimal strings (exact) in modern engines; the cast keeps older typings happy.
  return f.format(v as unknown as number);
}

/** Intl only accepts well-formed ISO 4217 codes (3 letters); "USDT" would throw a RangeError. */
function isIsoCode(code: string): boolean {
  return /^[A-Za-z]{3}$/.test(code);
}

/** Fallback for non-ISO units (stablecoins etc.): "1.234,56 USDT". */
function withTicker(f: Intl.NumberFormat, v: string | number, unit: string): string {
  return `${fmt(f, v)} ${unit}`;
}

const MINUS = "−";
const fixMinus = (s: string) => s.replace(/^-/, MINUS).replace(/(\s|^)-/, `$1${MINUS}`);

export function maskIf(privacy: boolean, text: string): string {
  return privacy ? MASK : text;
}

/** R$ 1.234,56 */
export function formatFiat(v: Num, currency: string, locale: string): string {
  if (v === null || v === undefined || v === "") return "—";
  if (!isIsoCode(currency)) {
    return fixMinus(
      withTicker(nf(locale, { minimumFractionDigits: 2, maximumFractionDigits: 2 }), v, currency),
    );
  }
  return fixMinus(
    fmt(nf(locale, { style: "currency", currency, minimumFractionDigits: 2, maximumFractionDigits: 2 }), v),
  );
}

/** Prices can be tiny (0,000012): keep significant digits below 1. */
export function formatPrice(v: Num, currency: string, locale: string): string {
  if (v === null || v === undefined || v === "") return "—";
  const small = typeof v === "string" ? /^-?0\.0/.test(v) || /^-?0\.\d/.test(v) : Math.abs(v) < 1;
  if (!small) return formatFiat(v, currency, locale);
  if (!isIsoCode(currency)) {
    return fixMinus(
      withTicker(nf(locale, { minimumFractionDigits: 2, maximumSignificantDigits: 6 }), v, currency),
    );
  }
  return fixMinus(
    fmt(
      nf(locale, { style: "currency", currency, minimumFractionDigits: 2, maximumSignificantDigits: 6 }),
      v,
    ),
  );
}

/** Crypto quantities: up to 8 decimal places, no trailing zeros. */
export function formatCrypto(v: Num, locale: string, maxDecimals = 8): string {
  if (v === null || v === undefined || v === "") return "—";
  return fixMinus(fmt(nf(locale, { minimumFractionDigits: 0, maximumFractionDigits: maxDecimals }), v));
}

/** Plain number with a fixed number of decimals (percent shares, leverage). */
export function formatNumber(v: Num, locale: string, decimals = 2): string {
  if (v === null || v === undefined || v === "") return "—";
  return fixMinus(fmt(nf(locale, { minimumFractionDigits: decimals, maximumFractionDigits: decimals }), v));
}

/**
 * Health factor with 2 decimals, truncated like Aave's own site: 1.479 is "1.47". A risk number
 * must never look safer than it is.
 */
export function formatHealthFactor(v: string | null | undefined, locale: string): string {
  return formatNumber(isDecimal(v) ? trunc(v, 2) : null, locale, 2);
}

export type Direction = "up" | "down" | "flat";

export function direction(v: Num): Direction {
  if (v === null || v === undefined || v === "") return "flat";
  const s = typeof v === "number" ? Math.sign(v) : sign(v);
  return s > 0 ? "up" : s < 0 ? "down" : "flat";
}

const ARROW: Record<Direction, string> = { up: "▲", down: "▼", flat: "" };

/** "▲ +2,50%" / "▼ −1,20%" — sign and arrow, never color only. */
export function formatPct(v: Num, locale: string, decimals = 2): string {
  if (v === null || v === undefined || v === "") return "—";
  const d = direction(v);
  const body = fmt(
    nf(locale, {
      minimumFractionDigits: decimals,
      maximumFractionDigits: decimals,
      signDisplay: "exceptZero",
    }),
    v,
  );
  return `${ARROW[d] ? ARROW[d] + " " : ""}${fixMinus(body)}%`;
}

/** "▲ +R$ 10,00" for P&L and 24h change values. */
export function formatSignedFiat(v: Num, currency: string, locale: string): string {
  if (v === null || v === undefined || v === "") return "—";
  if (!isIsoCode(currency)) return formatSignedUnit(v, currency, locale);
  const d = direction(v);
  const body = fmt(
    nf(locale, {
      style: "currency",
      currency,
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
      signDisplay: "exceptZero",
    }),
    v,
  );
  return `${ARROW[d] ? ARROW[d] + " " : ""}${fixMinus(body)}`;
}

/** Signed crypto amount with unit: "▲ +0,02125 BTC". */
export function formatSignedUnit(v: Num, unit: string, locale: string): string {
  if (isFiat(unit)) return formatSignedFiat(v, unit, locale);
  if (v === null || v === undefined || v === "") return "—";
  const d = direction(v);
  const body = fmt(nf(locale, { maximumFractionDigits: 8, signDisplay: "exceptZero" }), v);
  return `${ARROW[d] ? ARROW[d] + " " : ""}${fixMinus(body)} ${unit}`;
}

/** Value in a display unit: fiat with symbol, crypto with ticker. */
export function formatUnit(v: Num, unit: string, locale: string): string {
  if (isFiat(unit)) return formatFiat(v, unit, locale);
  if (v === null || v === undefined || v === "") return "—";
  return `${formatCrypto(v, locale)} ${unit}`;
}

/** Compact market cap: R$ 1,2 tri. */
export function formatCompact(v: Num, currency: string, locale: string): string {
  if (v === null || v === undefined || v === "") return "—";
  if (!isIsoCode(currency)) {
    return withTicker(nf(locale, { notation: "compact", maximumFractionDigits: 2 }), v, currency);
  }
  return fmt(nf(locale, { style: "currency", currency, notation: "compact", maximumFractionDigits: 2 }), v);
}

export function formatDate(iso: string | null | undefined, locale: string, withTime = true): string {
  if (!iso) return "—";
  // A bare date ("2026-12-19") is a calendar day: read it as local midnight, not UTC (which
  // would show the day before in Brazil).
  const day = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso);
  const d = day ? new Date(Number(day[1]), Number(day[2]) - 1, Number(day[3])) : new Date(iso);
  return d.toLocaleString(
    locale,
    withTime ? { dateStyle: "short", timeStyle: "short" } : { dateStyle: "short" },
  );
}

/** Minutes elapsed since `iso` (for "Atualizado há X min"). */
export function minutesSince(iso: string | null | undefined, now = Date.now()): number | null {
  if (!iso) return null;
  return Math.max(0, Math.floor((now - new Date(iso).getTime()) / 60000));
}

export function shortAddress(a: string): string {
  return a.length > 12 ? `${a.slice(0, 6)}…${a.slice(-4)}` : a;
}
