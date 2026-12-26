import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

// Subscriptions are not open yet: tests switch them on to cover the whole flow.
const gate = vi.hoisted(() => ({ open: false }));
vi.mock("./screens/UrutauSyncCard", async (importOriginal) => {
  const m = await importOriginal<typeof import("./screens/UrutauSyncCard")>();
  return { ...m, UrutauSyncCard: () => <m.UrutauSyncCard subscriptionsOpen={gate.open} /> };
});

import App from "./App";
import "./i18n";
import { MOCK_SYNC_ACCOUNT, MOCK_SYNC_KEY, resetMock } from "./mock/backend";
import { formatAccount, keyBody } from "./screens/UrutauSyncCard";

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
afterEach(async () => {
  // Leave the mock with sync off for the next test.
  const { mockInvoke } = await import("./mock/backend");
  await mockInvoke("urutau_sync_disable", {});
  host?.remove();
  resetMock();
  gate.open = false;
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
  it("reads a typed key like the engine: any case, spaces or dashes, prefix optional, look-alikes", () => {
    const body = "K7QM4XRT9BWD2HNE6YCP3FA8GMVJ";
    expect(keyBody(MOCK_SYNC_KEY)).toBe(body);
    expect(keyBody(" urutau k7qm 4xrt-9bwd 2hne 6ycp 3fa8 gmvj ")).toBe(body);
    expect(keyBody("K7QM4XRT9BWD2HNE6YCP3FA8GMVJ")).toBe(body);
    expect(keyBody("O0IL")).toBe("0011");
  });

  it("shows the account number in groups of four", () => {
    expect(formatAccount("4821730596142087")).toBe("4821 7305 9614 2087");
  });
});

describe("Urutau Sync in Preferences", () => {
  it("sells the annual plan, with subscribing still closed and no folder anywhere", async () => {
    await openPrefs();
    const text = card().textContent!;
    expect(text).toContain("US$ 22 por ano");
    expect(text).toContain("US$ 18");
    expect(text).not.toMatch(/pasta|grátis/i);
    expect(text).toContain("A criptografia é o que protege os seus dados");
    expect(text).toContain("o Urutau não tem como descriptografar nada");
    expect((byText("Assinar (em breve)") as HTMLButtonElement).disabled).toBe(true);
    expect((byText("Já sou assinante") as HTMLButtonElement).disabled).toBe(false);
  });

  it("subscribes: key saved, typed back, account created waiting for payment", async () => {
    gate.open = true;
    await openPrefs();
    await click(byText("Assinar"));

    expect(card().querySelector(".sync-key")?.textContent).toBe(MOCK_SYNC_KEY);
    const text = card().textContent!;
    expect(text).toContain("nunca pede a seed");
    expect(text).toContain("Só quem tem esta chave consegue abrir os seus dados");
    expect(text).not.toMatch(/palavras|frase/i);
    expect((byText("Continuar") as HTMLButtonElement).disabled).toBe(true);
    await click(card().querySelector('input[type="checkbox"]'));
    await click(byText("Continuar"));

    const input = card().querySelector(".sync-key-input");
    const create = () => byText("Criar a conta") as HTMLButtonElement;
    await setValue(input, "URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GMVX");
    expect(create().disabled).toBe(true);
    expect(card().textContent).toContain("Ainda não confere");
    // Typed by hand, lower case and with spaces.
    await setValue(input, MOCK_SYNC_KEY.toLowerCase().replace(/-/g, " "));
    expect(create().disabled).toBe(false);
    await click(create());

    expect(card().textContent).toContain("Aguardando o pagamento");
    expect(card().textContent).toContain(formatAccount(MOCK_SYNC_ACCOUNT));
    await click(byText("Pagar assinatura"));
    expect(card().textContent).toContain("Ligada");
    expect(byText("Sincronizar agora")).toBeTruthy();
    expect(byText("Renovar assinatura")).toBeTruthy();
  });

  it("joins with account number and recovery key, shows errors, and turns off", async () => {
    await openPrefs();
    await click(byText("Já sou assinante"));
    const [account] = Array.from(card().querySelectorAll("input"));
    const area = card().querySelector(".sync-key-input");
    const join = () => Array.from(card().querySelectorAll("button")).find((b) => b.textContent === "Entrar");

    await setValue(account, "123");
    await setValue(area, MOCK_SYNC_KEY);
    await click(join());
    expect(card().querySelector('[role="alert"]')?.textContent).toContain("16 dígitos");

    await setValue(account, formatAccount(MOCK_SYNC_ACCOUNT));
    await setValue(area, "URUTAU-K7QM-4XRT-9BWD-2HNE-6YCP-3FA8-GNJW");
    await click(join());
    expect(card().querySelector('[role="alert"]')?.textContent).toContain("não confere");

    await setValue(area, MOCK_SYNC_KEY.replace("URUTAU-", "").toLowerCase());
    await click(join());
    expect(card().textContent).toContain("Ligada");
    expect(card().textContent).toContain(formatAccount(MOCK_SYNC_ACCOUNT));

    const confirm = vi.spyOn(window, "confirm").mockReturnValue(true);
    await click(byText("Desligar"));
    expect(confirm).toHaveBeenCalled();
    expect(card().textContent).toContain("Já sou assinante");
    confirm.mockRestore();
  });
});
