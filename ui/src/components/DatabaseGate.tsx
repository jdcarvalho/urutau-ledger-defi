import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { DatabaseStatus } from "../bindings/DatabaseStatus";
import { errorText, toUiError } from "../errors";
import { confirmAction, pickFolder } from "../files";
import i18n from "../i18n";

/** Language of the last session: the settings are inside the database that is still closed. */
const LANGUAGE_KEY = "urutau.language";

export function rememberLanguage(language: string) {
  try {
    localStorage.setItem(LANGUAGE_KEY, language);
  } catch {
    // Only used to pick the language of the unlock screen.
  }
}

function initialLanguage(): string {
  let kept: string | null = null;
  try {
    kept = localStorage.getItem(LANGUAGE_KEY);
  } catch {
    // Same as nothing kept.
  }
  return (kept ?? navigator.language).startsWith("pt") ? "pt-BR" : "en";
}

/**
 * Holds the app until the database is open. A plain database, or an encrypted one with its key in
 * the system vault, goes straight through; otherwise it asks for the password or the recovery key.
 * Nothing under it is mounted before that: no command works with the database closed.
 */
export function DatabaseGate({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<DatabaseStatus | null>(null);
  const [mode, setMode] = useState<"main" | "recovery">("main");
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const busyRef = useRef(false);

  const attempt = useCallback(async (action: () => Promise<DatabaseStatus>) => {
    if (busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setError(null);
    try {
      const s = await action();
      setStatus(s);
      setTyped("");
    } catch (e) {
      setError(errorText(e));
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  }, []);

  const start = useCallback(
    () =>
      attempt(async () => {
        const s = await api.databaseStatus();
        if (s.open) return s;
        await i18n.changeLanguage(initialLanguage());
        setStatus(s);
        return s.unlock === "vault" ? api.openDatabase(null, null) : s;
      }),
    [attempt],
  );
  useEffect(() => void start(), [start]);

  if (status?.open) return <>{children}</>;
  // Nothing to show while the vault answers (unless it asks the user something).
  if (!status && !error) return null;

  const pickOther = async () => {
    const dir = await pickFolder();
    if (!dir) return;
    await attempt(async () => {
      let s: DatabaseStatus;
      try {
        s = await api.useOtherDatabase(dir, false);
      } catch (e) {
        if (toUiError(e).code !== "db.none_in_folder") throw e;
        if (!(await confirmAction(t("unlock.createConfirm", { dir })))) return api.databaseStatus();
        s = await api.useOtherDatabase(dir, true);
      }
      setMode("main");
      return !s.open && s.unlock === "vault" ? api.openDatabase(null, null) : s;
    });
  };

  const password = status?.unlock === "password" && mode === "main";
  const asking = password || mode === "recovery";
  return (
    <div className="lock-screen">
      <form
        className="lock-box unlock-box"
        aria-labelledby="unlock-title"
        onSubmit={(e) => {
          e.preventDefault();
          if (!asking) void start();
          else if (typed)
            void attempt(() => (password ? api.openDatabase(typed, null) : api.openDatabase(null, typed)));
        }}
      >
        <div className="lock-icon" aria-hidden="true">
          🔒
        </div>
        <h2 id="unlock-title">{t("unlock.title")}</h2>
        <p className="muted">
          {mode === "recovery"
            ? t("unlock.recoveryHint")
            : password
              ? t("unlock.passwordHint")
              : busy
                ? t("unlock.opening")
                : t("unlock.vaultHint")}
        </p>
        {asking && (
          <input
            key={mode}
            className={`input ${password ? "" : "sync-key-input"}`}
            type={password ? "password" : "text"}
            autoComplete="off"
            spellCheck={false}
            autoFocus
            aria-label={password ? t("unlock.password") : t("unlock.recoveryKey")}
            placeholder={password ? t("unlock.password") : "URUTAU-DB-XXXX-XXXX-…"}
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
          />
        )}
        {error && (
          <p className="error-text" role="alert">
            {error}
          </p>
        )}
        <button className="btn primary" type="submit" disabled={busy || (asking && !typed)}>
          {busy ? t("unlock.wait") : asking ? t("unlock.open") : t("unlock.retry")}
        </button>
        <div className="row-actions center">
          <button
            type="button"
            className="link"
            disabled={busy}
            onClick={() => {
              setMode(mode === "main" ? "recovery" : "main");
              setTyped("");
              setError(null);
            }}
          >
            {mode === "main" ? t("unlock.useRecovery") : t("common.back")}
          </button>
          <button type="button" className="link" disabled={busy} onClick={() => void pickOther()}>
            {t("unlock.useOther")}
          </button>
        </div>
        {status && <code className="muted small db-path">{status.path}</code>}
      </form>
    </div>
  );
}
