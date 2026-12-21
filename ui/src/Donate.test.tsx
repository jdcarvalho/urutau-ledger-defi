import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import type { DonationAddress } from "./donations";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

// Fictitious addresses: the real ones live in src/donations.ts.
const FAKE: DonationAddress[] = [
  { id: "btc", scheme: "bitcoin", address: "bc1qexampleexampleexampleexample0000" },
  { id: "evm", scheme: null, address: "0xAbC0000000000000000000000000000000000001" },
];
vi.mock("./donations", async (orig) => {
  const actual = await orig<typeof import("./donations")>();
  return { ...actual, donationAddresses: (l?: DonationAddress[]) => actual.donationAddresses(l ?? FAKE) };
});

import App from "./App";
import "./i18n";
import { resetMock } from "./mock/backend";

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
  host?.remove();
  resetMock();
});

const byText = (text: string) =>
  Array.from(document.querySelectorAll("button, a")).find((b) => b.textContent?.includes(text)) as
    HTMLElement | undefined;

describe("Support Urutau", () => {
  it("opens from the sidebar with a QR code and copy button per address", async () => {
    host = document.createElement("div");
    document.body.appendChild(host);
    await act(async () => createRoot(host).render(<App />));
    await flush();
    await flush();

    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });

    await act(async () => byText("Apoiar o Urutau")!.click());
    await flush();
    const dialog = document.querySelector('[role="dialog"]')!;
    expect(dialog.textContent).toContain("Apoie o Urutau");
    expect(dialog.querySelectorAll("svg.qr")).toHaveLength(2);
    expect(dialog.textContent).toContain(FAKE[0].address);
    expect(dialog.textContent).toContain("Arbitrum");

    const copy = Array.from(dialog.querySelectorAll("button")).find(
      (b) => b.textContent === "Copiar endereço",
    )!;
    await act(async () => copy.click());
    await flush();
    expect(writeText).toHaveBeenCalledWith(FAKE[0].address);
    expect(dialog.textContent).toContain("Copiado");
  });
});
