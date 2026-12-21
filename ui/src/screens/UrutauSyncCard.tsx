import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { UrutauSyncStatus } from "../bindings/UrutauSyncStatus";
import { errorText } from "../errors";
import { onBackendEvent } from "../events";
import { confirmAction } from "../files";
import { useFmt } from "../store";

/** New subscriptions open once payments are live; until then only "Já assino" works. */
export const SUBSCRIPTIONS_OPEN = false;

type Step =
  | { kind: "idle" }
  | { kind: "words"; phrase: string }
  | { kind: "check"; phrase: string; ask: number[] }
  | { kind: "join" };

/** Lowercase, no accents: the phrase is checked the way the engine reads it. */
export const fold = (w: string) =>
  w
    .normalize("NFD")
    .replace(/\p{Diacritic}/gu, "")
    .toLowerCase()
    .trim();

/** Three different word positions (0-based) to confirm the phrase was written down. */
export function positionsToAsk(count = 12, random: () => number = Math.random): number[] {
  const all = Array.from({ length: count }, (_, i) => i);
  for (let i = all.length - 1; i > 0; i--) {
    const j = Math.floor(random() * (i + 1));
    [all[i], all[j]] = [all[j], all[i]];
  }
  return all.slice(0, 3).sort((a, b) => a - b);
}

/** A typed word matches when it is the word or its first four letters (as the engine accepts). */
export const wordMatches = (typed: string, word: string) => {
  const t = fold(typed);
  return t === word || (t.length === 4 && word.startsWith(t));
};

/** "1234 5678 9012 3456" */
export const formatAccount = (digits: string) => digits.replace(/(\d{4})(?=\d)/g, "$1 ");

export function UrutauSyncCard({ subscriptionsOpen = SUBSCRIPTIONS_OPEN }: { subscriptionsOpen?: boolean }) {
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
                <li>{t("sync.point2")}</li>
                <li>{t("sync.point3")}</li>
              </ul>
              <p>
                <strong>{t("sync.price")}</strong> <span className="muted">{t("sync.priceDonor")}</span>
              </p>
              <div className="row-actions">
                <button
                  className="btn primary"
                  disabled={busy || !subscriptionsOpen}
                  onClick={() =>
                    void run(async () => setStep({ kind: "words", phrase: await api.urutauSyncNewPhrase() }))
                  }
                >
                  {subscriptionsOpen ? t("sync.subscribe") : t("sync.soon")}
                </button>
                <button className="btn" onClick={() => setStep({ kind: "join" })}>
                  {t("sync.joinExisting")}
                </button>
              </div>
              {!subscriptionsOpen && <p className="muted small">{t("sync.soonHint")}</p>}
            </>
          )}

          {step.kind === "words" && (
            <Words
              phrase={step.phrase}
              onBack={() => setStep({ kind: "idle" })}
              onNext={() => setStep({ kind: "check", phrase: step.phrase, ask: positionsToAsk() })}
            />
          )}

          {step.kind === "check" && (
            <Check
              phrase={step.phrase}
              ask={step.ask}
              busy={busy}
              onBack={() => setStep({ kind: "words", phrase: step.phrase })}
              onConfirm={() =>
                void run(async () => {
                  setStatus(await api.urutauSyncSubscribe(step.phrase));
                  setStep({ kind: "idle" });
                })
              }
            />
          )}

          {step.kind === "join" && (
            <Join
              busy={busy}
              onBack={() => setStep({ kind: "idle" })}
              onJoin={(account, phrase) =>
                void run(async () => {
                  setStatus(await api.urutauSyncJoin(account, phrase));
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

function NotASeed() {
  const { t } = useTranslation();
  return (
    <p className="callout warn" role="note">
      <strong>{t("sync.notASeedTitle")}</strong> {t("sync.notASeed")}
    </p>
  );
}

function Words({ phrase, onNext, onBack }: { phrase: string; onNext: () => void; onBack: () => void }) {
  const { t } = useTranslation();
  const [written, setWritten] = useState(false);
  const words = phrase.split(" ");
  return (
    <>
      <p>{t("sync.writeDown")}</p>
      <ol className="sync-words" aria-label={t("sync.phraseLabel")}>
        {words.map((w, i) => (
          <li key={i}>
            <span className="muted num">{i + 1}</span> <strong>{w}</strong>
          </li>
        ))}
      </ol>
      <NotASeed />
      <p className="muted small">{t("sync.noRecovery")}</p>
      <label className="check">
        <input type="checkbox" checked={written} onChange={(e) => setWritten(e.target.checked)} />
        {t("sync.wroteIt")}
      </label>
      <div className="row-actions">
        <button className="btn primary" disabled={!written} onClick={onNext}>
          {t("sync.next")}
        </button>
        <button className="btn" onClick={onBack}>
          {t("common.cancel")}
        </button>
      </div>
    </>
  );
}

function Check({
  phrase,
  ask,
  busy,
  onConfirm,
  onBack,
}: {
  phrase: string;
  ask: number[];
  busy: boolean;
  onConfirm: () => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const words = phrase.split(" ");
  const [typed, setTyped] = useState<string[]>(ask.map(() => ""));
  const ok = useMemo(() => ask.every((p, i) => wordMatches(typed[i], words[p])), [ask, typed, words]);
  return (
    <>
      <p>{t("sync.checkWords")}</p>
      <div className="sync-check">
        {ask.map((p, i) => (
          <label key={p} className="field">
            <span>{t("sync.wordN", { n: p + 1 })}</span>
            <input
              className="input"
              autoComplete="off"
              spellCheck={false}
              value={typed[i]}
              onChange={(e) => setTyped(typed.map((v, j) => (j === i ? e.target.value : v)))}
            />
          </label>
        ))}
      </div>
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
  onJoin: (account: string, phrase: string) => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [account, setAccount] = useState("");
  const [phrase, setPhrase] = useState("");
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
        <span>{t("sync.typePhrase")}</span>
        <textarea
          className="input"
          rows={3}
          autoComplete="off"
          spellCheck={false}
          value={phrase}
          onChange={(e) => setPhrase(e.target.value)}
        />
      </label>
      <p className="muted small">{t("sync.joinHint")}</p>
      <NotASeed />
      <div className="row-actions">
        <button
          className="btn primary"
          disabled={!account.trim() || !phrase.trim() || busy}
          onClick={() => onJoin(account, phrase)}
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
  const { t } = useTranslation();
  const unpaid = status.lastError === "sync.inactive";
  const pay = () =>
    void run(async () => {
      await api.urutauSyncPay();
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
      </div>
      <p className="muted small">{t("sync.deviceHint")}</p>
    </>
  );
}
