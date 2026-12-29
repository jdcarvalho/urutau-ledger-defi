import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

import App from "./App";
import { appLoaded } from "./test-app";
import { donateUrl } from "./dialogs/DonateDialog";
import "./i18n";
import { openedUrls, resetMock } from "./mock/backend";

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
  openedUrls.length = 0;
});

const byText = (text: string) =>
  Array.from(document.querySelectorAll("button, a")).find(
    (b) => b.textContent?.trim() === text || b.textContent?.includes(text),
  ) as HTMLElement | undefined;

describe("Support Urutau", () => {
  it("opens from the sidebar and sends the donor to the checkout, with no wallet address", async () => {
    host = document.createElement("div");
    document.body.appendChild(host);
    await act(async () => createRoot(host).render(<App />));
    await appLoaded(host);
    await flush();
    await flush();

    await act(async () => byText("Apoiar o Urutau")!.click());
    await flush();
    const dialog = document.querySelector('[role="dialog"]')!;
    expect(dialog.textContent).toContain("Apoie o Urutau");
    expect(dialog.textContent).toContain("a partir de US$ 5");
    expect(dialog.textContent).not.toMatch(/bc1q|0x[0-9a-fA-F]{40}/);

    const donate = Array.from(dialog.querySelectorAll("button")).find((b) => b.textContent === "Doar")!;
    await act(async () => donate.click());
    await flush();
    expect(openedUrls).toEqual(["https://pay.urutau.xyz/checkout/?tipo=doacao"]);
    expect(document.querySelector('[role="dialog"]')).toBeNull();
  });

  it("uses the English checkout outside Portuguese", () => {
    expect(donateUrl("en")).toBe("https://pay.urutau.xyz/en/checkout/?tipo=doacao");
    expect(donateUrl("pt-BR")).toBe("https://pay.urutau.xyz/checkout/?tipo=doacao");
  });
});
