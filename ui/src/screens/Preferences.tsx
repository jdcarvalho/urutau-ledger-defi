import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import { downloadPageUrl, openProjectPage, type UpdateInfo } from "../updates";
import type { BackupInfo } from "../bindings/BackupInfo";
import type { DatabaseInfo } from "../bindings/DatabaseInfo";
import type { Settings } from "../bindings/Settings";
import { UnitChips } from "../components/UnitChips";
import { CHAINS } from "../dialogs/DefiAccountDialog";
import { errorText, toUiError } from "../errors";
import { confirmAction, pickFolder } from "../files";
import * as D from "../lib/decimal";
import { useApp, useFmt } from "../store";
import { taxReportEnabled } from "./TaxReport";
import { DatabaseEncryption } from "./DatabaseEncryption";
import { UrutauSyncCard } from "./UrutauSyncCard";

export const CURRENCIES = ["BRL", "USD", "EUR", "GBP", "JPY", "CAD", "AUD", "CHF", "ARS", "MXN"];

/** Where the source is published (AGPL §13: users can get the code of the version they run). */
const SOURCE_URL = "https://github.com/jdcarvalho/urutau-ledger-defi";
const LICENSE_URL = "https://www.gnu.org/licenses/agpl-3.0.html";

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/** What the backend stores for a draft: decimals typed with a comma become plain decimals. */
function normalize(d: Settings): Settings {
  return {
    ...d,
    healthFactorAlert: D.parseInput(d.healthFactorAlert) ?? d.healthFactorAlert,
    smallBalanceThreshold: D.parseInput(d.smallBalanceThreshold) ?? d.smallBalanceThreshold,
  };
}

export function Preferences() {
  const { t } = useTranslation();
  const { state, settings, saveSettings, run, openDialog, toast, bump } = useApp();
  const f = useFmt();
  const [draft, setDraft] = useState<Settings | null>(settings);
  const [hasKey, setHasKey] = useState(false);
  const [key, setKey] = useState("");
  const [backups, setBackups] = useState<BackupInfo[]>([]);
  const [db, setDb] = useState<DatabaseInfo | null>(null);
  const [moving, setMoving] = useState(false);
  const [restoring, setRestoring] = useState(false);
  // An encrypted backup made with another recovery key, waiting for it.
  const [otherKey, setOtherKey] = useState<{ backup: BackupInfo; typed: string } | null>(null);

  const [status, setStatus] = useState<"idle" | "saving" | "saved">("idle");
  // What the last autosave sent, to tell our own save coming back from a change made elsewhere.
  const sentRef = useRef<Settings | null>(null);
  const prevRef = useRef<Settings | null>(settings);

  // Settings changed (our save, the toolbar's privacy toggle…): bring in the fields that changed,
  // except one typed again since it was sent.
  useEffect(() => {
    const prev = prevRef.current;
    prevRef.current = settings;
    if (!settings) return;
    setDraft((d) => {
      if (!d || !prev) return settings;
      const next = { ...d };
      for (const k of Object.keys(settings) as (keyof Settings)[]) {
        if (same(settings[k], prev[k])) continue;
        const sent = sentRef.current;
        if (!sent || same(d[k], sent[k])) Object.assign(next, { [k]: settings[k] });
      }
      return next;
    });
  }, [settings]);

  const normalized = draft && normalize(draft);
  const hfOk = !!draft && D.parseInput(draft.healthFactorAlert) !== null;
  const smallOk = !!draft && D.parseInput(draft.smallBalanceThreshold) !== null;
  const rpcOk = !!draft && Object.values(draft.rpcUrls).every((u) => !u || u.startsWith("https://"));
  const dirty = !!normalized && !same(normalized, settings);

  // Every change is saved by itself, a moment after the last keystroke (no Save button).
  useEffect(() => {
    if (!draft || !normalized || !dirty || !hfOk || !smallOk || !rpcOk) return;
    const id = setTimeout(async () => {
      sentRef.current = draft;
      setStatus("saving");
      const ok = await saveSettings(normalized);
      sentRef.current = null;
      setStatus(ok ? "saved" : "idle");
    }, 500);
    return () => clearTimeout(id);
  }, [draft, normalized, dirty, hfOk, smallOk, rpcOk, saveSettings]);
  useEffect(() => {
    if (!draft) return;
    api
      .hasApiKey(draft.provider)
      .then(setHasKey)
      .catch(() => setHasKey(false));
  }, [draft?.provider]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    api
      .databaseInfo()
      .then(setDb)
      .catch(() => setDb(null));
  }, []);
  const loadBackups = useCallback(() => {
    api
      .listBackups()
      .then((b) => setBackups(b.slice(0, 10)))
      .catch(() => setBackups([]));
  }, []);
  useEffect(loadBackups, [loadBackups]);

  if (!draft) return null;
  const set = <K extends keyof Settings>(k: K, v: Settings[K]) => {
    setStatus("idle");
    setDraft({ ...draft, [k]: v });
  };

  const parentOf = (p: string) => p.replace(/[\\/][^\\/]*$/, "");
  const moveDb = async (dir: string | null) => {
    if (!db || !dir) return;
    if (!(await confirmAction(t("prefs.dbMoveConfirm", { dir })))) return;
    setMoving(true);
    try {
      const info = await api.moveDatabase(dir);
      setDb(info);
      toast(t("prefs.dbMoved", { path: info.path }), "success");
    } catch (e) {
      toast(errorText(e), "error");
    } finally {
      setMoving(false);
    }
  };

  /** An encrypted backup replaces the whole database; a JSON one goes through the import dialog. */
  const restore = async (backup: BackupInfo, recoveryKey: string | null) => {
    // Already confirmed when it comes back with the key.
    if (!recoveryKey && !(await confirmAction(t("crypt.restoreConfirm", { date: f.date(backup.createdAt) }))))
      return;
    setRestoring(true);
    try {
      await api.restoreBackup(backup.path, recoveryKey);
      setOtherKey(null);
      toast(t("crypt.restored"), "success");
      bump();
      loadBackups();
      setDb(await api.databaseInfo());
    } catch (e) {
      if (toUiError(e).code === "db.backup_key_needed") setOtherKey({ backup, typed: "" });
      else toast(errorText(e), "error");
    } finally {
      setRestoring(false);
    }
  };

  const saveKey = async (value: string | null) => {
    const ok = await run(
      () => api.setApiKey(draft.provider, value).then(() => true),
      value ? t("prefs.apiKeySaved") : undefined,
    );
    if (ok) {
      setKey("");
      setHasKey(!!value);
    }
  };

  return (
    <div className="prefs">
      <div className="screen-head">
        <h2>{t("prefs.title")}</h2>
        <span className="grow" />
        <span className="muted small" aria-live="polite">
          {status === "saving"
            ? t("prefs.saving")
            : status === "saved"
              ? `✓ ${t("prefs.saved")}`
              : t("prefs.autosave")}
        </span>
      </div>

      <UrutauSyncCard />

      {db && (
        <section className="card">
          <h3 className="card-title">{t("prefs.database")}</h3>
          <p className="muted">{t("prefs.dbHint")}</p>
          <p className="muted small">
            {t("prefs.dbSharedFolder")}
            {!db.encrypted && ` ${t("prefs.dbNotEncrypted")}`}
          </p>
          <code className="db-path" title={db.path}>
            {db.path}
          </code>
          {db.isDefault && <p className="muted small">{t("prefs.dbDefault")}</p>}
          {db.missingPath && (
            <p className="error-text" role="alert">
              {t("prefs.dbMissing", { path: db.missingPath })}
            </p>
          )}
          <div className="row-actions">
            <button
              className="btn"
              disabled={moving}
              onClick={async () => void moveDb(await pickFolder(parentOf(db.path)))}
            >
              {moving ? t("prefs.dbMoving") : t("prefs.dbMove")}
            </button>
            {!db.isDefault && (
              <button className="btn" disabled={moving} onClick={() => void moveDb(parentOf(db.defaultPath))}>
                {t("prefs.dbBackToDefault")}
              </button>
            )}
          </div>
          <DatabaseEncryption
            db={db}
            onChange={(d) => {
              setDb(d);
              loadBackups();
            }}
          />
        </section>
      )}

      <section className="card form">
        <h3 className="card-title">{t("prefs.general")}</h3>
        <div className="field-row">
          <label className="field">
            <span>{t("prefs.baseCurrency")}</span>
            <select
              className="input"
              value={draft.baseCurrency}
              onChange={(e) => set("baseCurrency", e.target.value)}
            >
              {CURRENCIES.map((c) => (
                <option key={c}>{c}</option>
              ))}
            </select>
          </label>
          <label className="field">
            <span>{t("prefs.language")}</span>
            <select
              className="input"
              value={draft.language}
              onChange={(e) => set("language", e.target.value)}
            >
              <option value="pt-BR">Português (Brasil)</option>
              <option value="en">English</option>
            </select>
          </label>
          <label className="field">
            <span>{t("prefs.theme")}</span>
            <select className="input" value={draft.theme} onChange={(e) => set("theme", e.target.value)}>
              <option value="system">{t("prefs.themeSystem")}</option>
              <option value="light">{t("prefs.themeLight")}</option>
              <option value="dark">{t("prefs.themeDark")}</option>
            </select>
          </label>
        </div>
      </section>

      <section className="card form">
        <h3 className="card-title">{t("prefs.quotes")}</h3>
        <div className="field-row">
          <label className="field">
            <span>{t("prefs.provider")}</span>
            <select
              className="input"
              value={draft.provider}
              onChange={(e) => set("provider", e.target.value)}
            >
              <option value="coingecko">CoinGecko</option>
              <option value="coinmarketcap">CoinMarketCap</option>
            </select>
          </label>
          <label className="field">
            <span>{t("prefs.autoRefresh")}</span>
            <select
              className="input"
              value={draft.autoRefreshMinutes}
              onChange={(e) => set("autoRefreshMinutes", Number(e.target.value))}
            >
              <option value={0}>{t("prefs.off")}</option>
              {[5, 15, 60].map((n) => (
                <option key={n} value={n}>
                  {t("prefs.minutes", { n })}
                </option>
              ))}
            </select>
          </label>
        </div>
        <div className="field">
          <span>{t("prefs.apiKey")}</span>
          <small className="muted">{hasKey ? `✓ ${t("prefs.apiKeySet")}` : t("prefs.apiKeyNotSet")}</small>
          <div className="row-actions">
            <input
              className="input grow"
              type="password"
              autoComplete="off"
              value={key}
              onChange={(e) => setKey(e.target.value)}
              placeholder={t("prefs.apiKeyPlaceholder")}
              aria-label={t("prefs.apiKey")}
            />
            <button className="btn" disabled={!key.trim()} onClick={() => void saveKey(key.trim())}>
              {t("prefs.apiKeySave")}
            </button>
            {hasKey && (
              <button className="btn danger" onClick={() => void saveKey(null)}>
                {t("prefs.apiKeyRemove")}
              </button>
            )}
          </div>
        </div>
      </section>

      <section className="card form">
        <h3 className="card-title">{t("prefs.display")}</h3>
        <fieldset className="field">
          <legend>{t("prefs.units")}</legend>
          <small className="muted">{t("prefs.unitsHint")}</small>
          <UnitChips value={draft.displayUnits} onChange={(v) => set("displayUnits", v)} />
        </fieldset>
        <div className="field-row">
          <label className="check">
            <input
              type="checkbox"
              checked={draft.hideSmallBalances}
              onChange={(e) => set("hideSmallBalances", e.target.checked)}
            />
            {t("prefs.hideSmall")}
          </label>
          <label className="field narrow">
            <span>{t("prefs.smallThreshold")}</span>
            <input
              className="input num"
              inputMode="decimal"
              value={draft.smallBalanceThreshold}
              aria-invalid={!smallOk}
              onChange={(e) => set("smallBalanceThreshold", e.target.value)}
            />
          </label>
        </div>
        <label className="check">
          <input
            type="checkbox"
            checked={draft.privacyMode}
            onChange={(e) => set("privacyMode", e.target.checked)}
          />
          {t("prefs.privacy")}
        </label>
        <label className="check">
          <input
            type="checkbox"
            checked={draft.notifications}
            onChange={(e) => set("notifications", e.target.checked)}
          />
          {t("prefs.notifications")}
        </label>
      </section>

      <section className="card form">
        <h3 className="card-title">{t("prefs.security")}</h3>
        <label className="check">
          <input
            type="checkbox"
            checked={draft.appLock}
            onChange={async (e) => {
              const on = e.target.checked;
              // Turning it on or off asks the same authentication, so it's known to work.
              try {
                await api.authenticateUser();
                set("appLock", on);
              } catch (err) {
                toast(errorText(err), "error");
              }
            }}
          />
          {t("prefs.appLock")}
        </label>
        <p className="muted small">{t("prefs.appLockHint")}</p>
        <label className="field narrow">
          <span>{t("prefs.appLockMinutes")}</span>
          <input
            className="input num"
            type="number"
            min={0}
            max={1440}
            disabled={!draft.appLock}
            value={draft.appLockGraceMinutes}
            onChange={(e) =>
              set("appLockGraceMinutes", Math.max(0, Math.min(1440, Math.round(Number(e.target.value) || 0))))
            }
          />
          <small className="muted">{t("prefs.appLockMinutesHint")}</small>
        </label>
      </section>

      <section className="card form">
        <h3 className="card-title">{t("prefs.defi")}</h3>
        <label className="field narrow">
          <span>{t("prefs.hfAlert")}</span>
          <input
            className="input num"
            inputMode="decimal"
            value={draft.healthFactorAlert}
            aria-invalid={!hfOk}
            onChange={(e) => set("healthFactorAlert", e.target.value)}
          />
        </label>
        <label className="check">
          <input
            type="checkbox"
            checked={draft.healthFactorNotify}
            onChange={(e) => set("healthFactorNotify", e.target.checked)}
          />
          {t("prefs.hfNotify")}
        </label>
        <small className="muted">{t("prefs.hfNotifyHint")}</small>
        <fieldset className="field">
          <legend>{t("prefs.rpc")}</legend>
          <small className="muted">{t("prefs.rpcHint")}</small>
          {CHAINS.map((c) => (
            <label key={c} className="field inline">
              <span>{t(`defi.chainNames.${c}`)}</span>
              <input
                className="input mono"
                type="url"
                placeholder="https://"
                value={draft.rpcUrls[c] ?? ""}
                aria-invalid={!!draft.rpcUrls[c] && !draft.rpcUrls[c]!.startsWith("https://")}
                onChange={(e) => set("rpcUrls", { ...draft.rpcUrls, [c]: e.target.value })}
              />
            </label>
          ))}
        </fieldset>
      </section>

      <section className="card form">
        <h3 className="card-title">{t("tax.prefsTitle")}</h3>
        <label className="check">
          <input
            type="checkbox"
            checked={taxReportEnabled(draft)}
            onChange={(e) => set("taxReport", e.target.checked)}
          />
          {t("tax.prefsShow")}
        </label>
        <label className="check">
          <input
            type="checkbox"
            checked={draft.taxSelfCustodyForeign}
            onChange={(e) => set("taxSelfCustodyForeign", e.target.checked)}
          />
          {t("tax.selfCustodyForeign")}
        </label>
        <p className="muted small">{t("tax.selfCustodyHint")}</p>
      </section>

      <section className="card">
        <h3 className="card-title">{t("prefs.backups")}</h3>
        {backups.length === 0 ? (
          <p className="muted">{t("prefs.noBackups")}</p>
        ) : (
          <ul className="backup-list">
            {backups.map((b) => (
              <li key={b.path}>
                <button
                  className="link"
                  disabled={restoring}
                  onClick={() =>
                    b.encrypted ? void restore(b, null) : openDialog({ kind: "import", path: b.path })
                  }
                >
                  {b.encrypted && "🔒 "}
                  {f.date(b.createdAt)}
                </button>
                <span className="muted num">{(Number(b.sizeBytes) / 1024).toFixed(1)} KB</span>
                <code className="muted ellipsis small">{b.path}</code>
              </li>
            ))}
          </ul>
        )}
        {otherKey && (
          <form
            className="form"
            onSubmit={(e) => {
              e.preventDefault();
              void restore(otherKey.backup, otherKey.typed);
            }}
          >
            <label className="field">
              <span>{t("crypt.backupKey", { date: f.date(otherKey.backup.createdAt) })}</span>
              <input
                className="input sync-key-input"
                autoComplete="off"
                spellCheck={false}
                autoFocus
                placeholder="URUTAU-DB-XXXX-XXXX-…"
                value={otherKey.typed}
                onChange={(e) => setOtherKey({ ...otherKey, typed: e.target.value })}
              />
            </label>
            <div className="row-actions">
              <button className="btn primary" type="submit" disabled={restoring || !otherKey.typed.trim()}>
                {t("crypt.restore")}
              </button>
              <button className="btn" type="button" disabled={restoring} onClick={() => setOtherKey(null)}>
                {t("common.cancel")}
              </button>
            </div>
          </form>
        )}
      </section>

      <section className="card">
        <h3 className="card-title">{t("prefs.about")}</h3>
        <p className="about-name">{t("app.fullName")}</p>
        <dl className="about">
          <dt>{t("prefs.version")}</dt>
          <dd className="num">{state?.appVersion ?? "—"}</dd>
          {state?.appCommit && (
            <>
              <dt>{t("prefs.commit")}</dt>
              <dd>
                <code>{state.appCommit}</code>
              </dd>
            </>
          )}
          {state?.appBuildDate && (
            <>
              <dt>{t("prefs.buildDate")}</dt>
              <dd>{f.date(state.appBuildDate)}</dd>
            </>
          )}
          <dt>{t("prefs.license")}</dt>
          <dd>
            <a
              href={LICENSE_URL}
              onClick={(e) => {
                e.preventDefault();
                void openProjectPage(LICENSE_URL);
              }}
            >
              AGPL-3.0-or-later ↗
            </a>
          </dd>
          <dt>{t("prefs.sourceCode")}</dt>
          <dd>
            <a
              href={SOURCE_URL}
              onClick={(e) => {
                e.preventDefault();
                void openProjectPage(SOURCE_URL);
              }}
            >
              {SOURCE_URL.replace("https://", "")} ↗
            </a>
          </dd>
          <dt>{t("prefs.support")}</dt>
          <dd>
            <button className="link" onClick={() => openDialog({ kind: "donate" })}>
              ♥ {t("donate.menu")}
            </button>
          </dd>
        </dl>
        <p className="muted small">{t("prefs.licenseNote")}</p>
        <UpdatesBox
          checkUpdates={draft.checkUpdates}
          onToggle={(on) => set("checkUpdates", on)}
          language={draft.language}
        />
      </section>
    </div>
  );
}

/** Preferences › About: automatic update check on/off and "Check now". */
function UpdatesBox({
  checkUpdates,
  onToggle,
  language,
}: {
  checkUpdates: boolean;
  onToggle: (on: boolean) => void;
  language: string;
}) {
  const { t } = useTranslation();
  const [status, setStatus] = useState<
    { kind: "idle" | "checking" | "current" | "failed" } | { kind: "found"; info: UpdateInfo }
  >({ kind: "idle" });
  const checkNow = async () => {
    setStatus({ kind: "checking" });
    try {
      const info = await api.checkForUpdate(true);
      setStatus(info ? { kind: "found", info } : { kind: "current" });
    } catch {
      setStatus({ kind: "failed" });
    }
  };
  return (
    <div className="updates-box">
      <h4>{t("prefs.updates")}</h4>
      <label className="check">
        <input type="checkbox" checked={checkUpdates} onChange={(e) => onToggle(e.target.checked)} />
        {t("prefs.checkUpdates")}
      </label>
      <p className="muted small">{t("prefs.checkUpdatesHint")}</p>
      <div className="updates-row">
        <button className="btn" disabled={status.kind === "checking"} onClick={() => void checkNow()}>
          {status.kind === "checking" ? t("prefs.checking") : t("prefs.checkNow")}
        </button>
        {status.kind === "current" && <span className="muted">✓ {t("prefs.upToDate")}</span>}
        {status.kind === "failed" && <span className="error-text">{t("prefs.updateFailed")}</span>}
        {status.kind === "found" && (
          <>
            <strong>{t("update.available", { version: status.info.version })}</strong>
            <button className="btn primary" onClick={() => void openProjectPage(downloadPageUrl(language))}>
              {t("update.download")}
            </button>
            <button className="btn" onClick={() => void openProjectPage(status.info.url)}>
              {t("update.whatsNew")}
            </button>
          </>
        )}
      </div>
    </div>
  );
}
