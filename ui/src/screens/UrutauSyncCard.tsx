import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { UrutauSyncStatus } from "../bindings/UrutauSyncStatus";
import { errorText } from "../errors";
import { onBackendEvent } from "../events";
import { confirmAction, pickFolder } from "../files";
import { useFmt } from "../store";

type Step =
  | { kind: "idle" }
  | { kind: "create-folder" }
  | { kind: "create-words"; folder: string; phrase: string }
  | { kind: "create-check"; folder: string; phrase: string; ask: number[] }
  | { kind: "join"; folder: string | null };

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

  const choose = async (then: (folder: string) => void) => {
    const folder = await pickFolder();
    if (folder) then(folder);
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
              <ol className="sync-how">
                <li>{t("sync.how1")}</li>
                <li>{t("sync.how2")}</li>
                <li>{t("sync.how3")}</li>
              </ol>
              <div className="row-actions">
                <button className="btn primary" onClick={() => setStep({ kind: "create-folder" })}>
                  {t("sync.startHere")}
                </button>
                <button className="btn" onClick={() => setStep({ kind: "join", folder: null })}>
                  {t("sync.joinExisting")}
                </button>
              </div>
            </>
          )}

          {step.kind === "create-folder" && (
            <>
              <p>{t("sync.pickFolderNew")}</p>
              <div className="row-actions">
                <button
                  className="btn primary"
                  onClick={() =>
                    void choose(
                      (folder) =>
                        void run(async () => {
                          const phrase = await api.urutauSyncNewPhrase();
                          setStep({ kind: "create-words", folder, phrase });
                        }),
                    )
                  }
                >
                  {t("sync.chooseFolder")}
                </button>
                <button className="btn" onClick={() => setStep({ kind: "idle" })}>
                  {t("common.cancel")}
                </button>
              </div>
            </>
          )}

          {step.kind === "create-words" && (
            <Words
              phrase={step.phrase}
              onBack={() => setStep({ kind: "idle" })}
              onNext={() => setStep({ ...step, kind: "create-check", ask: positionsToAsk() })}
            />
          )}

          {step.kind === "create-check" && (
            <Check
              phrase={step.phrase}
              ask={step.ask}
              busy={busy}
              onBack={() => setStep({ ...step, kind: "create-words" })}
              onConfirm={() =>
                void run(async () => {
                  setStatus(await api.urutauSyncSetup(step.folder, step.phrase, true));
                  setStep({ kind: "idle" });
                })
              }
            />
          )}

          {step.kind === "join" && (
            <Join
              folder={step.folder}
              busy={busy}
              onPick={() => void choose((folder) => setStep({ kind: "join", folder }))}
              onBack={() => setStep({ kind: "idle" })}
              onJoin={(phrase) =>
                void run(async () => {
                  setStatus(await api.urutauSyncSetup(step.folder ?? "", phrase, false));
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
          {busy ? t("sync.creating") : t("sync.turnOn")}
        </button>
        <button className="btn" disabled={busy} onClick={onBack}>
          {t("sync.showAgain")}
        </button>
      </div>
    </>
  );
}

function Join({
  folder,
  busy,
  onPick,
  onJoin,
  onBack,
}: {
  folder: string | null;
  busy: boolean;
  onPick: () => void;
  onJoin: (phrase: string) => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [phrase, setPhrase] = useState("");
  return (
    <>
      <p>{t("sync.pickFolderJoin")}</p>
      <div className="row-actions">
        <button className="btn" onClick={onPick}>
          {t("sync.chooseFolder")}
        </button>
        {folder && <code className="db-path">{folder}</code>}
      </div>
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
          disabled={!folder || !phrase.trim() || busy}
          onClick={() => onJoin(phrase)}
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
  return (
    <>
      <p>
        <span className="ok-text">● {t("sync.on")}</span>{" "}
        <span className="muted">
          {status.lastSyncAt ? t("sync.lastSync", { when: date(status.lastSyncAt) }) : t("sync.neverSynced")}
        </span>
      </p>
      <code className="db-path" title={status.folder ?? ""}>
        {status.folder}
      </code>
      {status.pending > 0 && <p className="muted small">{t("sync.pending", { count: status.pending })}</p>}
      {status.waiting > 0 && <p className="muted small">{t("sync.waiting", { count: status.waiting })}</p>}
      {status.lastError && (
        <p className="error-text" role="alert">
          {errorText({ code: status.lastError, message: status.lastError })}
        </p>
      )}
      <div className="row-actions">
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
      <p className="muted small">{t("sync.deviceHint", { device: status.device ?? "" })}</p>
    </>
  );
}
