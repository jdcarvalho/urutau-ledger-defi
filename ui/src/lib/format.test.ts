import { describe, expect, it } from "vitest";
import {
  MASK,
  direction,
  formatCrypto,
  formatFiat,
  formatHealthFactor,
  formatPct,
  formatPrice,
  formatSignedFiat,
  formatSignedUnit,
  formatUnit,
  maskIf,
  minutesSince,
} from "./format";

const nbsp = (s: string) => s.replace(/[\u00a0\u202f]/g, " ");

describe("fiat formatting", () => {
  it("formats BRL in pt-BR as R$ 1.234,56", () => {
    expect(nbsp(formatFiat("1234.56", "BRL", "pt-BR"))).toBe("R$ 1.234,56");
  });
  it("formats USD in en", () => {
    expect(formatFiat("1234.5", "USD", "en")).toBe("$1,234.50");
  });
  it("uses a true minus sign for negatives", () => {
    expect(nbsp(formatFiat("-10", "BRL", "pt-BR"))).toBe("−R$ 10,00");
  });
  it("returns a dash for missing values", () => {
    expect(formatFiat(null, "BRL", "pt-BR")).toBe("—");
  });
  it("keeps significant digits for tiny prices", () => {
    expect(nbsp(formatPrice("0.00001234", "USD", "en"))).toBe("$0.00001234");
  });
  it("does not throw for non-ISO units like USDT (falls back to ticker)", () => {
    expect(nbsp(formatFiat("1234.5", "USDT", "pt-BR"))).toBe("1.234,50 USDT");
    expect(nbsp(formatPrice("0.5", "USDT", "en"))).toBe("0.5 USDT");
    expect(nbsp(formatPrice("65000", "USDT", "en"))).toBe("65,000.00 USDT");
    expect(nbsp(formatSignedFiat("-10", "USDT", "en"))).toBe("▼ −10 USDT");
  });
});

describe("crypto formatting", () => {
  it("shows up to 8 decimals without trailing zeros", () => {
    expect(formatCrypto("0.05000000", "pt-BR")).toBe("0,05");
    expect(formatCrypto("0.00000001", "en")).toBe("0.00000001");
    expect(formatCrypto("1.123456789", "en")).toBe("1.12345679");
    expect(formatCrypto("12345.5", "pt-BR")).toBe("12.345,5");
  });
  it("appends the ticker in unit formatting", () => {
    expect(formatUnit("0.32125", "BTC", "pt-BR")).toBe("0,32125 BTC");
    expect(nbsp(formatUnit("100", "BRL", "pt-BR"))).toBe("R$ 100,00");
  });
});

describe("signed values always carry sign and arrow", () => {
  it("percent up/down/flat", () => {
    expect(formatPct("2.5", "pt-BR")).toBe("▲ +2,50%");
    expect(formatPct("-1.2", "pt-BR")).toBe("▼ −1,20%");
    expect(formatPct("0", "en")).toBe("0.00%");
    expect(formatPct(null, "en")).toBe("—");
  });
  it("signed fiat", () => {
    expect(nbsp(formatSignedFiat("7700", "USD", "en"))).toBe("▲ +$7,700.00");
    expect(nbsp(formatSignedFiat("-4000", "BRL", "pt-BR"))).toBe("▼ −R$ 4.000,00");
  });
  it("signed crypto unit", () => {
    expect(formatSignedUnit("0.02125", "BTC", "pt-BR")).toBe("▲ +0,02125 BTC");
    expect(formatSignedUnit("-0.026", "BTC", "en")).toBe("▼ −0.026 BTC");
  });
  it("direction from decimal strings without floats", () => {
    expect(direction("0.000000000000000001")).toBe("up");
    expect(direction("-0.0")).toBe("flat");
    expect(direction("-3")).toBe("down");
  });
});

describe("health factor", () => {
  it("is truncated, never rounded up, like on Aave", () => {
    expect(formatHealthFactor("1.478912510926917734", "pt-BR")).toBe("1,47");
    expect(formatHealthFactor("1.196", "en")).toBe("1.19");
    expect(formatHealthFactor("0.99999", "en")).toBe("0.99");
    expect(formatHealthFactor("1.5", "en")).toBe("1.50");
    expect(formatHealthFactor(null, "en")).toBe("—");
  });
});

describe("privacy mode", () => {
  it("masks values with ••••", () => {
    expect(maskIf(true, "R$ 1.234,56")).toBe(MASK);
    expect(MASK).toBe("••••");
    expect(maskIf(false, "R$ 1,00")).toBe("R$ 1,00");
  });
});

describe("relative time", () => {
  it("computes minutes since", () => {
    const now = Date.parse("2026-12-05T12:10:00Z");
    expect(minutesSince("2026-12-05T12:07:00Z", now)).toBe(3);
    expect(minutesSince(null, now)).toBeNull();
  });
});
