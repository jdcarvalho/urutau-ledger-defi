import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, describe, expect, it, vi } from "vitest";

vi.mock("./components/EChart", () => ({
  EChart: ({ ariaLabel }: { ariaLabel: string }) => <div role="img" aria-label={ariaLabel} />,
  cssVar: () => "",
}));

import App from "./App";
import { appLoaded } from "./test-app";
import { api } from "./api";
import "./i18n";
import { MOCK_DB_KEY, MOCK_OLD_DB_KEY, closeMockDatabase, resetMock } from "./mock/backend";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const flush = () => act(() => new Promise((r) => setTimeout(r, 30)));

let host: HTMLDivElement;
let root: Root;
beforeAll(() => {
  window.matchMedia ??= (() => ({
    matches: false,
    addEventListener() {},
    removeEventListener() {},
  })) as never;
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  resetMock();
  localStorage.clear();
  vi.restoreAllMocks();
});

async function openApp() {
  localStorage.setItem("urutau.language", "pt-BR");
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () => root.render(<App />));
  await appLoaded(host);
  await flush();
  await flush();
  await flush();
}
const click = async (el: Element | null | undefined) => {
  expect(el).toBeTruthy();
  await act(async () => (el as HTMLElement).click());
  await flush();
};
const button = (text: string) =>
  Array.from(document.querySelectorAll("button")).find((b) => b.textContent?.includes(text));
const type = async (el: Element | null | undefined, value: string) => {
  expect(el).toBeTruthy();
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
  await act(async () => {
    setter.call(el, value);
    el!.dispatchEvent(new Event("input", { bubbles: true }));
  });
};
const text = () => document.body.textContent ?? "";
const alertText = () => document.querySelector('[role="alert"]')?.textContent;

describe("database closed at startup", () => {
  it("asks for the password and mounts nothing before it", async () => {
    closeMockDatabase("password");
    const state = vi.spyOn(api, "getState");
    await openApp();
    expect(text()).toContain("Banco de dados criptografado");
    expect(state).not.toHaveBeenCalled();
    expect(button("Abrir")!.disabled).toBe(true);

    await type(document.querySelector('input[type="password"]'), "errada-mesmo");
    await click(button("Abrir"));
    expect(alertText()).toBe("Senha incorreta.");
    expect(state).not.toHaveBeenCalled();

    await type(document.querySelector('input[type="password"]'), "senha-mock");
    await click(button("Abrir"));
    await appLoaded(host);
    await flush();
    expect(text()).toContain("Saldo total");
  });

  it("without the key in the vault, explains and takes the recovery key", async () => {
    closeMockDatabase("vault");
    await openApp();
    expect(alertText()).toContain("não está no cofre");
    expect(button("Tentar de novo")).toBeTruthy();
    await click(button("Usar a chave de recuperação"));
    await type(document.querySelector("input"), MOCK_OLD_DB_KEY);
    await click(button("Abrir"));
    expect(alertText()).toContain("não abre este banco");
    await type(document.querySelector("input"), MOCK_DB_KEY.toLowerCase());
    await click(button("Abrir"));
    await appLoaded(host);
    await flush();
    expect(text()).toContain("Saldo total");
  });

  it("only creates an empty database elsewhere when the user agrees", async () => {
    closeMockDatabase("vault");
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false);
    await openApp();
    await click(button("Usar outro banco"));
    expect(confirm).toHaveBeenCalledOnce();
    expect(text()).not.toContain("Saldo total");
    confirm.mockReturnValue(true);
    await click(button("Usar outro banco"));
    await appLoaded(host);
    await flush();
    expect(text()).toContain("Saldo total");
  });
});

describe("notice for who already has data", () => {
  const notice = () => document.querySelector(".encryption-notice");

  it("leads to Preferences and doesn't come back", async () => {
    await openApp();
    await click(button("Ver em Preferências"));
    expect(button("Criptografar banco")).toBeTruthy();
    await act(async () => root.unmount());
    host.remove();
    await openApp();
    expect(notice()).toBeNull();
  });

  it("can be dismissed for good without encrypting anything", async () => {
    const encrypt = vi.spyOn(api, "encryptDatabase");
    await openApp();
    await click(button("Não mostrar de novo"));
    expect(notice()).toBeNull();
    expect(localStorage.getItem("urutau.hideEncryptionNotice")).toBe("1");
    expect(encrypt).not.toHaveBeenCalled();
  });

  it("isn't shown when the database is already encrypted", async () => {
    await api.encryptDatabase(MOCK_DB_KEY, null);
    await openApp();
    expect(notice()).toBeNull();
  });
});

describe("encryption in Preferences", () => {
  const card = () => document.querySelector(".db-crypt")!;
  const openPrefs = async () => {
    await openApp();
    await click(button("Preferências"));
  };
  const turnOn = async (password?: string) => {
    await click(button("Criptografar banco"));
    expect(card().textContent).toContain(MOCK_DB_KEY);
    await click(button("Continuar"));
    const go = () => button("Criptografar agora")!;
    await type(card().querySelector("input"), "XXXX");
    expect(go().disabled).toBe(true);
    await type(card().querySelector("input"), MOCK_DB_KEY.slice(-4).toLowerCase());
    expect(go().disabled).toBe(false);
    if (password) {
      await click(card().querySelector('input[type="checkbox"]'));
      expect(go().disabled).toBe(true);
      const [a, b] = card().querySelectorAll('input[type="password"]');
      await type(a, password);
      await type(b, `${password}x`);
      expect(go().disabled).toBe(true);
      await type(b, password);
      expect(go().disabled).toBe(false);
    }
    await click(go());
  };

  it("shows the key, checks its last characters and encrypts without a password", async () => {
    const encrypt = vi.spyOn(api, "encryptDatabase");
    await openPrefs();
    expect(text()).toContain("O arquivo não está criptografado.");
    await turnOn();
    expect(encrypt).toHaveBeenCalledWith(MOCK_DB_KEY, null);
    expect(card().textContent).toContain("A chave fica no cofre do sistema.");
    expect(text()).not.toContain("O arquivo não está criptografado.");

    // The old readable backups go only when the user says so.
    vi.spyOn(window, "confirm").mockReturnValue(true);
    expect(card().textContent).toContain("1 backup automático antigo");
    await click(button("Apagar os backups sem criptografia"));
    expect(card().textContent).not.toContain("backup automático antigo");
  });

  it("sets, removes and turns everything off", async () => {
    const encrypt = vi.spyOn(api, "encryptDatabase");
    vi.spyOn(window, "confirm").mockReturnValue(true);
    await openPrefs();
    await turnOn("Senha Longa");
    expect(encrypt).toHaveBeenCalledWith(MOCK_DB_KEY, "Senha Longa");
    expect(card().textContent).toContain("pede a senha ao abrir");
    await click(button("Remover senha"));
    expect(card().textContent).toContain("cofre do sistema");
    await click(button("Desligar a criptografia"));
    expect(button("Criptografar banco")).toBeTruthy();
  });

  it("asks for the key of a backup made with another one", async () => {
    const restore = vi.spyOn(api, "restoreBackup");
    vi.spyOn(window, "confirm").mockReturnValue(true);
    await openPrefs();
    await turnOn();
    await click(button("🔒"));
    expect(text()).toContain("foi feito com outra chave");
    await type(document.querySelector(".form .sync-key-input"), MOCK_OLD_DB_KEY);
    await click(button("Restaurar"));
    expect(restore).toHaveBeenLastCalledWith("/mock/backups/backup-2026-12-20.db", MOCK_OLD_DB_KEY);
    expect(text()).toContain("Backup restaurado");
  });
});
