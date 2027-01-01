import { isTauri } from "./invoke";

export type BackendEvent =
  | "quotes-updated"
  | "defi-synced"
  | "urutau-synced"
  | "rebalance-suggested"
  | "health-factor-low"
  | "menu"
  | "open-file"
  | "app-locked"
  | "update-progress";

type Handler<T> = (payload: T) => void;

/** Local bus used by the mock backend (and by tests). */
const bus = new EventTarget();

export function emitLocal<T>(event: BackendEvent, payload: T): void {
  bus.dispatchEvent(new CustomEvent(event, { detail: payload }));
}

/** Subscribes to a backend event; returns an unsubscribe function. */
export function onBackendEvent<T>(event: BackendEvent, handler: Handler<T>): () => void {
  const local = (e: Event) => handler((e as CustomEvent<T>).detail);
  bus.addEventListener(event, local);
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  if (isTauri()) {
    void import("@tauri-apps/api/event").then(({ listen }) =>
      listen<T>(event, (e) => handler(e.payload)).then((u) => {
        if (cancelled) u();
        else unlisten = u;
      }),
    );
  }
  return () => {
    cancelled = true;
    bus.removeEventListener(event, local);
    unlisten?.();
  };
}
