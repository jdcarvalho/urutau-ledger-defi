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
import { installedUpdates, openedUrls, resetMock } from "./mock/backend";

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
  localStorage.clear();
  openedUrls.length = 0;
  installedUpdates.length = 0;
  vi.useRealTimers();
});

async function start() {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  host = document.createElement("div");
  document.body.appendChild(host);
  await act(async () => createRoot(host).render(<App />));
  await appLoaded(host);
  await flush();
  await act(async () => vi.advanceTimersByTime(5000));
  await flush();
}
const banner = () => document.querySelector(".update-banner");
const button = (el: Element, text: string) =>
  Array.from(el.querySelectorAll("button")).find((b) => b.textContent === text) as HTMLButtonElement;

describe("new version check", () => {
  it("suggests the newer release and opens the download page", async () => {
    localStorage.setItem("mockUpdate", "1");
    await start();
    expect(banner()?.textContent).toContain("Urutau 1.14.0 está disponível");
    await act(async () => button(banner()!, "Baixar").click());
    await flush();
    expect(openedUrls).toEqual(["https://urutau.xyz/pt/#download"]);
    await act(async () => button(banner()!, "Pular esta versão").click());
    expect(banner()).toBeNull();
    expect(localStorage.getItem("urutau.skipUpdate")).toBe("1.14.0");
  });

  it("installs the update in place when the release ships the updater packages", async () => {
    localStorage.setItem("mockUpdate", "1");
    await start();
    await act(async () => button(banner()!, "Atualizar agora").click());
    await flush();
    expect(installedUpdates).toEqual(["1.14.0"]);
    expect(banner()?.textContent).toContain("Instalando e reiniciando");
    expect(openedUrls).toEqual([]);
  });

  it("falls back to the download page when installing fails", async () => {
    localStorage.setItem("mockUpdate", "1");
    localStorage.setItem("mockUpdateFail", "1");
    await start();
    await act(async () => button(banner()!, "Atualizar agora").click());
    await flush();
    expect(installedUpdates).toEqual([]);
    expect(banner()?.textContent).toContain("Não deu para atualizar automaticamente");
    expect(button(banner()!, "Atualizar agora")).toBeUndefined();
    await act(async () => button(banner()!, "Baixar").click());
    await flush();
    expect(openedUrls).toEqual(["https://urutau.xyz/pt/#download"]);
  });

  it("offers only the download page when the release can't be installed in place", async () => {
    localStorage.setItem("mockUpdate", "download-only");
    await start();
    expect(banner()?.textContent).toContain("Urutau 1.14.0 está disponível");
    expect(button(banner()!, "Atualizar agora")).toBeUndefined();
    expect(button(banner()!, "Baixar").className).toContain("primary");
  });

  it("stays quiet when up to date", async () => {
    await start();
    expect(banner()).toBeNull();
  });
});
