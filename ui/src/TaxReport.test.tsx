import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

import App from "./App";
import { appLoaded } from "./test-app";
import "./i18n";
import { formatDate } from "./lib/format";
import { resetMock } from "./mock/backend";
import { defaultTaxYear, taxReportEnabled } from "./screens/TaxReport";
import type { Settings } from "./bindings/Settings";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const flush = () => act(() => new Promise((r) => setTimeout(r, 30)));

let host: HTMLDivElement;
beforeAll(() => {
  window.matchMedia ??= (() => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  })) as never;
});
afterEach(() => {
  localStorage.clear();
  host?.remove();
  resetMock();
});

const byText = (text: string) =>
  Array.from(document.querySelectorAll("button, a")).find((b) => b.textContent?.includes(text)) as
    HTMLElement | undefined;

describe("income tax report", () => {
  it("is on by default for BRL and can be forced either way", () => {
    const s = { baseCurrency: "BRL", taxReport: null } as Settings;
    const utc = "UTC";
    expect(taxReportEnabled(s, utc)).toBe(true);
    const usdEn = { ...s, baseCurrency: "USD", language: "en" };
    expect(taxReportEnabled(usdEn, utc)).toBe(false);
    // A Brazilian tracking in dollars, in English: the clock gives it away.
    expect(taxReportEnabled(usdEn, "America/Sao_Paulo")).toBe(true);
    expect(taxReportEnabled({ ...usdEn, language: "pt-BR" }, utc)).toBe(true);
    expect(taxReportEnabled({ ...usdEn, taxReport: true }, utc)).toBe(true);
    expect(taxReportEnabled({ ...s, taxReport: false }, "America/Sao_Paulo")).toBe(false);
  });

  it("shows bare dates as calendar days", () => {
    expect(formatDate("2026-12-19", "pt-BR", false)).toBe("19/12/2026");
  });

  it("prepares last year's report until May", () => {
    expect(defaultTaxYear(new Date(2027, 2, 10))).toBe(2026);
    expect(defaultTaxYear(new Date(2026, 11, 19))).toBe(2026);
  });

  it("asks to classify wallets and lists Bens e Direitos", async () => {
    host = document.createElement("div");
    document.body.appendChild(host);
    await act(async () => createRoot(host).render(<App />));
    await appLoaded(host);
    await flush();
    await flush();

    await act(async () => byText("Imposto de Renda")!.click());
    await flush();
    await flush();
    const main = document.querySelector("#main")!;
    expect(main.textContent).toContain("Onde estão suas moedas?");
    expect(main.textContent).toContain("não substitui um contador");
    expect(main.textContent).toContain("Bens e Direitos em 31/12/");
    // Donation nudge on top of the report, always visible.
    expect(main.textContent).toContain("O relatório te ajudou?");

    const select = main.querySelector('select[aria-label="Regime fiscal de Binance"]') as HTMLSelectElement;
    await act(async () => {
      select.value = "exchange_foreign";
      select.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await act(async () => byText("Salvar classificação")!.click());
    await flush();
    await flush();
    expect(main.querySelector('select[aria-label="Regime fiscal de Binance"]')).toBeNull();
    expect(main.textContent).toContain("Exchange no exterior");
  });
});
