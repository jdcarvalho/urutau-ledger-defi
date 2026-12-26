// New-version check: the backend asks GitHub for the latest published release (see
// src-tauri/src/updates.rs); the UI offers the download page, opened in the default browser.
import { api } from "./api";
import type { UpdateInfo } from "./bindings/UpdateInfo";

export const DOWNLOAD_PAGE = "https://urutau.xyz/";
const SKIP_KEY = "urutau.skipUpdate";

export function downloadPageUrl(language: string | undefined): string {
  // The installers are only in this section of the page.
  return `${DOWNLOAD_PAGE}${language?.startsWith("pt") ? "pt/" : ""}#download`;
}

export function skippedVersion(): string | null {
  try {
    return localStorage.getItem(SKIP_KEY);
  } catch {
    return null;
  }
}

export function skipVersion(version: string) {
  try {
    localStorage.setItem(SKIP_KEY, version);
  } catch {
    /* storage disabled */
  }
}

/** Opens a project page in the browser; in the browser preview, a new tab. */
export async function openProjectPage(url: string) {
  try {
    await api.openExternal(url);
  } catch {
    window.open(url, "_blank", "noopener");
  }
}

export type { UpdateInfo };
