import { isTauri } from "./invoke";

const JSON_FILTER = [{ name: "JSON", extensions: ["json"] }];

/** E2E hook: WebDriver cannot drive native dialogs, so tests preset the answer here. */
function e2ePath(): string | null {
  return (window as { __E2E_DIALOG_PATH__?: string }).__E2E_DIALOG_PATH__ ?? null;
}

/** Asks the user for a .json file to import (system dialog). */
export async function pickJsonToOpen(): Promise<string | null> {
  if (e2ePath()) return e2ePath();
  if (!isTauri()) return "/mock/portfolio-backup.json";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, filters: JSON_FILTER });
  return typeof r === "string" ? r : null;
}

const CSV_FILTER = [{ name: "CSV", extensions: ["csv"] }];

/** Asks the user for a .csv file (CoinMarketCap export). */
export async function pickCsvToOpen(): Promise<string | null> {
  if (e2ePath()) return e2ePath();
  if (!isTauri()) return "/mock/Main_with_transaction_history.csv";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, filters: CSV_FILTER });
  return typeof r === "string" ? r : null;
}

/** Asks for a folder (system dialog), e.g. where to move the database. */
export async function pickFolder(defaultPath?: string): Promise<string | null> {
  if (e2ePath()) return e2ePath();
  if (!isTauri()) return "/mock/Dropbox";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: true, defaultPath });
  return typeof r === "string" ? r : null;
}

/** Asks where to save an export (system dialog). */
export async function pickJsonToSave(defaultName: string): Promise<string | null> {
  if (e2ePath()) return e2ePath();
  if (!isTauri()) return `/mock/${defaultName}`;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath: defaultName, filters: JSON_FILTER })) ?? null;
}

/** Asks where to save a .csv file (system dialog). */
export async function pickCsvToSave(defaultName: string): Promise<string | null> {
  if (e2ePath()) return e2ePath();
  if (!isTauri()) return `/mock/${defaultName}`;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath: defaultName, filters: CSV_FILTER })) ?? null;
}

/** Asks where to save a text file (system dialog). */
export async function pickTextToSave(defaultName: string): Promise<string | null> {
  if (e2ePath()) return e2ePath();
  if (!isTauri()) return `/mock/${defaultName}`;
  const { save } = await import("@tauri-apps/plugin-dialog");
  return (await save({ defaultPath: defaultName, filters: [{ name: "TXT", extensions: ["txt"] }] })) ?? null;
}

/** Sends an OS notification when allowed (RF8.6). */
export async function notify(title: string, body: string): Promise<void> {
  if (!isTauri()) return;
  const n = await import("@tauri-apps/plugin-notification");
  let granted = await n.isPermissionGranted();
  if (!granted) granted = (await n.requestPermission()) === "granted";
  if (granted) n.sendNotification({ title, body });
}

/** Subscribes to .json files dropped on the window (Tauri gives real paths). */
export async function onJsonDrop(cb: (path: string) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview().onDragDropEvent((e) => {
    if (e.payload.type === "drop") {
      const p = e.payload.paths.find((x) => x.toLowerCase().endsWith(".json"));
      if (p) cb(p);
    }
  });
}

/**
 * Asks for confirmation and waits for the answer. In Tauri, `window.confirm` is replaced by an
 * async version that returns a Promise (always truthy), so it must never be used directly.
 */
export async function confirmAction(
  message: string,
  labels?: { ok: string; cancel: string; kind?: "info" | "warning" },
): Promise<boolean> {
  if ((window as { __E2E_CONFIRM__?: boolean }).__E2E_CONFIRM__) return true;
  if (!isTauri()) return window.confirm(message);
  const { ask } = await import("@tauri-apps/plugin-dialog");
  return ask(message, {
    kind: labels?.kind ?? "warning",
    okLabel: labels?.ok,
    cancelLabel: labels?.cancel,
  });
}
