import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useTranslation } from "react-i18next";
import { api } from "./api";
import type { AppState } from "./bindings/AppState";
import type { DefiAccount } from "./bindings/DefiAccount";
import type { RefreshResult } from "./bindings/RefreshResult";
import type { Settings } from "./bindings/Settings";
import type { Transaction } from "./bindings/Transaction";
import type { Wallet } from "./bindings/Wallet";
import { rememberLanguage } from "./components/DatabaseGate";
import { errorText } from "./errors";
import { onBackendEvent } from "./events";
import { notify } from "./files";
import i18n from "./i18n";
import * as fmt from "./lib/format";

export type Route =
  | { kind: "portfolio"; walletId: string | null }
  | {
      kind: "asset";
      key: string;
      assetIds: string[];
      coinId: string | null;
      symbol: string;
      walletId: string | null;
    }
  | { kind: "defi"; accountId: string }
  | { kind: "deposits" }
  | { kind: "tax" }
  | { kind: "preferences" };

export interface TxSheetOptions {
  walletId?: string | null;
  assetId?: string | null;
  tab?: "buy" | "sell" | "transfer" | "swap";
  edit?: Transaction;
  quick?: boolean;
}

export type Dialog =
  | { kind: "wallet"; wallet: Wallet | null }
  | { kind: "tx"; opts: TxSheetOptions }
  | { kind: "import"; path: string | null }
  | { kind: "cmc"; walletId: string | null }
  | { kind: "export" }
  | { kind: "defi"; account: DefiAccount | null }
  | { kind: "donate" }
  | null;

/** A market that fell below the health factor limit, as the backend reports it. */
export interface HealthFactorLow {
  accountId: string;
  label: string;
  marketName: string;
  healthFactor: string;
  limit: string;
}

export interface Toast {
  id: number;
  text: string;
  kind: "info" | "success" | "error";
}

interface Ctx {
  state: AppState | null;
  settings: Settings | null;
  reload: () => Promise<void>;
  /** Increments whenever data changes; views refetch on change. */
  version: number;
  bump: () => void;
  route: Route;
  navigate: (r: Route) => void;
  dialog: Dialog;
  openDialog: (d: Dialog) => void;
  closeDialog: () => void;
  privacy: boolean;
  togglePrivacy: () => void;
  locale: string;
  base: string;
  refreshing: boolean;
  refresh: (force?: boolean) => Promise<void>;
  lastRefresh: RefreshResult | null;
  toasts: Toast[];
  toast: (text: string, kind?: Toast["kind"]) => void;
  hfLow: HealthFactorLow[];
  dismissHfLow: (a: HealthFactorLow) => void;
  /** Runs an action, toasting translated errors; returns undefined on failure. */
  run: <T>(fn: () => Promise<T>, success?: string) => Promise<T | undefined>;
  saveSettings: (s: Settings) => Promise<boolean>;
}

const AppCtx = createContext<Ctx | null>(null);

export function useApp(): Ctx {
  const c = useContext(AppCtx);
  if (!c) throw new Error("useApp outside provider");
  return c;
}

/** Formatting helpers bound to the current locale, base currency and privacy mode. */
export function useFmt() {
  const { locale, base, privacy } = useApp();
  return useMemo(() => {
    const m = (s: string) => fmt.maskIf(privacy, s);
    return {
      locale,
      base,
      privacy,
      fiat: (v: string | null | undefined, cur = base) => m(fmt.formatFiat(v, cur, locale)),
      price: (v: string | null | undefined, cur = base) => fmt.formatPrice(v, cur, locale),
      crypto: (v: string | null | undefined) => m(fmt.formatCrypto(v, locale)),
      pct: (v: string | null | undefined) => fmt.formatPct(v, locale),
      share: (v: string | null | undefined) => (v == null ? "—" : `${fmt.formatNumber(v, locale, 2)}%`),
      signedFiat: (v: string | null | undefined, cur = base) => m(fmt.formatSignedFiat(v, cur, locale)),
      unit: (v: string | null | undefined, unit: string) => m(fmt.formatUnit(v, unit, locale)),
      signedUnit: (v: string | null | undefined, unit: string) => m(fmt.formatSignedUnit(v, unit, locale)),
      num: (v: string | null | undefined, d = 2) => fmt.formatNumber(v, locale, d),
      hf: (v: string | null | undefined) => fmt.formatHealthFactor(v, locale),
      compact: (v: string | null | undefined, cur = base) => fmt.formatCompact(v, cur, locale),
      date: (v: string | null | undefined, withTime = true) => fmt.formatDate(v, locale, withTime),
      dir: fmt.direction,
    };
  }, [locale, base, privacy]);
}

export function applyTheme(theme: string) {
  const root = document.documentElement;
  if (theme === "light" || theme === "dark") root.dataset.theme = theme;
  else delete root.dataset.theme;
}

export function AppProvider({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const [state, setState] = useState<AppState | null>(null);
  const [version, setVersion] = useState(0);
  const [route, setRoute] = useState<Route>({ kind: "portfolio", walletId: null });
  const [dialog, setDialog] = useState<Dialog>(null);
  const [refreshing, setRefreshing] = useState(false);
  const [lastRefresh, setLastRefresh] = useState<RefreshResult | null>(null);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const toastId = useRef(0);

  const toast = useCallback((text: string, kind: Toast["kind"] = "info") => {
    const id = ++toastId.current;
    setToasts((ts) => [...ts, { id, text, kind }]);
    setTimeout(() => setToasts((ts) => ts.filter((x) => x.id !== id)), kind === "error" ? 7000 : 4000);
  }, []);

  const reload = useCallback(async () => {
    const s = await api.getState();
    setState(s);
    setVersion((v) => v + 1);
  }, []);

  const bump = useCallback(() => {
    void reload();
  }, [reload]);

  const run = useCallback(
    async <T,>(fn: () => Promise<T>, success?: string): Promise<T | undefined> => {
      try {
        const r = await fn();
        if (success) toast(success, "success");
        return r;
      } catch (e) {
        toast(errorText(e), "error");
        return undefined;
      }
    },
    [toast],
  );

  const settings = state?.settings ?? null;

  useEffect(() => {
    void reload()
      .then(() => api.takePendingFile())
      .then((path) => {
        if (path) setDialog({ kind: "import", path });
      })
      .catch((e) => toast(errorText(e), "error"));
  }, [reload, toast]);

  useEffect(() => {
    if (!settings) return;
    applyTheme(settings.theme);
    if (i18n.language !== settings.language) void i18n.changeLanguage(settings.language);
    document.documentElement.lang = settings.language;
    rememberLanguage(settings.language);
  }, [settings]);

  const saveSettings = useCallback(
    async (s: Settings) => {
      const r = await run(() => api.saveSettings(s));
      if (r) await reload();
      return !!r;
    },
    [run, reload],
  );

  const [hfLow, setHfLow] = useState<HealthFactorLow[]>([]);
  const dismissHfLow = useCallback((a: HealthFactorLow) => setHfLow((all) => all.filter((x) => x !== a)), []);

  const togglePrivacy = useCallback(() => {
    if (!settings) return;
    void saveSettings({ ...settings, privacyMode: !settings.privacyMode });
  }, [settings, saveSettings]);

  const describeRefresh = useCallback(
    (r: RefreshResult, manual: boolean) => {
      if (r.errorCode) {
        const secs = r.retryAfterSecs == null ? 60 : Number(r.retryAfterSecs);
        let text = errorText({ code: r.errorCode, message: r.errorCode }, { seconds: secs });
        if (r.failed.length) text += ` · ${t("refresh.failed", { count: r.failed.length })}`;
        toast(text, "error");
      } else if (manual && r.fromCache) {
        const secs = r.fetchedAt ? Math.round((Date.now() - new Date(r.fetchedAt).getTime()) / 1000) : 0;
        toast(t("refresh.fromCache", { seconds: secs }));
      } else if (manual) {
        toast(t("refresh.done", { count: r.updated }), "success");
        if (r.failed.length) toast(t("refresh.failed", { count: r.failed.length }), "error");
      }
      if (r.usedFallback) toast(t("refresh.fallback"));
    },
    [t, toast],
  );

  const refresh = useCallback(
    async (force = false) => {
      if (refreshing) return;
      setRefreshing(true);
      try {
        const r = await api.refreshQuotes(force);
        setLastRefresh(r);
        describeRefresh(r, true);
        await reload();
      } catch (e) {
        toast(errorText(e), "error");
      } finally {
        setRefreshing(false);
      }
    },
    [refreshing, describeRefresh, reload, toast],
  );

  // Backend events (automatic refresh, tray, sync, rebalancing, menu, file open).
  const latest = useRef({ refresh, describeRefresh, reload, settings, state, togglePrivacy, t, route });
  latest.current = { refresh, describeRefresh, reload, settings, state, togglePrivacy, t, route };
  useEffect(() => {
    const offs = [
      onBackendEvent<RefreshResult>("quotes-updated", (r) => {
        setLastRefresh(r);
        void latest.current.reload();
      }),
      onBackendEvent("defi-synced", () => void latest.current.reload()),
      onBackendEvent<{ run: { applied: number } | null }>("urutau-synced", ({ run }) => {
        if (run && run.applied > 0) void latest.current.reload();
      }),
      onBackendEvent<{ walletId: string }>("rebalance-suggested", ({ walletId }) => {
        const { settings: s, state: st, t: tr } = latest.current;
        const w = st?.wallets.find((x) => x.id === walletId);
        if (s?.notifications && w)
          void notify(tr("app.title"), tr("rebalance.notification", { wallet: w.name }));
        void latest.current.reload();
      }),
      onBackendEvent<HealthFactorLow>("health-factor-low", (a) =>
        setHfLow((all) => [
          ...all.filter((x) => x.accountId !== a.accountId || x.marketName !== a.marketName),
          a,
        ]),
      ),
      onBackendEvent<string>("menu", (m) => {
        if (m === "new-wallet") setDialog({ kind: "wallet", wallet: null });
        else if (m === "new-transaction") setDialog({ kind: "tx", opts: {} });
        else if (m === "refresh") void latest.current.refresh();
        else if (m === "export") setDialog({ kind: "export" });
        else if (m === "import") setDialog({ kind: "import", path: null });
        else if (m === "import-cmc") {
          const r = latest.current.route;
          setDialog({ kind: "cmc", walletId: r.kind === "portfolio" ? r.walletId : null });
        } else if (m === "preferences") setRoute({ kind: "preferences" });
        else if (m === "privacy") latest.current.togglePrivacy();
        else if (m === "donate") setDialog({ kind: "donate" });
      }),
      onBackendEvent<string>("open-file", (path) => setDialog({ kind: "import", path })),
    ];
    return () => offs.forEach((o) => o());
  }, []);

  const value: Ctx = {
    state,
    settings,
    reload,
    version,
    bump,
    route,
    navigate: setRoute,
    dialog,
    openDialog: setDialog,
    closeDialog: () => setDialog(null),
    privacy: settings?.privacyMode ?? false,
    togglePrivacy,
    locale: settings?.language ?? "pt-BR",
    base: settings?.baseCurrency ?? "BRL",
    refreshing,
    refresh,
    lastRefresh,
    toasts,
    toast,
    hfLow,
    dismissHfLow,
    run,
    saveSettings,
  };
  return <AppCtx.Provider value={value}>{children}</AppCtx.Provider>;
}
