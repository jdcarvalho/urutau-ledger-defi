import { useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
import type { DatabaseInfo } from "../bindings/DatabaseInfo";
import { errorText } from "../errors";
import { confirmAction, pickTextToSave } from "../files";
import { useApp } from "../store";

const MIN_PASSWORD = 8;

type Step =
  | { kind: "idle" }
  | { kind: "key"; key: string }
  | { kind: "confirm"; key: string }
  | { kind: "shown"; key: string }
  | { kind: "password" };

/** Preferences › Database: encryption of the file, its recovery key and the optional password. */
export function DatabaseEncryption({
  db,
  onChange,
}: {
  db: DatabaseInfo;
  onChange: (d: DatabaseInfo) => void;
}) {
  const { t } = useTranslation();
  const { toast } = useApp();
  const [step, setStep] = useState<Step>({ kind: "idle" });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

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
  const idle = () => {
    setStep({ kind: "idle" });
    setError(null);
  };

  const deletePlain = () =>
    run(async () => {
      if (!(await confirmAction(t("crypt.deletePlainConfirm", { count: db.plainBackups })))) return;
      const n = await api.deletePlainBackups();
      toast(t("crypt.plainDeleted", { count: n }), "success");
      onChange(await api.databaseInfo());
    });

  return (
    <div className="db-crypt" aria-label={t("crypt.title")} role="group">
      <h4>{t("crypt.title")}</h4>

      {step.kind === "idle" && !db.encrypted && (
        <>
          <p>{t("crypt.intro")}</p>
          <p className="muted small">{t("crypt.limits")}</p>
          <div className="row-actions">
            <button
              className="btn"
              disabled={busy}
              onClick={() => void run(async () => setStep({ kind: "key", key: await api.newDatabaseKey() }))}
            >
              {t("crypt.turnOn")}
            </button>
          </div>
        </>
      )}

      {step.kind === "idle" && db.encrypted && (
        <>
          <p>
            <strong>✓ {db.password ? t("crypt.onPassword") : t("crypt.onVault")}</strong>
          </p>
          <p className="muted small">{t("crypt.reminder")}</p>
          {db.plainBackups > 0 && (
            <div className="callout">
              <p>{t("crypt.plainBackups", { count: db.plainBackups })}</p>
              <button className="btn" disabled={busy} onClick={() => void deletePlain()}>
                {t("crypt.deletePlain")}
              </button>
            </div>
          )}
          <div className="row-actions">
            <button
              className="btn"
              disabled={busy}
              onClick={() =>
                void run(async () => setStep({ kind: "shown", key: await api.databaseRecoveryKey() }))
              }
            >
              {t("crypt.showKey")}
            </button>
            <button className="btn" disabled={busy} onClick={() => setStep({ kind: "password" })}>
              {db.password ? t("crypt.changePassword") : t("crypt.setPassword")}
            </button>
            {db.password && (
              <button
                className="btn"
                disabled={busy}
                onClick={() =>
                  void run(async () => {
                    if (!(await confirmAction(t("crypt.removePasswordConfirm")))) return;
                    onChange(await api.setDatabasePassword(null));
                    toast(t("crypt.passwordRemoved"), "success");
                  })
                }
              >
                {t("crypt.removePassword")}
              </button>
            )}
            <button
              className="btn danger"
              disabled={busy}
              onClick={() =>
                void run(async () => {
                  if (!(await confirmAction(t("crypt.turnOffConfirm")))) return;
                  onChange(await api.decryptDatabase());
                  toast(t("crypt.turnedOff"), "success");
                })
              }
            >
              {t("crypt.turnOff")}
            </button>
          </div>
        </>
      )}

      {(step.kind === "key" || step.kind === "shown") && (
        <ShowKey
          recoveryKey={step.key}
          busy={busy}
          run={run}
          onBack={idle}
          onNext={step.kind === "key" ? () => setStep({ kind: "confirm", key: step.key }) : undefined}
        />
      )}

      {step.kind === "confirm" && (
        <Confirm
          recoveryKey={step.key}
          busy={busy}
          onBack={() => setStep({ kind: "key", key: step.key })}
          onConfirm={(password) =>
            void run(async () => {
              onChange(await api.encryptDatabase(step.key, password));
              toast(t("crypt.turnedOn"), "success");
              setStep({ kind: "idle" });
            })
          }
        />
      )}

      {step.kind === "password" && (
        <NewPassword
          busy={busy}
          onBack={idle}
          onSave={(password) =>
            void run(async () => {
              onChange(await api.setDatabasePassword(password));
              toast(t("crypt.passwordSaved"), "success");
              setStep({ kind: "idle" });
            })
          }
        />
      )}

      {error && (
        <p className="error-text" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}

function ShowKey({
  recoveryKey,
  busy,
  run,
  onNext,
  onBack,
}: {
  recoveryKey: string;
  busy: boolean;
  run: (action: () => Promise<void>) => Promise<void>;
  onNext?: () => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const { toast } = useApp();
  const [copied, setCopied] = useState(false);
  const save = () =>
    run(async () => {
      const path = await pickTextToSave("urutau-chave-do-banco.txt");
      if (!path) return;
      await api.saveDatabaseKey(path, recoveryKey);
      toast(t("crypt.keySaved", { path }), "success");
    });
  return (
    <>
      <p>
        <strong>{t("crypt.keyPromise")}</strong>
      </p>
      <p>{t("crypt.keyHint")}</p>
      <div className="sync-key-row">
        <code className="sync-key" aria-label={t("crypt.keyLabel")}>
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
        <button className="btn" disabled={busy} onClick={() => void save()}>
          {t("crypt.saveKey")}
        </button>
      </div>
      <p className="muted small">{t("crypt.keyApart")}</p>
      <div className="row-actions">
        {onNext && (
          <button className="btn primary" onClick={onNext}>
            {t("sync.next")}
          </button>
        )}
        <button className="btn" onClick={onBack}>
          {onNext ? t("common.cancel") : t("common.close")}
        </button>
      </div>
    </>
  );
}

/** Password typed twice; null while it isn't good. */
function PasswordFields({ onChange }: { onChange: (password: string | null) => void }) {
  const { t } = useTranslation();
  const [first, setFirst] = useState("");
  const [second, setSecond] = useState("");
  const update = (a: string, b: string) => {
    setFirst(a);
    setSecond(b);
    // Counted like the backend does: characters, not UTF-16 units.
    onChange([...a].length >= MIN_PASSWORD && a === b ? a : null);
  };
  return (
    <>
      <div className="field-row">
        <label className="field">
          <span>{t("crypt.password")}</span>
          <input
            className="input"
            type="password"
            autoComplete="new-password"
            value={first}
            onChange={(e) => update(e.target.value, second)}
          />
          <small className="muted">{t("crypt.passwordMin", { n: MIN_PASSWORD })}</small>
        </label>
        <label className="field">
          <span>{t("crypt.passwordAgain")}</span>
          <input
            className="input"
            type="password"
            autoComplete="new-password"
            value={second}
            onChange={(e) => update(first, e.target.value)}
          />
          {second && first !== second && <small className="error-text">{t("crypt.passwordDiffers")}</small>}
        </label>
      </div>
      <p className="muted small">{t("crypt.passwordHint")}</p>
    </>
  );
}

function NewPassword({
  busy,
  onSave,
  onBack,
}: {
  busy: boolean;
  onSave: (password: string) => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [password, setPassword] = useState<string | null>(null);
  return (
    <>
      <PasswordFields onChange={setPassword} />
      <div className="row-actions">
        <button
          className="btn primary"
          disabled={!password || busy}
          onClick={() => password && onSave(password)}
        >
          {t("crypt.savePassword")}
        </button>
        <button className="btn" disabled={busy} onClick={onBack}>
          {t("common.cancel")}
        </button>
      </div>
    </>
  );
}

function Confirm({
  recoveryKey,
  busy,
  onConfirm,
  onBack,
}: {
  recoveryKey: string;
  busy: boolean;
  onConfirm: (password: string | null) => void;
  onBack: () => void;
}) {
  const { t } = useTranslation();
  const [typed, setTyped] = useState("");
  const [withPassword, setWithPassword] = useState(false);
  const [password, setPassword] = useState<string | null>(null);
  const last = typed.trim().toUpperCase().replace(/O/g, "0").replace(/[IL]/g, "1");
  const ok = last === recoveryKey.slice(-4);
  return (
    <>
      <label className="field narrow">
        <span>{t("crypt.lastFour")}</span>
        <input
          className="input sync-key-input"
          autoComplete="off"
          spellCheck={false}
          maxLength={4}
          value={typed}
          onChange={(e) => setTyped(e.target.value)}
        />
      </label>
      {typed.trim().length === 4 && !ok && <p className="muted small">{t("crypt.lastFourWrong")}</p>}
      <label className="check">
        <input
          type="checkbox"
          checked={withPassword}
          onChange={(e) => {
            setWithPassword(e.target.checked);
            setPassword(null);
          }}
        />
        {t("crypt.usePassword")}
      </label>
      {withPassword && <PasswordFields onChange={setPassword} />}
      <ul className="muted small">
        <li>{t("crypt.warnVersion")}</li>
        <li>{t("crypt.warnSsd")}</li>
        {!withPassword && <li>{t("crypt.warnVault")}</li>}
      </ul>
      <div className="row-actions">
        <button
          className="btn primary"
          disabled={!ok || busy || (withPassword && !password)}
          onClick={() => onConfirm(withPassword ? password : null)}
        >
          {busy ? t("crypt.encrypting") : t("crypt.encryptNow")}
        </button>
        <button className="btn" disabled={busy} onClick={onBack}>
          {t("sync.showAgain")}
        </button>
      </div>
    </>
  );
}
