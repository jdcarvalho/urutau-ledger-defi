import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

import App from "./App";
import { emitLocal } from "./events";
import { appLoaded } from "./test-app";
import "./i18n";
import { resetMock } from "./mock/backend";
import { seed } from "./mock/data";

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

const banners = () => Array.from(document.querySelectorAll(".hf-banner"));
const low = (healthFactor: string) => ({
  accountId: seed().defiAccounts[0]!.id,
  label: "Aave",
  marketName: "AaveV3Ethereum",
  healthFactor,
  limit: "1.5",
});

describe("health factor alert", () => {
  it("shows one notice per market, truncated, and opens the position", async () => {
    host = document.createElement("div");
    document.body.appendChild(host);
    await act(async () => createRoot(host).render(<App />));
    await appLoaded(host);
    await flush();
    expect(banners()).toHaveLength(0);

    await act(async () => emitLocal("health-factor-low", low("1.479")));
    expect(banners()[0]?.textContent).toContain("health factor em 1,47");
    expect(banners()[0]?.textContent).toContain("limite de 1,50");
    // A worse reading replaces the notice.
    await act(async () => emitLocal("health-factor-low", low("1.2")));
    expect(banners()).toHaveLength(1);
    expect(banners()[0]?.textContent).toContain("1,20");

    const open = Array.from(banners()[0]!.querySelectorAll("button")).find(
      (b) => b.textContent === "Ver posição",
    )!;
    await act(async () => open.click());
    await flush();
    expect(banners()).toHaveLength(0);
    expect(document.querySelector(".card.hf")).not.toBeNull();
  });
});
