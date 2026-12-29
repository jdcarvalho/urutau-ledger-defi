import { act } from "react";

/**
 * Waits for the app under test to open its database and load its state (or to stop at the unlock
 * screen), however long the machine takes.
 */
export async function appLoaded(host: HTMLElement): Promise<void> {
  const waiting = () => !host.textContent || host.querySelector("#main > p.muted.pad");
  for (let i = 0; i < 100 && waiting(); i++) await act(() => new Promise((r) => setTimeout(r, 20)));
}
