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
import { MOCK_SYNC_ACCOUNT, MOCK_SYNC_KEY, mockPhones, openedUrls, resetMock } from "./mock/backend";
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
  localStorage.clear();
});

async function openApp() {
  host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => createRoot(host).render(<App />));
  await appLoaded(host);
  await flush();
  await flush();
  await flush();
}
async function openPrefs() {
  await openApp();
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
  it("sells the annual plan, charts included, and no folder anywhere", async () => {
    await openPrefs();
    const text = card().textContent!;
    expect(text).toContain("US$ 22 por ano");
    expect(text).toContain("é descontado");
    expect(text).not.toMatch(/pasta|grátis/i);
    expect(text).toContain("A criptografia é o que protege os seus dados");
    expect(text).toContain("o Urutau não tem como descriptografar nada");
    expect(text).toContain("Os gráficos também sincronizam");
    expect((byText("Assinar") as HTMLButtonElement).disabled).toBe(false);
    expect((byText("Já sou assinante") as HTMLButtonElement).disabled).toBe(false);
  });

  it("subscribes: key saved, typed back, account created waiting for payment", async () => {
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

describe("deleting the Urutau Sync account", () => {
  it("asks first, and then goes back to the offer", async () => {
    const { mockInvoke } = await import("./mock/backend");
    await mockInvoke("urutau_sync_join", { account: MOCK_SYNC_ACCOUNT, recoveryKey: MOCK_SYNC_KEY });
    await openPrefs();
    const ask = vi.spyOn(window, "confirm").mockReturnValueOnce(false).mockReturnValueOnce(true);
    await click(byText("Excluir conta"));
    expect(ask.mock.calls[0][0]).toContain("4821 7305 9614 2087");
    expect(byText("Excluir conta")).toBeTruthy();
    await click(byText("Excluir conta"));
    expect(byText("Excluir conta")).toBeFalsy();
    expect(byText("Já sou assinante")).toBeTruthy();
    ask.mockRestore();
  });
});

describe("linking a phone", () => {
  const join = async () => {
    const { mockInvoke } = await import("./mock/backend");
    await mockInvoke("urutau_sync_join", { account: MOCK_SYNC_ACCOUNT, recoveryKey: MOCK_SYNC_KEY });
  };
  /** The list comes from the service, after the card. */
  const listed = async () => {
    for (let i = 0; i < 5; i++) await flush();
  };
  afterEach(() => {
    mockPhones.available = true;
    mockPhones.phones = [];
    mockPhones.pending = null;
  });

  it("isn't offered before the web app is open", async () => {
    mockPhones.available = false;
    await join();
    await openPrefs();
    await listed();
    expect(card().textContent).toContain("Ligada");
    expect(byText("Vincular celular")).toBeFalsy();
  });

  it("shows a code, notices the phone that used it and unlinks it", async () => {
    await join();
    await openPrefs();
    await listed();
    await click(byText("Vincular celular"));
    const dialog = () => document.querySelector('[role="dialog"]');
    expect(dialog()?.querySelector("svg.qr")).toBeTruthy();
    expect(dialog()?.textContent).toContain("URUTAU-LINK-");
    mockPhones.claim();
    await act(() => new Promise((r) => setTimeout(r, 3200)));
    expect(dialog()?.textContent).toContain("Aparelho vinculado");
    await click(byText("Concluir"));
    expect(card().textContent).toContain("iPhone");

    const ask = vi.spyOn(window, "confirm").mockReturnValue(true);
    await click(byText("Desvincular"));
    expect(card().textContent).not.toContain("iPhone");
    ask.mockRestore();
  }, 10_000);

  it("cancels the code when the dialog closes before it is used", async () => {
    await join();
    await openPrefs();
    await listed();
    await click(byText("Vincular celular"));
    expect(mockPhones.pending).toBeTruthy();
    await click(byText("Cancelar"));
    expect(mockPhones.pending).toBeNull();
  });
});

describe("Urutau Sync on the Dashboard", () => {
  const promo = () => document.querySelector(".sync-promo");

  it("leads to its page and to where it is subscribed", async () => {
    openedUrls.length = 0;
    await openApp();
    expect(promo()?.textContent).toContain("também os seus gráficos");
    await click(byText("Conheça"));
    expect(openedUrls).toEqual(["https://pay.urutau.xyz/"]);
    await click(byText("Contrate"));
    expect(byText("Já sou assinante")).toBeTruthy();
  });

  it("goes away for good when closed, and isn't shown to subscribers", async () => {
    await openApp();
    await click(document.querySelector('[aria-label="Não mostrar mais"]'));
    expect(promo()).toBeNull();
    host.remove();
    await openApp();
    expect(promo()).toBeNull();
    host.remove();
    localStorage.clear();
    const { mockInvoke } = await import("./mock/backend");
    await mockInvoke("urutau_sync_join", { account: MOCK_SYNC_ACCOUNT, recoveryKey: MOCK_SYNC_KEY });
    await openApp();
    expect(promo()).toBeNull();
  });
});
