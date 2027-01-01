import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { UrutauSyncStatus } from "../bindings/UrutauSyncStatus";
import { errorText } from "../errors";
import { onBackendEvent } from "../events";
import { confirmAction } from "../files";
import { useFmt } from "../store";
import { LinkedPhones } from "./LinkedPhones";

type Step =
  { kind: "idle" } | { kind: "key"; key: string } | { kind: "check"; key: string } | { kind: "join" };

/**
 * A recovery key the way the engine reads it: capitals, no spaces or dashes, no `URUTAU` prefix,
 * O→0 and I/L→1. Used only to tell the user whether what they typed matches the key shown.
 */
export const keyBody = (typed: string) =>
  typed
    .toUpperCase()
    .replace(/[\s\-_]/g, "")
    .replace(/^URUTAU/, "")
    .replace(/O/g, "0")
    .replace(/[IL]/g, "1");

/** "1234 5678 9012 3456" */
export const formatAccount = (digits: string) => digits.replace(/(\d{4})(?=\d)/g, "$1 ");

export function UrutauSyncCard() {
  const { t } = useTranslation();
  const f = useFmt();
  const [status, setStatus] = useState<UrutauSyncStatus | null>(null);
  const [step, setStep] = useState<Step>({ kind: "idle" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    void api.urutauSyncStatus().then(setStatus, () => setStatus(null));
    return onBackendEvent<{ status: UrutauSyncStatus | null }>("urutau-synced", ({ status: s }) => {
      if (s) setStatus(s);
    });
  }, []);

  const run = async (action: () => Promise<void>) => {
    setBusy(true);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  if (!status) return null;

  return (
    <section className="card form urutau-sync" aria-labelledby="urutau-sync-title">
      <h3 className="card-title" id="urutau-sync-title">
        {t("sync.title")}
      </h3>

      {status.enabled ? (
        <On status={status} busy={busy} run={run} setStatus={setStatus} date={f.date} />
      ) : (
        <>
          {step.kind === "idle" && (
            <>
              <p>{t("sync.intro")}</p>
              <ul className="sync-how">
                <li>{t("sync.point1")}</li>
                <li>
                  <strong>{t("sync.chartsTitle")}</strong> {t("sync.charts")}
                </li>
                <li>{t("sync.point2")}</li>
                <li>{t("sync.point3")}</li>
                <li>{t("sync.point4")}</li>
              </ul>
              <p>
                <strong>{t("sync.price")}</strong> <span className="muted">{t("sync.priceDonor")}</span>
              </p>
              <div className="row-actions">
                <button
                  className="btn primary"
                  disabled={busy}
                  onClick={() =>
                    void run(async () => setStep({ kind: "key", key: await api.urutauSyncNewKey() }))
                  }
                >
                  {t("sync.subscribe")}
                </button>
                <button className="btn" onClick={() => setStep({ kind: "join" })}>
                  {t("sync.joinExisting")}
                </button>
              </div>
            </>
          )}

          {step.kind === "key" && (
            <ShowKey
              recoveryKey={step.key}
              onBack={() => setStep({ kind: "idle" })}
              onNext={() => setStep({ kind: "check", key: step.key })}
            />
          )}

          {step.kind === "check" && (
            <CheckKey
              recoveryKey={step.key}
              busy={busy}
              onBack={() => setStep({ kind: "key", key: step.key })}
              onConfirm={() =>
                void run(async () => {
                  setStatus(await api.urutauSyncSubscribe(step.key));
                  setStep({ kind: "idle" });
                })
              }
            />
          )}

          {step.kind === "join" && (
            <Join
              busy={busy}
              onBack={() => setStep({ kind: "idle" })}
              onJoin={(account, recoveryKey) =>
                void run(async () => {
                  setStatus(await api.urutauSyncJoin(account, recoveryKey));
                  setStep({ kind: "idle" });
                })
              }
            />
          )}
        </>
      )}

      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
    </section>
  );
}

function NeverSeed() {
  const { t } = useTranslation();
  return (
    <p className="muted small" role="note">
      {t("sync.neverSeed")}
    </p>
  );
}

function ShowKey({
  recoveryKey,
  onNext,
  onBack,
}: {
  recoveryKey: string;
  onNext: () => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [saved, setSaved] = useState(false);
  const [copied, setCopied] = useState(false);
  return (
    <>
      <p>
        <strong>{t("sync.keyPromise")}</strong>
      </p>
      <p>{t("sync.saveKey")}</p>
      <div className="sync-key-row">
        <code className="sync-key" aria-label={t("sync.keyLabel")}>
          {recoveryKey}
        </code>
        <button
          className="btn"
          onClick={() =>
            void navigator.clipboard?.writeText(recoveryKey).then(
              () => setCopied(true),
              () => undefined,
            )
          }
        >
          {copied ? `✓ ${t("sync.copiedKey")}` : t("sync.copyKey")}
        </button>
      </div>
      <p className="muted small">{t("sync.noRecovery")}</p>
      <NeverSeed />
      <label className="check">
        <input type="checkbox" checked={saved} onChange={(e) => setSaved(e.target.checked)} />
        {t("sync.savedIt")}
      </label>
      <div className="row-actions">
        <button className="btn primary" disabled={!saved} onClick={onNext}>
          {t("sync.next")}
        </button>
        <button className="btn" onClick={onBack}>
          {t("common.cancel")}
        </button>
      </div>
    </>
  );
}

function CheckKey({
  recoveryKey,
  busy,
  onConfirm,
  onBack,
}: {
  recoveryKey: string;
  busy: boolean;
  onConfirm: () => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [typed, setTyped] = useState("");
  const ok = useMemo(() => keyBody(typed) === keyBody(recoveryKey), [typed, recoveryKey]);
  return (
    <>
      <label className="field">
        <span>{t("sync.checkKey")}</span>
        <input
          className="input sync-key-input"
          autoComplete="off"
          spellCheck={false}
          placeholder="URUTAU-XXXX-XXXX-…"
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
        />
      </label>
      {typed.trim().length >= 10 && !ok && <p className="muted small">{t("sync.keyMismatch")}</p>}
      <div className="row-actions">
        <button className="btn primary" disabled={!ok || busy} onClick={onConfirm}>
          {busy ? t("sync.creating") : t("sync.createAccount")}
        </button>
        <button className="btn" disabled={busy} onClick={onBack}>
          {t("sync.showAgain")}
        </button>
      </div>
    </>
  );
}

function Join({
  busy,
  onJoin,
  onBack,
}: {
  busy: boolean;
  onJoin: (account: string, recoveryKey: string) => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [account, setAccount] = useState("");
  const [recoveryKey, setRecoveryKey] = useState("");
  return (
    <>
      <p>{t("sync.joinIntro")}</p>
      <label className="field">
        <span>{t("sync.accountNumber")}</span>
        <input
          className="input sync-account"
          inputMode="numeric"
          autoComplete="off"
          placeholder="0000 0000 0000 0000"
          value={account}
          onChange={(e) => setAccount(e.target.value)}
        />
      </label>
      <label className="field">
        <span>{t("sync.typeKey")}</span>
        <input
          className="input sync-key-input"
          autoComplete="off"
          spellCheck={false}
          placeholder="URUTAU-XXXX-XXXX-…"
          value={recoveryKey}
          onChange={(e) => setRecoveryKey(e.target.value)}
        />
      </label>
      <p className="muted small">{t("sync.joinHint")}</p>
      <NeverSeed />
      <div className="row-actions">
        <button
          className="btn primary"
          disabled={!account.trim() || !recoveryKey.trim() || busy}
          onClick={() => onJoin(account, recoveryKey)}
        >
          {busy ? t("sync.joining") : t("sync.join")}
        </button>
        <button className="btn" disabled={busy} onClick={onBack}>
          {t("common.cancel")}
        </button>
      </div>
    </>
  );
}

function On({
  status,
  busy,
  run,
  setStatus,
  date,
}: {
  status: UrutauSyncStatus;
  busy: boolean;
  run: (a: () => Promise<void>) => Promise<void>;
  setStatus: (s: UrutauSyncStatus) => void;
  date: (v: string | null | undefined) => string;
}) {
  const { t, i18n } = useTranslation();
  const unpaid = status.lastError === "sync.inactive";
  const pay = () =>
    void run(async () => {
      await api.urutauSyncPay(i18n.language);
      setStatus(await api.urutauSyncStatus());
    });
  return (
    <>
      {unpaid ? (
        <>
          <p>
            <strong>● {t("sync.unpaid")}</strong>
          </p>
          <p className="muted">{t("sync.unpaidHint")}</p>
        </>
      ) : (
        <p>
          <span className="ok-text">● {t("sync.on")}</span>{" "}
          <span className="muted">
            {status.lastSyncAt
              ? t("sync.lastSync", { when: date(status.lastSyncAt) })
              : t("sync.neverSynced")}
          </span>
        </p>
      )}
      <div className="field">
        <span>{t("sync.accountNumber")}</span>
        <code className="db-path sync-account">{formatAccount(status.account ?? "")}</code>
      </div>
      <p className="muted small">{t("sync.keepAccount")}</p>
      {status.pending > 0 && <p className="muted small">{t("sync.pending", { count: status.pending })}</p>}
      {status.waiting > 0 && <p className="muted small">{t("sync.waiting", { count: status.waiting })}</p>}
      {status.lastError && !unpaid && (
        <p className="error-text" role="alert">
          {errorText({ code: status.lastError, message: status.lastError })}
        </p>
      )}
      <div className="row-actions">
        {unpaid ? (
          <button className="btn primary" disabled={busy} onClick={pay}>
            {t("sync.pay")}
          </button>
        ) : (
          <>
            <button
              className="btn"
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  await api.urutauSyncNow();
                  setStatus(await api.urutauSyncStatus());
                })
              }
            >
              {busy ? t("sync.syncing") : t("sync.now")}
            </button>
            <button className="btn" disabled={busy} onClick={pay}>
              {t("sync.renew")}
            </button>
          </>
        )}
        <button
          className="btn"
          disabled={busy}
          onClick={() =>
            void run(async () => {
              if (await confirmAction(t("sync.offConfirm"))) setStatus(await api.urutauSyncDisable());
            })
          }
        >
          {t("sync.turnOff")}
        </button>
        <button
          className="btn danger"
          disabled={busy}
          onClick={() =>
            void run(async () => {
              if (
                await confirmAction(t("sync.deleteConfirm", { account: formatAccount(status.account ?? "") }))
              )
                setStatus(await api.urutauSyncDeleteAccount());
            })
          }
        >
          {t("sync.delete")}
        </button>
      </div>
      <p className="muted small">{t("sync.deviceHint")}</p>
      <LinkedPhones />
    </>
  );
}
