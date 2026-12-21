import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

import App from "./App";
import "./i18n";
import { resetMock } from "./mock/backend";
import { fold, positionsToAsk, wordMatches } from "./screens/UrutauSyncCard";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const flush = () => act(() => new Promise((r) => setTimeout(r, 30)));

// The mock backend's phrase (ui/src/mock/backend.ts).
const PHRASE = "abacate abaixo abalar abater abduzir abelha aberto abismo zebu zelador zombar zumbido".split(
  " ",
);

let host: HTMLDivElement;
beforeAll(() => {
  window.matchMedia ??= (() => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  })) as never;
});
afterEach(async () => {
  // Leave the mock with sync off for the next test.
  const { mockInvoke } = await import("./mock/backend");
  await mockInvoke("urutau_sync_disable", {});
  host?.remove();
  resetMock();
});

async function openPrefs() {
  host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => createRoot(host).render(<App />));
  await flush();
  await flush();
  await click(byText("Preferências"));
}
const card = () => document.querySelector(".urutau-sync") as HTMLElement;
const click = async (el: Element | null | undefined) => {
  expect(el).toBeTruthy();
  await act(async () => (el as HTMLElement).click());
  await flush();
};
const byText = (text: string) =>
  Array.from(document.querySelectorAll("button, a")).find((b) => b.textContent?.includes(text));
const setValue = async (el: Element | null, value: string) => {
  expect(el).toBeTruthy();
  const proto =
    el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
  const setter = Object.getOwnPropertyDescriptor(proto, "value")!.set!;
  await act(async () => {
    setter.call(el, value);
    el!.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await flush();
};

describe("Urutau Sync helpers", () => {
  it("checks typed words like the engine: whole word or its first 4 letters, any case or accent", () => {
    expect(fold(" Abélha ")).toBe("abelha");
    expect(wordMatches("ABELHA", "abelha")).toBe(true);
    expect(wordMatches("abel", "abelha")).toBe(true);
    expect(wordMatches("abe", "abelha")).toBe(false);
    expect(wordMatches("abelhas", "abelha")).toBe(false);
  });

  it("asks three different positions in order", () => {
    const p = positionsToAsk(12, () => 0.5);
    expect(p).toHaveLength(3);
    expect(new Set(p).size).toBe(3);
    expect([...p].sort((a, b) => a - b)).toEqual(p);
    expect(p.every((i) => i >= 0 && i < 12)).toBe(true);
  });
});

describe("Urutau Sync in Preferences", () => {
  it("starts a sync: folder, phrase written down, three words checked, then on", async () => {
    await openPrefs();
    expect(card().textContent).toContain("Urutau Sync");
    await click(byText("É o meu primeiro computador"));
    await click(byText("Escolher pasta"));

    const shown = Array.from(card().querySelectorAll(".sync-words strong")).map((s) => s.textContent);
    expect(shown).toEqual(PHRASE);
    expect(card().textContent).toContain("Não é a frase de uma carteira");
    expect((byText("Continuar") as HTMLButtonElement).disabled).toBe(true);
    await click(card().querySelector('input[type="checkbox"]'));
    await click(byText("Continuar"));

    const labels = Array.from(card().querySelectorAll(".sync-check label"));
    expect(labels).toHaveLength(3);
    const turnOn = () => byText("Ligar a sincronização") as HTMLButtonElement;
    for (const label of labels) {
      const n = Number(label.textContent!.match(/\d+/)![0]);
      await setValue(label.querySelector("input"), "errada");
      expect(turnOn().disabled).toBe(true);
      // The first four letters are enough.
      await setValue(label.querySelector("input"), PHRASE[n - 1].slice(0, 4).toUpperCase());
    }
    expect(turnOn().disabled).toBe(false);
    await click(turnOn());

    expect(card().textContent).toContain("Ligada");
    expect(card().textContent).toContain("/mock/Dropbox");
    expect(byText("Sincronizar agora")).toBeTruthy();
  });

  it("joins with the phrase, shows a wrong phrase as an error, and turns off", async () => {
    await openPrefs();
    await click(byText("Já ativei em outro computador"));
    expect((byText("Entrar") as HTMLButtonElement | undefined)?.textContent).toBeDefined();
    await click(byText("Escolher pasta"));
    const area = card().querySelector("textarea");
    await setValue(area, PHRASE.slice(0, 11).join(" ") + " zebu");
    await click(Array.from(card().querySelectorAll("button")).find((b) => b.textContent === "Entrar"));
    expect(card().querySelector('[role="alert"]')?.textContent).toContain("não confere");

    await setValue(area, PHRASE.join(", "));
    await click(Array.from(card().querySelectorAll("button")).find((b) => b.textContent === "Entrar"));
    expect(card().textContent).toContain("Ligada");

    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    await click(byText("Desligar"));
    expect(confirm).toHaveBeenCalled();
    expect(card().textContent).toContain("É o meu primeiro computador");
    confirm.mockRestore();
  });
});
